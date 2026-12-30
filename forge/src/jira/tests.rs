use super::*;
use amaru_support::http::Response;
use std::sync::Mutex;

/// Answers GET requests from a list of (URL part, JSON) and records POSTs.
#[derive(Debug, Default)]
struct FakeHttp {
    answers: Vec<(&'static str, Value)>,
    gets: Mutex<Vec<Request>>,
    posts: Mutex<Vec<(String, Value)>>,
    refuse_posts: bool,
    /// The status and body every GET is refused with.
    refuse_gets: Option<(u16, &'static str)>,
}

#[async_trait]
impl HttpClient for FakeHttp {
    async fn send(&self, request: &Request) -> Result<Response> {
        let url = request.url.clone();
        if request.method == "POST" {
            if self.refuse_posts {
                return Ok(answer(403, "Forbidden"));
            }
            let body = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
            self.posts.lock().unwrap().push((url, body));
            return Ok(answer(201, r#"{"key":"CAMEL-77"}"#));
        }
        self.gets.lock().unwrap().push(request.clone());
        if let Some((status, body)) = self.refuse_gets {
            return Ok(answer(status, body));
        }
        self.answers
            .iter()
            .find(|(part, _)| url.contains(part))
            .map(|(_, v)| answer(200, &v.to_string()))
            .context("no answer")
    }
}

fn answer(status: u16, body: &str) -> Response {
    Response {
        status,
        body: body.into(),
        ..Response::default()
    }
}

fn settings() -> JiraSettings {
    serde_yaml::from_str("url: https://issues.example.org/jira/\nproject: CAMEL\n").unwrap()
}

fn status(category: &str) -> Value {
    json!({ "statusCategory": { "key": category } })
}

fn raw_issue() -> Value {
    json!({
        "key": "CAMEL-42",
        "fields": {
            "summary": "camel-kafka: support headers",
            "description": "Please add it.",
            "labels": ["kafka"],
            "reporter": { "name": "ann", "displayName": "Ann" },
            "assignee": { "name": "orpiske", "displayName": "Otavio" },
            "fixVersions": [{ "name": "4.10.0", "releaseDate": "2026-12-01" }],
            "created": "2026-11-01T10:00:00.000+0000",
            "status": status("indeterminate"),
            "issuelinks": [
                { "type": { "inward": "is blocked by", "outward": "blocks" },
                  "inwardIssue": { "key": "CAMEL-40", "fields": { "status": status("new") } } },
                { "type": { "inward": "is blocked by", "outward": "blocks" },
                  "inwardIssue": { "key": "CAMEL-39", "fields": { "status": status("done") } } },
                { "type": { "inward": "is depended upon by", "outward": "depends upon" },
                  "outwardIssue": { "key": "CAMEL-41", "fields": { "status": status("new") } } },
                { "type": { "inward": "is blocked by", "outward": "blocks" },
                  "outwardIssue": { "key": "CAMEL-50", "fields": { "status": status("new") } } },
                { "type": { "inward": "is blocked by", "outward": "blocks" },
                  "inwardIssue": { "key": "KAFKA-1", "fields": { "status": status("new") } } }
            ],
            "comment": { "comments": [
                { "id": "7", "author": { "name": "davsclaus", "displayName": "Claus" },
                  "created": "2026-11-02T10:00:00.000+0000", "body": "Use the existing mapper." }
            ] }
        }
    })
}

fn jira(http: &Arc<FakeHttp>, auth: Auth) -> Jira {
    Jira::with_auth(settings(), http.clone(), auth)
}

#[tokio::test]
async fn opens_a_task_only_with_a_token() {
    let http = Arc::new(FakeHttp::default());
    let opened = jira(&http, Auth::Bearer("t".into()))
        .create_issue("apache/camel", "Rename it", "> Use `x`")
        .await
        .unwrap();
    assert_eq!(opened.name, "CAMEL-77");
    assert_eq!(
        opened.url,
        "https://issues.example.org/jira/browse/CAMEL-77"
    );
    let (url, sent) = http.posts.lock().unwrap()[0].clone();
    assert!(url.ends_with("/rest/api/2/issue"), "{url}");
    assert_eq!(sent["fields"]["project"]["key"], "CAMEL");
    assert_eq!(sent["fields"]["summary"], "Rename it");
    assert_eq!(sent["fields"]["description"], "{quote}\nUse {{x}}\n{quote}");

    let refused = jira(&http, Auth::Anonymous);
    let refused = refused.create_issue("apache/camel", "T", "").await;
    assert!(refused.unwrap_err().to_string().contains("JIRA_TOKEN"));
    assert_eq!(http.posts.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn reads_an_issue_with_its_people_and_blockers() {
    let http = Arc::new(FakeHttp {
        answers: vec![("issue/CAMEL-42", raw_issue())],
        ..FakeHttp::default()
    });
    let issue = jira(&http, Auth::Anonymous)
        .issue("apache/camel", 42)
        .await
        .unwrap();
    assert_eq!(issue.number, 42);
    assert_eq!(issue.key.as_deref(), Some("CAMEL-42"));
    assert_eq!(issue.title, "camel-kafka: support headers");
    assert!(issue.open);
    assert_eq!(issue.labels, ["kafka"]);
    assert_eq!(issue.assignees, ["orpiske"]);
    assert_eq!(issue.milestone.as_deref(), Some("4.10.0"));
    assert_eq!(issue.blocked_by, [40, 41]);
    assert_eq!(issue.author, "ann");
    // The comments are not part of it: `all_comments` gives them, by author.
    assert_eq!(issue.body, "Please add it.");
    let request = http.gets.lock().unwrap()[0].clone();
    let url = request.url;
    assert!(url.starts_with("https://issues.example.org/jira/rest/api/2/issue/CAMEL-42?fields="));
    assert_eq!(request.basic, None);
}

#[tokio::test]
async fn reads_wiki_markup_as_markdown() {
    let mut raw = raw_issue();
    raw["fields"]["description"] = json!(
        "h2. Cause\r\nThe *mapper* drops {{kafka.HEADERS}}.\r\n{code:java}\r\nmap(*h*);\r\n{code}"
    );
    raw["fields"]["comment"]["comments"][0]["body"] =
        json!("# Keep [the API|https://example.org/api]\n# Add a _test_");
    let http = Arc::new(FakeHttp {
        answers: vec![("issue/CAMEL-42", raw)],
        ..FakeHttp::default()
    });
    let source = jira(&http, Auth::Anonymous);
    let issue = source.issue("apache/camel", 42).await.unwrap();
    assert_eq!(
        issue.body,
        "## Cause\nThe **mapper** drops `kafka.HEADERS`.\n```java\nmap(*h*);\n```"
    );
    let comments = source.all_comments("apache/camel", 42).await.unwrap();
    let expected = IssueComment {
        id: "7".into(),
        author: "davsclaus".into(),
        body: "1. Keep [the API](https://example.org/api)\n1. Add a *test*".into(),
        created_at: "2026-11-02T10:00:00.000+0000".into(),
        author_is_bot: false,
    };
    assert_eq!(comments, [expected]);
}

/// Jira Cloud has account ids, and nobody wrote an anonymous comment. A display
/// name is never taken for either: everybody chooses their own.
#[tokio::test]
async fn names_people_by_what_they_cannot_choose() {
    let mut raw = raw_issue();
    raw["fields"]["reporter"] = json!({ "accountId": "5b10a", "displayName": "orpiske" });
    raw["fields"]["comment"]["comments"] = json!([
        { "id": "1", "author": { "accountId": "5b10b", "displayName": "ann" }, "body": "a" },
        { "id": "2", "author": { "displayName": "ann" }, "body": "b" },
        { "id": "3", "body": "c" }
    ]);
    let http = Arc::new(FakeHttp {
        answers: vec![("issue/CAMEL-42", raw)],
        ..FakeHttp::default()
    });
    let source = jira(&http, Auth::Anonymous);
    let issue = source.issue("apache/camel", 42).await.unwrap();
    assert_eq!(issue.author, "5b10a");
    let comments = source.all_comments("apache/camel", 42).await.unwrap();
    let authors: Vec<_> = comments.iter().map(|c| c.author.as_str()).collect();
    assert_eq!(authors, ["5b10b", "", ""]);
}

#[tokio::test]
async fn knows_its_own_account_only_with_a_token() {
    let http = Arc::new(FakeHttp {
        answers: vec![("myself", json!({ "name": "amaru-bot" }))],
        ..FakeHttp::default()
    });
    let source = jira(&http, Auth::Anonymous);
    assert_eq!(source.signed_in_as("apache/camel").await.unwrap(), None);
    assert!(http.gets.lock().unwrap().is_empty());
    let source = jira(&http, Auth::Bearer("t".into()));
    // The account of a token stays the same: one request is enough.
    for _ in 0..2 {
        let account = source.signed_in_as("apache/camel").await.unwrap();
        assert_eq!(account.as_deref(), Some("amaru-bot"));
    }
    assert_eq!(http.gets.lock().unwrap().len(), 1);
}

/// The guard would reject a notice that quotes what it stopped.
#[tokio::test]
async fn leaves_amarus_notices_out_of_the_comments() {
    let mut raw = raw_issue();
    raw["fields"]["comment"]["comments"][0]["body"] =
        json!("Amaru stopped working on this issue:\n\nbq. the agent failed");
    let http = Arc::new(FakeHttp {
        answers: vec![("issue/CAMEL-42", raw)],
        ..FakeHttp::default()
    });
    let source = jira(&http, Auth::Anonymous);
    let comments = source.all_comments("apache/camel", 42).await.unwrap();
    assert!(comments.is_empty(), "{comments:?}");
}

#[tokio::test]
async fn searches_with_jql() {
    let http = Arc::new(FakeHttp {
        answers: vec![("search?jql=", json!({ "issues": [raw_issue()] }))],
        ..FakeHttp::default()
    });
    let mut config = settings();
    config.jql = Some("assignee = currentUser()".into());
    let source = Jira::with_auth(config, http.clone(), Auth::Anonymous);
    let selector = Selector {
        labels: vec!["amaru".into()],
        assignee: None,
    };
    let found = source.eligible("apache/camel", &selector).await.unwrap();
    assert_eq!(found[0].number, 42);
    source.milestone("apache/camel", "4.10.0").await.unwrap();
    let gets = http.gets.lock().unwrap();
    assert!(gets[0].url.contains(&encode(
        "project = \"CAMEL\" AND statusCategory != Done AND (labels in (\"amaru\") OR (assignee = currentUser())) ORDER BY created ASC"
    )));
    assert!(gets[1].url.contains(&encode("(fixVersion = \"4.10.0\")")));
}

#[tokio::test]
async fn picks_up_nothing_without_a_selector() {
    let http = Arc::new(FakeHttp::default());
    let found = jira(&http, Auth::Anonymous)
        .eligible("apache/camel", &Selector::default())
        .await
        .unwrap();
    assert!(found.is_empty());
    assert!(http.gets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn comments_only_with_a_token_and_never_fails_on_it() {
    let http = Arc::new(FakeHttp::default());
    jira(&http, Auth::Anonymous)
        .comment("apache/camel", 42, "hi")
        .await
        .unwrap();
    assert!(http.posts.lock().unwrap().is_empty());
    let token = Auth::Bearer("secret".into());
    jira(&http, token)
        .comment(
            "apache/camel",
            42,
            "Amaru stopped:\n\n> it broke\n\nRun `amaru unblock 3`.",
        )
        .await
        .unwrap();
    let (url, body) = http.posts.lock().unwrap()[0].clone();
    assert_eq!(
        url,
        "https://issues.example.org/jira/rest/api/2/issue/CAMEL-42/comment"
    );
    assert_eq!(
        body["body"],
        "Amaru stopped:\n\n{quote}\nit broke\n{quote}\n\nRun {{amaru unblock 3}}."
    );
}

#[tokio::test]
async fn a_refused_comment_does_not_stop_the_work() {
    let refusing = Arc::new(FakeHttp {
        refuse_posts: true,
        ..FakeHttp::default()
    });
    let source = jira(&refusing, Auth::Bearer("secret".into()));
    assert!(source.comment("apache/camel", 42, "hi").await.is_ok());
}

#[tokio::test]
async fn does_not_label_jira_issues() {
    let http = Arc::new(FakeHttp::default());
    let source = jira(&http, Auth::Bearer("t".into()));
    assert!(
        source
            .add_label("apache/camel", 42, "amaru:working")
            .await
            .is_err()
    );
    assert!(
        source
            .remove_label("apache/camel", 42, "amaru:working")
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn signs_each_request_in() {
    let sent = async |auth: Auth| {
        let http = Arc::new(FakeHttp {
            answers: vec![("", json!({}))],
            ..FakeHttp::default()
        });
        jira(&http, auth).check().await.unwrap();
        http.gets.lock().unwrap().remove(0)
    };
    let basic = Auth::Basic {
        user: "bot".into(),
        token: "tok".into(),
    };
    assert_eq!(format!("{basic:?}"), "Basic");
    let accept = ("Accept".to_owned(), "application/json".to_owned());
    let bearer = ("Authorization".to_owned(), "Bearer tok".to_owned());
    let request = sent(Auth::Bearer("tok".into())).await;
    assert_eq!(
        (request.headers, request.basic),
        (vec![accept.clone(), bearer], None)
    );
    let request = sent(basic).await;
    let user = Some(("bot".to_owned(), "tok".to_owned()));
    assert_eq!(
        (request.headers, request.basic),
        (vec![accept.clone()], user)
    );
    let request = sent(Auth::Anonymous).await;
    assert_eq!((request.headers, request.basic), (vec![accept], None));
}

#[test]
fn converts_markdown_to_wiki_markup() {
    assert_eq!(to_wiki("on branch `amaru/x`."), "on branch {{amaru/x}}.");
    assert_eq!(to_wiki("odd ` tick"), "odd ` tick");
    assert_eq!(to_wiki("> a\n>\n> b"), "{quote}\na\n\nb\n{quote}");
}

#[tokio::test]
async fn checks_access_with_the_sign_in_it_claims_with() {
    let http = Arc::new(FakeHttp {
        answers: vec![("myself", json!({ "name": "amaru-bot" }))],
        ..FakeHttp::default()
    });
    let token = Auth::Bearer("t".into());
    let found = jira(&http, token.clone())
        .check_access("apache/camel")
        .await;
    assert_eq!(
        found.unwrap().as_deref(),
        Some("signed in as amaru-bot, comments on")
    );
    let sent = ("Authorization".to_owned(), "Bearer t".to_owned());
    assert!(http.gets.lock().unwrap()[0].headers.contains(&sent));
    // An error passes through, for the page to show.
    let refused = Arc::new(FakeHttp::default());
    let error = jira(&refused, token).check_access("apache/camel").await;
    assert!(format!("{:#}", error.unwrap_err()).contains("no answer"));
}

/// `PATH` stands in for a token, as it is always set.
#[test]
fn signs_in_as_the_settings_say() {
    let auth = |user: Option<&str>, token_env: &str| {
        let settings = JiraSettings {
            user: user.map(str::to_owned),
            token_env: token_env.into(),
            ..settings()
        };
        Jira::new(settings, Arc::new(FakeHttp::default())).auth
    };
    assert!(matches!(auth(Some("bot"), "PATH"), Auth::Basic { user, .. } if user == "bot"));
    assert!(matches!(auth(None, "PATH"), Auth::Bearer(_)));
    // A user without a token reads anonymously.
    let unset = "AMARU_TEST_NO_SUCH_TOKEN";
    assert_eq!(auth(Some("bot"), unset), Auth::Anonymous);
    assert_eq!(auth(None, unset), Auth::Anonymous);
}

/// Jira refused a personal access token sent as a Basic auth password.
#[tokio::test]
async fn a_refused_basic_sign_in_hints_at_the_bearer_token() {
    let denied = (403, "AUTHENTICATION_DENIED\n<html>");
    let failed = async |refusal: (u16, &'static str), auth: Auth| {
        let http = Arc::new(FakeHttp {
            refuse_gets: Some(refusal),
            ..FakeHttp::default()
        });
        let found = jira(&http, auth).check_access("apache/camel").await;
        format!("{:#}", found.unwrap_err())
    };
    let basic = || Auth::Basic {
        user: "bot".into(),
        token: "t".into(),
    };
    // The hint goes on the first line, the one the checks show.
    let hinted = failed(denied, basic()).await;
    assert!(hinted.contains("403 AUTHENTICATION_DENIED (if the token"));
    assert!(hinted.contains("remove the Jira user"));
    assert!(!hinted.contains('\n'));
    for refused in [(401, ""), (403, "Forbidden")] {
        let said = failed(refused, basic()).await;
        assert!(said.contains("remove the Jira user"));
    }
    // Any other error is left whole, and so is one of another sign-in.
    let url = "https://issues.example.org/jira/rest/api/2";
    for (status, body) in [(404, "APP-4031 not found"), (500, "error\nbody")] {
        let whole = format!("{url}/myself: the server answered {status} {body}");
        assert_eq!(failed((status, body), basic()).await, whole);
    }
    let whole = format!("{url}/myself: the server answered 403 AUTHENTICATION_DENIED\n<html>");
    assert_eq!(failed(denied, Auth::Bearer("t".into())).await, whole);
    let whole = whole.replace("myself", "serverInfo");
    assert_eq!(failed(denied, Auth::Anonymous).await, whole);
}

#[test]
fn writes_headings_as_wiki_headings_and_leaves_code_fences_alone() {
    assert_eq!(to_wiki("## Proposed fix"), "h2. Proposed fix");
    assert_eq!(
        to_wiki("#hashtag and ####### seven"),
        "#hashtag and ####### seven"
    );
    assert_eq!(
        to_wiki("```sh\n# build the module\n> not a quote `x`\n```\n> quoted"),
        "```sh\n# build the module\n> not a quote `x`\n```\n{quote}\nquoted\n{quote}"
    );
}

#[test]
fn reads_back_its_own_comments() {
    let md = "## Proposed fix\n\nThe `mapper` drops it.\n\n```yaml\nsteps:\n  - name: build\n    \
              run: mvn -B verify # fast\n  image: {{ .Values.image }}\n```\n\nThen:\n\n```java\n/**\n \
              * Maps the {@code headers}.\n * @param in the message\n */\n```\n\n\
              | Step | Result |\n|---|:-:|\n| build | ok |\n\n> quoted";
    assert_eq!(from_wiki(&to_wiki(md)), md);
}
