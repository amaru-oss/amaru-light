use super::*;
use crate::stand_in::with_section;
use serde_json::{Value, json};

fn sample() -> Value {
    json!({
        "api": 1, "id": "slack-message", "name": "Slack message", "version": "1.2.0",
        "config": [{"name": "channel", "type": "text", "required": true}],
        "outputs": [{"name": "message"}],
        "hosts": [{"name": "slack", "address": "https://slack.com"}],
        "secrets": [{"name": "SLACK_TOKEN", "host": "slack", "required": true}]
    })
}

fn read(manifest: &Value) -> Result<Manifest> {
    let file = with_section(COMPONENT.to_vec(), "other", b"x");
    let json = manifest.to_string();
    Manifest::read(&with_section(file, SECTION, json.as_bytes()))
}

fn error(manifest: &Value) -> String {
    format!("{:#}", read(manifest).unwrap_err())
}

#[test]
fn reads_the_manifest_in_the_file() {
    let m = read(&sample()).unwrap();
    assert_eq!(
        (m.id.as_str(), m.version.as_str()),
        ("slack-message", "1.2.0")
    );
    assert_eq!(m.host("slack").unwrap().address, "https://slack.com");
}

#[test]
fn refuses_a_file_without_one_manifest() {
    assert!(Manifest::read(b"\0asm\x01\0\0\0").is_err());
    assert!(Manifest::read(&COMPONENT).is_err());
    let one = with_section(COMPONENT.to_vec(), SECTION, sample().to_string().as_bytes());
    assert!(Manifest::read(&with_section(one.clone(), SECTION, b"{}")).is_err());
    assert!(Manifest::read(&one[..one.len() - 1]).is_err());
    assert!(
        Manifest::read(&[&COMPONENT[..], &[0, 0xff, 0xff, 0xff, 0xff, 0xff]].concat()).is_err()
    );
}

#[test]
fn names_everything_that_is_wrong() {
    let mut m = sample();
    m["api"] = json!(9);
    m["id"] = json!("Slack Message");
    m["version"] = json!("latest");
    m["hosts"][0]["address"] = json!("https://user@slack.com/x");
    m["secrets"][0]["host"] = json!("other");
    let why = error(&m);
    for part in [
        "interface 9",
        "Its id",
        "1.0.0",
        "https://example.com",
        "SLACK_TOKEN",
    ] {
        assert!(why.contains(part), "{part}: {why}");
    }
    let mut m = sample();
    m["permissions"] = json!([]);
    assert!(error(&m).contains("permissions"));
}

#[test]
fn an_address_is_a_server_and_nothing_else() {
    for good in [
        "https://slack.com",
        "http://localhost:8080",
        "https://a-b.example.org:443",
    ] {
        assert!(is_address(good), "{good}");
    }
    for bad in [
        "slack.com",
        "ftp://slack.com",
        "https://slack.com/",
        "https://me:pw@slack.com",
        "https://slack.com?x",
        "https://slack.com:99999",
        "https://slack.com:",
        "https://{a,b}.com",
        "https://.com",
        "https://",
    ] {
        assert!(!is_address(bad), "{bad}");
    }
}

#[test]
fn an_approval_goes_for_the_same_hosts_and_secrets() {
    let one = read(&sample()).unwrap();
    let mut next = one.clone();
    next.version = "1.3.0".into();
    next.config.clear();
    next.hosts[0].description = "Slack".into();
    assert!(one.asks_the_same(&next));
    next.hosts.push(Host {
        name: "more".into(),
        ..Host::default()
    });
    next.secrets[0].host = "more".into();
    assert!(!one.asks_the_same(&next));
}

#[test]
fn a_setting_fits_its_type() {
    let number = Field {
        kind: FieldType::Number,
        ..Field::default()
    };
    // What the plugin gets is JSON, which has none of these.
    for text in ["+3", ".5", "5.", "05"] {
        assert!(Manifest::misfit(&number, text).is_some(), "{text}");
    }
    let field = |kind| Field {
        name: "x".into(),
        kind,
        options: vec!["a".into()],
        ..Field::default()
    };
    for (kind, good, bad) in [
        (FieldType::Number, "1.5", "many"),
        (FieldType::Boolean, "true", "yes"),
        (FieldType::Choice, "a", "b"),
    ] {
        assert_eq!(Manifest::misfit(&field(kind), good), None);
        assert!(Manifest::misfit(&field(kind), bad).is_some());
    }
}
