//! The stop, with a change whose caller is gone.

use super::*;
use crate::domain::{Answer, KeepsSecrets, Operators, SecretInfo, SecretName, SecretValue};
use tokio::{io::AsyncWriteExt as _, net::TcpStream, sync::Notify, time::timeout};

/// Sets a secret when it is told to.
struct Slow {
    secrets: Secrets,
    started: Notify,
    end: Notify,
}

impl Slow {
    fn new(secrets: Secrets) -> Self {
        Self {
            secrets,
            started: Notify::new(),
            end: Notify::new(),
        }
    }
}

impl KeepsSecrets for Slow {
    fn list(&self) -> Answer<'_, Vec<SecretInfo>> {
        KeepsSecrets::list(&self.secrets)
    }

    fn set<'a>(&'a self, name: &'a SecretName, value: &'a SecretValue) -> Answer<'a, SecretInfo> {
        Box::pin(async move {
            self.started.notify_one();
            self.end.notified().await;
            KeepsSecrets::set(&self.secrets, name, value).await
        })
    }

    fn delete<'a>(&'a self, name: &'a SecretName) -> Answer<'a, bool> {
        KeepsSecrets::delete(&self.secrets, name)
    }
}

/// Set a secret, and hang up when it has started.
async fn ask_and_hang_up(address: SocketAddr, token: &str, started: &Notify) {
    let body = r#"{"value":"a"}"#;
    let length = body.len();
    let request = format!(
        "PUT /v1/secrets/A HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    );
    let mut caller = TcpStream::connect(address).await.unwrap();
    caller.write_all(request.as_bytes()).await.unwrap();
    started.notified().await;
}

#[tokio::test]
async fn the_stop_waits_for_a_change_whose_caller_hung_up() {
    let home = tempfile::tempdir().unwrap();
    let folder = StateFolder::open(&home.path().join("state")).unwrap();
    let database = Database::sqlite(&folder).await.unwrap();
    let access = Access::new(database.clone(), SignInCode::new(folder.path()));
    let token = access.create_token("s", None).await.unwrap().value;
    let phase = watch::Sender::new(Phase::Ok);
    let key = home.path().join("secret.key");
    let secrets = Secrets::open(&database, &key).await.unwrap();
    let mut settings = Settings::load(None).unwrap();
    settings.state_dir = folder.path().to_owned();
    let (mut api, programs) =
        api_of(&settings, &database, secrets.clone(), phase.subscribe()).unwrap();
    let slow = Arc::new(Slow::new(secrets.clone()));
    api.secrets = slow.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut serving = tokio::spawn(serve(listener, api, programs, phase.subscribe()));

    ask_and_hang_up(address, &token, &slow.started).await;
    phase.send_replace(Phase::Stopping);

    // Without the wait it ends at once, as no connection is left.
    let early = timeout(Duration::from_millis(300), &mut serving).await;
    assert!(early.is_err(), "it stopped during a change");
    slow.end.notify_one();
    serving.await.unwrap().unwrap();
    assert_eq!(KeepsSecrets::list(&secrets).await.unwrap().len(), 1);
    let last = access.records().await.pop().unwrap();
    assert_eq!((last.1.as_str(), last.3), ("setSecret", 200));
}
