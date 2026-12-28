//! Who gets in, and with what.

use super::*;

const SESSION: &str = "/v1/auth/session";
const TOKENS: &str = "/v1/auth/tokens";

fn sign_in(code: &str) -> Request {
    request(&Method::POST, SESSION, &json!({ "code": code }).to_string())
}

fn with(mut request: Request, headers: &[(&'static str, &str)]) -> Request {
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    request
}

/// Every operation of the contract, built or not, and a path that is not there.
#[tokio::test]
async fn a_stranger_gets_nothing() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let contract = contract();
    let mut asked = 0;
    for (method, path, operation) in operations(&contract) {
        if operation["security"] == json!([]) {
            continue;
        }
        let path = format!("/v1{}", path.replace(['{', '}'], ""));
        let (status, answer) = send(&started.bare, request(&method, &path, "{}")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(code(&answer), "unauthorized");
        asked += 1;
    }
    assert!(asked > 100, "{asked}");
    for path in ["/", "/v1/nothing", "/v1/auth/sessions"] {
        let asked = request(&Method::GET, path, "");
        assert_eq!(send(&started.bare, asked).await.0, StatusCode::UNAUTHORIZED);
        let asked = request(&Method::GET, path, "");
        assert_eq!(send(&started.router, asked).await.0, StatusCode::NOT_FOUND);
    }
}

/// Sign in: the cookie, its attributes and the session.
async fn signed_in(started: &Started) -> (String, String, Value) {
    let code = started.code.create().unwrap().0;
    let (status, headers, session) = ask(&started.bare, "signIn", sign_in(&code)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(headers["Cache-Control"], "no-store");
    let cookie = headers["Set-Cookie"].to_str().unwrap();
    let (cookie, attributes) = cookie.split_once("; ").unwrap();
    (cookie.to_owned(), attributes.to_owned(), session)
}

#[tokio::test]
async fn a_browser_signs_in() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let (cookie, attributes, session) = signed_in(&started).await;
    let life = attributes.strip_prefix("HttpOnly; SameSite=Strict; Path=/; Max-Age=");
    let life: u32 = life.unwrap().parse().unwrap();
    assert!((2_591_990..=2_592_000).contains(&life), "{life}");
    let get = with(request(&Method::GET, SESSION, ""), &[("Cookie", &cookie)]);
    let (status, _, same) = ask(&started.bare, "getSession", get).await;
    assert_eq!((status, same), (StatusCode::OK, session));
}

#[tokio::test]
async fn a_browser_needs_its_csrf_token_to_sign_out() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let (cookie, _, session) = signed_in(&started).await;
    let leave = || {
        with(
            request(&Method::DELETE, SESSION, ""),
            &[("Cookie", &cookie)],
        )
    };
    for wrong in [vec![], vec![("X-Amaru-CSRF", "A")]] {
        let (status, _, answer) = ask(&started.bare, "signOut", with(leave(), &wrong)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(code(&answer), "forbidden");
    }
    let csrf = session["csrfToken"].as_str().unwrap();
    let asked = with(leave(), &[("X-Amaru-CSRF", csrf)]);
    let (status, headers, _) = ask(&started.bare, "signOut", asked).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        headers["Set-Cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let get = with(request(&Method::GET, SESSION, ""), &[("Cookie", &cookie)]);
    let gone = ask(&started.bare, "getSession", get).await;
    assert_eq!(gone.0, StatusCode::UNAUTHORIZED);
}

/// As of a proxy that asks for a password itself.
#[tokio::test]
async fn another_kind_of_authorization_does_not_hide_the_session() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let (cookie, _, _) = signed_in(&started).await;
    let basic = ("Authorization", "Basic YTpi");
    for (headers, expected) in [
        (vec![basic, ("Cookie", &*cookie)], StatusCode::OK),
        (vec![basic], StatusCode::UNAUTHORIZED),
    ] {
        let get = with(request(&Method::GET, SESSION, ""), &headers);
        assert_eq!(ask(&started.bare, "getSession", get).await.0, expected);
    }
}

/// The reason is in the log, which the answer points to.
#[tokio::test]
async fn a_code_that_cannot_be_read_is_explained() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    std::fs::create_dir(started.folder.path().join("sign-in-code")).unwrap();
    let (status, _, _) = ask(&started.bare, "signIn", sign_in("A")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let reports = started.reports.lock().unwrap().join("\n");
    assert!(reports.contains("directory"), "{reports}");
}

#[tokio::test]
async fn the_cookie_is_secure_behind_https() {
    let fixture = Fixture::new();
    let Started { bare, code, .. } = fixture.real().await;
    let code = code.create().unwrap().0;
    let place = [
        ("Host", "amaru.example.org"),
        ("Origin", "https://amaru.example.org"),
    ];
    let (status, headers, _) = ask(&bare, "signIn", with(sign_in(&code), &place)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(
        headers["Set-Cookie"]
            .to_str()
            .unwrap()
            .ends_with("; Secure")
    );
}

#[tokio::test]
async fn a_token_works_until_it_is_revoked() {
    let fixture = Fixture::new();
    let Started { router, .. } = fixture.real().await;
    let create = json!({ "name": "backup" }).to_string();
    let create = request(&Method::POST, TOKENS, &create);
    let (status, _, new) = ask(&router, "createOperatorToken", create).await;
    assert_eq!(status, StatusCode::CREATED);
    let value = new["value"].as_str().unwrap();
    let script = As::Script(value.to_owned());

    let more = json!({ "name": "more", "expiresAt": "2100-01-01T00:00:00Z" }).to_string();
    let more = || request(&Method::POST, TOKENS, &more);
    let made = ask(&router, "createOperatorToken", script.sends(more())).await;
    assert_eq!(made.0, StatusCode::FORBIDDEN, "a token made a token");
    let more = ask(&router, "createOperatorToken", more()).await;
    assert_eq!(more.0, StatusCode::CREATED);
    assert_eq!(more.2["token"]["expiresAt"], "2100-01-01T00:00:00.000Z");
    let list = || script.sends(request(&Method::GET, TOKENS, ""));
    let (_, _, tokens) = ask(&router, "listOperatorTokens", list()).await;
    assert_eq!(tokens["items"].as_array().unwrap().len(), 2);
    assert!(!tokens.to_string().contains(value));
    // It is not a browser.
    let session = script.sends(request(&Method::GET, SESSION, ""));
    let session = ask(&router, "getSession", session).await;
    assert_eq!(session.0, StatusCode::UNAUTHORIZED);

    let path = format!("{TOKENS}/{}", new["token"]["id"].as_str().unwrap());
    let revoke = || request(&Method::DELETE, &path, "");
    let first = ask(&router, "revokeOperatorToken", revoke()).await;
    assert_eq!(first.0, StatusCode::NO_CONTENT);
    let second = ask(&router, "revokeOperatorToken", revoke()).await;
    assert_eq!(second.0, StatusCode::NOT_FOUND);
    let refused = ask(&router, "listOperatorTokens", list()).await;
    assert_eq!(refused.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_token_cannot_end_before_it_starts() {
    let fixture = Fixture::new();
    let Started { router, .. } = fixture.real().await;
    let body = json!({ "name": "old", "expiresAt": "2020-01-01T00:00:00Z" }).to_string();
    let old = request(&Method::POST, TOKENS, &body);
    is_invalid(&router, old, "minimum@/expiresAt").await;
}

/// `GET` of the session at this `Host` and `Origin`, signed in.
async fn from(router: &Router, headers: &[(&'static str, &str)]) -> StatusCode {
    let asked = with(request(&Method::GET, SESSION, ""), headers);
    let (status, answer) = send(router, asked).await;
    if status == StatusCode::FORBIDDEN {
        assert_eq!(code(&answer), "forbidden_origin");
    }
    status
}

#[tokio::test]
async fn only_its_own_names_reach_it() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    for host in [
        "localhost",
        "LOCALHOST:8775",
        "192.168.1.4:8775",
        "[::1]:8775",
        "amaru.example.org",
        "Amaru.example.org:443",
    ] {
        assert_eq!(
            from(&router, &[("Host", host)]).await,
            StatusCode::OK,
            "{host}"
        );
    }
    for host in [
        "",
        "evil.example",
        "localhost.evil.example",
        "127.0.0.1.evil.example",
        "amaru.example.org.evil.example",
        "[evil.example]",
    ] {
        let status = from(&router, &[("Host", host)]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{host}");
    }
    let mut none = request(&Method::GET, "/v1/health", "");
    none.headers_mut().remove("Host");
    assert_eq!(send(&router, none).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_page_of_another_origin_is_refused() {
    let fixture = Fixture::new();
    let router = fixture.real().await.router;
    for origin in ["http://localhost:8775", "https://localhost:8775"] {
        assert_eq!(from(&router, &[("Origin", origin)]).await, StatusCode::OK);
    }
    let upgrade = [
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    for origin in [
        "null",
        "http://localhost",
        "http://localhost:3000",
        "http://evil.example",
        "http://localhost:8775.evil.example",
    ] {
        let status = from(&router, &[("Origin", origin)]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin}");
        let events = with(request(&Method::GET, "/v1/events/stream", ""), &upgrade);
        let events = send(&router, with(events, &[("Origin", origin)])).await;
        assert_eq!(code(&events.1), "forbidden_origin", "{origin}");
    }
}

/// Also with the right code, and until the minute is over.
#[tokio::test]
async fn wrong_codes_stop_the_sign_in() {
    let fixture = Fixture::new();
    let Started { bare, code, .. } = fixture.real().await;
    let right = code.create().unwrap().0;
    for _ in 0..10 {
        let wrong = ask(&bare, "signIn", sign_in("00000-00000-00000-00000")).await;
        assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    }
    let (status, _, answer) = ask(&bare, "signIn", sign_in(&right)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(super::code(&answer), "rate_limited");
    assert!(code.take(&right).unwrap(), "the code was not used up");
}

/// Also when nobody gets the answer that it failed.
#[tokio::test]
async fn a_code_that_gave_no_session_is_reported_once() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let failed = "signIn: the database failed: attempted to acquire a connection on a closed pool";
    started.database.close().await;
    let code = || started.code.create().unwrap().0;
    let (status, _, _) = ask(&started.bare, "signIn", sign_in(&code())).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(*started.reports.lock().unwrap(), [failed]);

    // Asked for once, which starts the change, and then hung up.
    let asked = sign_in(&code());
    tokio::select! {
        biased;
        _ = send(&started.bare, asked) => panic!("it was answered at once"),
        () = std::future::ready(()) => {}
    }
    started.changes.finish().await;
    assert_eq!(*started.reports.lock().unwrap(), [failed, failed]);
}

#[tokio::test]
async fn a_change_is_recorded_with_its_caller() {
    let fixture = Fixture::new();
    let started = fixture.real().await;
    let (router, database) = (&started.router, &started.database);
    let code = started.code.create().unwrap().0;
    send(router, sign_in(&code)).await;
    let token = started.access.create_token("s", None).await.unwrap();
    let script = As::Script(token.value);
    let gone = request(&Method::DELETE, "/v1/auth/tokens/gone", "");
    send(router, script.sends(gone)).await;
    send(router, request(&Method::GET, TOKENS, "")).await;
    send(router, request(&Method::DELETE, SESSION, "")).await;

    // The first is the sign-in of the fixture.
    let records = started.access.records().await.split_off(1);
    let script = format!("token:{}", token.of.id);
    let expected = [
        ("operator", "signIn", SESSION, 201),
        (&script, "revokeOperatorToken", "/v1/auth/tokens/gone", 404),
        ("operator", "signOut", SESSION, 204),
    ];
    let expected = expected.map(|(by, operation, path, status)| {
        (by.to_owned(), operation.to_owned(), path.to_owned(), status)
    });
    assert_eq!(records, expected);
    // Without the database it cannot tell who asks, and says so in the log.
    database.close().await;
    let (status, _) = send(router, request(&Method::GET, "/v1/nothing", "")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(started.reports.lock().unwrap()[0].starts_with("authenticate: "));
}

#[tokio::test]
async fn a_stranger_cannot_send_much() {
    let fixture = Fixture::new();
    let router = fixture.real().await.bare;
    for (size, problem) in [(1024, "maxLength@/code"), (64 * 1024, "maxLength@/")] {
        let body = json!({ "code": "k".repeat(size) });
        let (status, answer) = send(&router, post(SESSION, &body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(answer["error"]["details"]["problems"], json!([problem]));
    }
}
