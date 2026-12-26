use super::*;
use std::{os::unix::fs::PermissionsExt, path::PathBuf};

/// Signs in like Codex: `auth.json` in `CODEX_HOME` holds the tokens, and the
/// status names nobody. Whoever `who` holds signs in; `asked` counts the
/// status commands.
const CODEX: &str = r#"#!/bin/sh
dir=$(dirname "$0")
case "$1 $2" in
  "login status") echo asked >> "$dir/asked"
    if [ -f "$CODEX_HOME/auth.json" ]; then echo "Logged in using ChatGPT"; else echo "Not logged in"; exit 1; fi ;;
  "login --device-auth") cp "$dir/who" "$CODEX_HOME/auth.json" ;;
  "logout ") rm -f "$CODEX_HOME/auth.json" ;;
esac
"#;

/// A daemon with a Codex runtime, and the directory of its fake CLI.
async fn with_codex() -> (Fake, PathBuf) {
    let mut fake = Fake::new("").await;
    let dir = fake.dir.path().join("codex");
    std::fs::create_dir(&dir).unwrap();
    let command = dir.join("codex");
    std::fs::write(&command, CODEX).unwrap();
    std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
    let agent = format!("driver: codex\ncommand: \"{}\"\n", command.display());
    let svc = Arc::get_mut(&mut fake.svc).unwrap();
    let mut settings = (*svc.settings).clone();
    settings
        .daemon
        .agents
        .insert("codex".into(), serde_yaml::from_str(&agent).unwrap());
    svc.settings = Arc::new(settings);
    (fake, dir)
}

/// What Codex stores for `email`, who signs in next.
fn next_person(dir: &std::path::Path, email: &str) {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let claims = json!({
        "email": email,
        "sub": "secret-subject",
        "https://api.openai.com/auth": { "chatgpt_plan_type": "plus" },
    });
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    let auth = json!({
        "auth_mode": "chatgpt",
        "tokens": {
            "id_token": format!("secret-head.{payload}.secret-signature"),
            "access_token": "secret-access",
            "refresh_token": "secret-refresh",
            "account_id": "secret-account",
        },
    });
    std::fs::write(dir.join("who"), auth.to_string()).unwrap();
}

async fn sign_in(app: &Router) {
    let (status, body) = call(app, post("/api/accounts/work/login", "{}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for _ in 0..200 {
        let (_, login) = call(app, get("/api/accounts/work/login")).await;
        if login["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (_, login) = call(app, get("/api/accounts/work/login")).await;
    assert_eq!(login["exit"], "finished");
}

fn asked(dir: &std::path::Path) -> usize {
    std::fs::read_to_string(dir.join("asked")).map_or(0, |t| t.lines().count())
}

#[tokio::test]
async fn shows_who_is_signed_in_and_no_token() {
    let (fake, dir) = with_codex().await;
    let app = router(Arc::clone(&fake.svc), None);
    let work = r#"{"name":"Work","driver":"codex"}"#;
    send(&app, "/api/accounts", work).await;
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(
        body,
        json!({ "signed_in": false, "detail": "Not logged in" })
    );

    next_person(&dir, "person@example.com");
    sign_in(&app).await;
    // Exactly the listed fields: nothing else of auth.json is in the answer.
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(
        body,
        json!({
            "signed_in": true,
            "detail": "Logged in using ChatGPT",
            "email": "person@example.com",
            "plan": "plus",
        })
    );
    for path in ["/api/accounts", "/api/accounts/work", "/api/info"] {
        let (status, body) = call(&app, get(path)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!body.to_string().contains("secret-"), "{path}: {body}");
    }
}

#[tokio::test]
async fn follows_signing_in_as_someone_else_and_out() {
    let (fake, dir) = with_codex().await;
    let app = router(Arc::clone(&fake.svc), None);
    let work = r#"{"name":"Work","driver":"codex"}"#;
    send(&app, "/api/accounts", work).await;
    next_person(&dir, "person@example.com");
    sign_in(&app).await;
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(body["email"], "person@example.com");
    next_person(&dir, "other@example.com");
    sign_in(&app).await;
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(body["email"], "other@example.com");
    let signed_out = json!({ "signed_in": false, "detail": "Not logged in" });
    let (_, body) = call(&app, post("/api/accounts/work/logout", "")).await;
    assert_eq!(body, signed_out);
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(body, signed_out);
}

#[tokio::test]
async fn asks_the_cli_only_when_told_to() {
    let (fake, dir) = with_codex().await;
    let app = router(Arc::clone(&fake.svc), None);
    let work = r#"{"name":"Work","driver":"codex"}"#;
    send(&app, "/api/accounts", work).await;
    next_person(&dir, "person@example.com");
    sign_in(&app).await;
    let before = asked(&dir);
    for _ in 0..3 {
        call(&app, get("/api/accounts")).await;
        call(&app, get("/api/accounts/work/status")).await;
    }
    assert_eq!(asked(&dir), before + 1);

    // Signed out behind the daemon's back: seen once someone asks again.
    let home = fake.svc.settings.state_dir().join("accounts/work");
    std::fs::remove_file(home.join("auth.json")).unwrap();
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(body["email"], "person@example.com");
    let (_, body) = call(&app, get("/api/accounts/work/status?refresh=true")).await;
    assert_eq!(body["signed_in"], false);
    assert_eq!(body.get("email"), None);
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(body["signed_in"], false);
}
