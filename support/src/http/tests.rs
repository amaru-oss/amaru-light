use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const LIMIT: Duration = Duration::from_secs(20);

#[test]
fn the_curl_config_quotes_what_it_holds() {
    let mut request = Request::new("POST", "https://x/a?b=1", LIMIT)
        .header("Authorization", "Bearer t\"k")
        .json(&r#"{"name":"a\nb"}"#);
    request.basic = Some(("bot".into(), "p\\w".into()));
    let config = config(&request);
    assert!(config.contains("url = \"https://x/a?b=1\"\n"));
    assert!(config.contains("request = \"POST\"\n"));
    assert!(config.contains("header = \"Authorization: Bearer t\\\"k\"\n"));
    assert!(config.contains("header = \"Content-Type: application/json\"\n"));
    assert!(config.contains("user = \"bot:p\\\\w\"\n"));
    assert!(config.contains(r#"data-raw = "{\"name\":\"a\\nb\"}""#));
    assert!(!config.contains("connect-timeout"));
    request.connect_timeout = Some(Duration::from_secs(3));
    assert!(super::config(&request).contains("connect-timeout = 3\n"));
    // Whole seconds would make this 0, which is no limit to curl.
    request.connect_timeout = Some(Duration::from_millis(500));
    assert!(super::config(&request).contains("connect-timeout = 0.5\n"));
}

#[test]
fn a_request_does_not_print_its_secrets() {
    let mut request = Request::new("GET", "https://x/?key=hidden", LIMIT)
        .header("Authorization", "Bearer hidden")
        .json(&"hidden");
    request.basic = Some(("bot".into(), "hidden".into()));
    assert!(!format!("{request:?}").contains("hidden"));
}

#[test]
fn reads_the_headers_of_the_last_answer() {
    let head =
        "HTTP/1.1 100 Continue\r\nX-Id: 0\r\n\r\nHTTP/1.1 401 Unauthorized\r\nX-Id: s:1\r\n\r\n";
    let answer = Response::new(head, "{}".into()).unwrap();
    assert_eq!(answer.status, 401);
    assert_eq!(answer.header("x-id"), Some("s:1"));
    assert_eq!(answer.header("etag"), None);
    assert_eq!(answer.body, "{}");
    assert!(Response::new("", String::new()).is_err());
}

#[test]
fn says_why_curl_failed() {
    let failed = |exit, stderr: &str| {
        let stderr = stderr.to_owned();
        failure(&process::Output { exit, stderr })
    };
    let head = "HTTP/1.1 200 OK\r\nSet-Cookie: hidden\r\n";
    let said = "curl: (18) transfer closed\nMore details here";
    let after = format!("{head}\r\n{said}\n");
    assert_eq!(failed(Exit::Code(18), &after), said);
    // Killed before it could say anything, maybe with headers dumped.
    assert_eq!(failed(Exit::Signal, ""), "curl failed: Signal");
    assert_eq!(failed(Exit::Signal, head), "curl failed: Signal");
}

#[test]
fn encodes_a_path_segment() {
    assert_eq!(encode("managed-by"), "managed-by");
    assert_eq!(encode("a b/c"), "a%20b%2Fc");
}

/// The server does not say how long its answer is, there is no line break, and
/// the limit is inside a character.
#[tokio::test]
async fn stops_reading_an_answer_that_is_too_long() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut request = Request::new(
        "GET",
        format!("http://{}", listener.local_addr().unwrap()),
        LIMIT,
    );
    request.max_body = Some(1001);
    let answer = |size: usize| {
        format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}",
            "é".repeat(size / 2)
        )
    };
    // As with a curl that does not count: only the spec limits it.
    let mut spec = spec(&request);
    let counted = "max-filesize = 1001\n";
    spec.stdin = spec.stdin.map(|config| config.replace(counted, ""));
    for (size, fits) in [(1000, true), (1002, false), (300_000, false)] {
        let (long, listener) = (answer(size), &listener);
        let served = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await.unwrap();
            // It stops listening in the middle.
            let _ = stream.write_all(long.as_bytes()).await;
        };
        let mut read = |_: &str| {};
        let (ran, ()) = tokio::join!(process::run(&spec, None, &mut read), served);
        let too_long = ran
            .err()
            .and_then(|e| e.downcast::<process::TooLong>().ok());
        assert_eq!(too_long.is_none(), fits, "{size}");
    }
}

/// Answer one request with `answer`, and return the request.
async fn serve(listener: TcpListener, answer: &str) -> String {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut buffer = vec![0; 4096];
    let read = stream.read(&mut buffer).await.unwrap();
    stream.write_all(answer.as_bytes()).await.unwrap();
    String::from_utf8_lossy(&buffer[..read]).into_owned()
}

/// A refusal is an answer, and a server that is down is an error.
#[tokio::test]
async fn curl_sends_a_request_and_reads_any_status() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/x", listener.local_addr().unwrap());
    let request = Request::new("DELETE", url, LIMIT).header("X-Id", "s-1");
    let answer =
        "HTTP/1.1 403 Forbidden\r\nX-Why: no\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope";
    let (sent, got) = tokio::join!(serve(listener, answer), Curl.send(&request));
    assert!(sent.starts_with("DELETE /x HTTP/1.1\r\n"), "{sent}");
    assert!(sent.contains("X-Id: s-1\r\n"), "{sent}");
    let got = got.unwrap();
    assert_eq!((got.status, got.body.trim()), (403, "nope"));
    assert_eq!(got.header("x-why"), Some("no"));
    // Nothing listens there any more.
    let error = Curl.send(&request).await.unwrap_err();
    assert!(error.to_string().starts_with("curl: ("), "{error}");
    assert!(process::is_unreachable(&error), "{error}");
}

/// Trailers follow the body on the wire, and a cut-off answer is an error
/// without the headers that did come.
#[tokio::test]
async fn curl_keeps_trailers_and_cut_off_answers_out_of_the_body() {
    let ask = async |answer: &str| {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let request = Request::new("GET", url, LIMIT);
        tokio::join!(serve(listener, answer), Curl.send(&request)).1
    };
    let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: X-T\r\n\r\n2\r\n{}\r\n0\r\nX-T: 1\r\n\r\n";
    let got = ask(chunked).await.unwrap();
    assert_eq!(got.body.trim(), "{}");
    assert_eq!(got.header("x-t"), Some("1"));
    let cut = "HTTP/1.1 200 OK\r\nSet-Cookie: hidden\r\nContent-Length: 9\r\n\r\n{}";
    let error = ask(cut).await.unwrap_err().to_string();
    assert!(error.starts_with("curl: ("), "{error}");
    assert!(!error.contains("hidden"), "{error}");
}
