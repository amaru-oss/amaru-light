use super::*;
use crate::testing::{plugin_manifest, plugin_step};
use amaru_plugin::manifest::Secret;

fn version(approval: Option<Approval>) -> PluginVersion {
    PluginVersion {
        version: "1.0.0".into(),
        digest: "sha256:1".into(),
        source: String::new(),
        size: 1,
        manifest: serde_json::from_value(plugin_manifest("1.0.0")).unwrap(),
        approval,
        created_at: String::new(),
    }
}

fn approval() -> Approval {
    serde_json::from_value(serde_json::json!({
        "hosts": {"api": "https://api.example.com"}, "secrets": {"TOKEN": "CHAT_TOKEN"}
    }))
    .unwrap()
}

fn installed() -> Plugin {
    Plugin {
        id: "say".into(),
        enabled: true,
        versions: vec![version(Some(approval()))],
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn an_approval_covers_what_the_plugin_needs() {
    let manifest = version(None).manifest;
    let mut written = approval();
    written
        .hosts
        .insert("api".into(), " HTTPS://API.example.com/ ".into());
    assert_eq!(written.clean(&manifest).unwrap(), approval());
    let refused = |change: &dyn Fn(&mut Approval)| {
        let mut a = approval();
        change(&mut a);
        format!("{:#}", a.clean(&manifest).unwrap_err())
    };
    let host = |name: &str, address: &str| (name.to_owned(), address.to_owned());
    assert!(refused(&|a| a.hosts.clear()).contains("approve an address for api"));
    assert!(refused(&|a| a.hosts.extend([host("api", "example.com")])).contains("must be like"));
    assert!(refused(&|a| a.hosts.extend([host("x", "https://x.com")])).contains("no host x"));
    assert!(refused(&|a| a.secrets.extend([host("X", "Y")])).contains("no secret X"));
    assert!(refused(&|a| a.secrets.extend([host("TOKEN", " ")])).contains("secret for TOKEN"));
}

#[test]
fn an_optional_secret_may_be_left_out() {
    let mut manifest = version(None).manifest;
    manifest.secrets = vec![Secret {
        name: "TOKEN".into(),
        host: "api".into(),
        ..Secret::default()
    }];
    let mut a = approval();
    a.secrets.clear();
    assert_eq!(a.clone().clean(&manifest).unwrap(), a);
}

#[test]
fn says_why_a_step_cannot_run_its_plugin() {
    let mut step = plugin_step("sha256:1");
    let why = |plugin: Option<&Plugin>, step: &PluginStep, set: bool| {
        usable(plugin, step, &|_| set).err().unwrap_or_default()
    };
    let good = installed();
    assert_eq!(why(Some(&good), &step, true), "");
    assert!(why(Some(&good), &step, false).contains("needs the secret CHAT_TOKEN"));
    assert!(why(None, &step, true).contains("not installed"));
    let off = Plugin {
        enabled: false,
        ..installed()
    };
    assert!(why(Some(&off), &step, true).contains("turned off"));
    let open = Plugin {
        versions: vec![version(None)],
        ..installed()
    };
    assert!(why(Some(&open), &step, true).contains("Nobody approved"));
    step.digest = "sha256:2".into();
    assert!(why(Some(&good), &step, true).contains("not the file"));
    step.version = "2.0.0".into();
    assert!(why(Some(&good), &step, true).contains("say 2.0.0 is not installed"));
}

#[test]
fn says_what_is_wrong_with_the_settings_of_a_step() {
    let v = version(None);
    let mut step = plugin_step("sha256:1");
    assert_eq!(misused(&v, &step), Vec::<String>::new());
    step.config.insert("times".into(), "{{plan.count}}".into());
    assert_eq!(misused(&v, &step), Vec::<String>::new());
    step.config.insert("times".into(), "often".into());
    step.config.insert("other".into(), "x".into());
    step.config.remove("text");
    step.outputs.clear();
    let all = misused(&v, &step).join(" ");
    for part in [
        "times is not a number",
        "no setting other",
        "setting text",
        "outputs",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
}

#[test]
fn a_plugin_gets_settings_as_their_type() {
    let field = |kind| Field {
        name: "x".into(),
        kind,
        ..Field::default()
    };
    use crate::workflow::model::FieldType::{Boolean, Number, Text};
    assert_eq!(typed(&field(Text), "3").unwrap(), "3");
    assert_eq!(typed(&field(Number), " 3 ").unwrap(), 3);
    assert_eq!(typed(&field(Boolean), "true").unwrap(), true);
    assert!(typed(&field(Number), "x").is_err());
}
