use super::*;
use std::{os::unix::fs::PermissionsExt, path::PathBuf};

/// Signs in like Codex: `auth.json` in `CODEX_HOME` holds the tokens, and the
/// status names nobody. Whoever `who` holds signs in; `asked` counts the
/// status commands, and a sign-in waits while there is a `hold`.
const CODEX: &str = r#"#!/bin/sh
dir=$(dirname "$0")
case "$1 $2" in
  "login status") echo asked >> "$dir/asked"
    if [ -f "$CODEX_HOME/auth.json" ]; then echo "Logged in using ChatGPT"; else echo "Not logged in"; exit 1; fi ;;
  "login --device-auth") while [ -f "$dir/hold" ]; do sleep 0.02; done
    cp "$dir/who" "$CODEX_HOME/auth.json" ;;
  "logout ") rm -f "$CODEX_HOME/auth.json" ;;
esac
"#;

/// A daemon with two Codex runtimes on one `CODEX_HOME`, and the directory of
/// their fake CLI.
async fn with_codex() -> (Fake, PathBuf) {
    let mut fake = Fake::new("").await;
    let dir = fake.dir.path().join("codex");
    std::fs::create_dir(&dir).unwrap();
    let command = dir.join("codex");
    std::fs::write(&command, CODEX).unwrap();
    std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = dir.join("home");
    std::fs::create_dir(&home).unwrap();
    let agent = format!(
        "driver: codex\ncommand: \"{}\"\nenv: {{ CODEX_HOME: \"{}\" }}\n",
        command.display(),
        home.display()
    );
    let svc = Arc::get_mut(&mut fake.svc).unwrap();
    let mut settings = (*svc.settings).clone();
    for name in ["codex", "codex-two"] {
        let agent = serde_yaml::from_str(&agent).unwrap();
        settings.daemon.agents.insert(name.into(), agent);
    }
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

async fn sign_in(app: &Router, id: &str) {
    let path = format!("/api/accounts/{id}/login");
    let (status, body) = call(app, post(&path, "{}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    signed_in(app, &path).await;
}

/// Wait for the sign-in at `path` to end.
async fn signed_in(app: &Router, path: &str) {
    for _ in 0..200 {
        let (_, login) = call(app, get(path)).await;
        if login["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (_, login) = call(app, get(path)).await;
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
    sign_in(&app, "work").await;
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
    sign_in(&app, "work").await;
    let (_, body) = call(&app, get("/api/accounts/work/status")).await;
    assert_eq!(body["email"], "person@example.com");
    next_person(&dir, "other@example.com");
    sign_in(&app, "work").await;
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
    sign_in(&app, "work").await;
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

/// Two runtimes on one `CODEX_HOME` have one sign-in: whatever changes it
/// through one shows on the other too.
#[tokio::test]
async fn runtimes_that_share_a_sign_in_show_the_same_person() {
    const ONE: &str = "/api/accounts/default:codex";
    const TWO: &str = "/api/accounts/default:codex-two/status";
    let (fake, dir) = with_codex().await;
    let app = router(Arc::clone(&fake.svc), None);
    next_person(&dir, "person@example.com");
    sign_in(&app, "default:codex").await;
    let (_, body) = call(&app, get(TWO)).await;
    assert_eq!(body["email"], "person@example.com");

    // Asked in the middle of the other's sign-in, it still has the old person,
    // who must not be kept.
    next_person(&dir, "other@example.com");
    std::fs::write(dir.join("hold"), "").unwrap();
    let login = format!("{ONE}/login");
    let (status, body) = call(&app, post(&login, "{}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = call(&app, get(TWO)).await;
    assert_eq!(body["email"], "person@example.com");
    std::fs::remove_file(dir.join("hold")).unwrap();
    signed_in(&app, &login).await;
    let (_, body) = call(&app, get(TWO)).await;
    assert_eq!(body["email"], "other@example.com");

    // The other open pages are told, and ask again.
    let mut reader = fake.svc.store.changes().read(None);
    crate::testing::told(&mut reader).await;
    call(&app, post(&format!("{ONE}/logout"), "")).await;
    let what = crate::changes::Config::Accounts;
    let notice = crate::changes::Notice::Config { what };
    assert_eq!(crate::testing::told(&mut reader).await, [notice]);
    let (_, body) = call(&app, get(TWO)).await;
    assert_eq!(
        body,
        json!({ "signed_in": false, "detail": "Not logged in" })
    );
}
