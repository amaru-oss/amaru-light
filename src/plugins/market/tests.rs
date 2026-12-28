use super::*;
use crate::testing::{FakeForge, plugin_file, plugin_offer};
use serde_json::json;

fn index(plugins: &Value) -> Result<Index> {
    parse(json!({ "plugins": plugins }).to_string().as_bytes())
}

#[test]
fn one_broken_plugin_does_not_hide_the_others() {
    let good = plugin_offer("1.0.0");
    let with = |change: fn(&mut Value)| {
        let mut offer = good.clone();
        change(&mut offer);
        offer
    };
    let listed = json!([
        good,
        with(|o| o["manifest"]["version"] = "2.0.0".into()),
        with(|o| o["manifest"]["api"] = 9.into()),
        with(|o| o["file"] = "../say.wasm".into()),
        with(|o| o["digest"] = "sha256:12".into()),
        { "file": "a.wasm" },
    ]);
    let found = index(&listed).unwrap();
    assert_eq!(found.plugins.len(), 1);
    assert_eq!(found.plugins[0].manifest.version, "1.0.0");
    let why = [
        "twice",
        "interface 9",
        "no .wasm file",
        "digest",
        "Plugin 6: missing field",
    ];
    assert_eq!(found.problems.len(), why.len());
    for (problem, why) in found.problems.iter().zip(why) {
        assert!(problem.contains(why), "{problem}");
    }
}

#[test]
fn refuses_an_index_that_is_none_or_too_long() {
    assert!(parse(b"export default []").is_err());
    assert!(parse(br#"{"plugins":[],"run":"x"}"#).is_err());
    let many = |n: usize| index(&json!(vec![Value::Null; n]));
    assert!(many(MAX_PLUGINS).is_ok());
    assert!(many(MAX_PLUGINS + 1).is_err());
}

#[tokio::test]
async fn installs_only_the_file_the_index_lists() {
    let forge = FakeForge::default();
    let offer = Offer::read(plugin_offer("1.0.0")).unwrap();
    let get = async |offer: &Offer| download(&forge, "acme/plugins", offer).await;
    let error = get(&offer).await.unwrap_err();
    assert!(error.to_string().contains("has no file"), "{error:#}");
    let put = |file: Vec<u8>| forge.put_file("acme/plugins", &offer.file, file);
    put(plugin_file("1.0.0"));
    assert_eq!(get(&offer).await.unwrap(), plugin_file("1.0.0"));
    let mut hides = offer.clone();
    hides.manifest.hosts.clear();
    let error = get(&hides).await.unwrap_err();
    assert!(
        error.to_string().contains("asks for something else"),
        "{error:#}"
    );
    put(plugin_file("1.0.1"));
    let error = get(&offer).await.unwrap_err();
    assert!(
        error.to_string().contains("the digests differ"),
        "{error:#}"
    );
}

#[test]
fn takes_a_repository_by_name_or_address() {
    let web = "https://github.com";
    for text in [
        "acme/plugins",
        " https://github.com/acme/plugins/ ",
        "https://GitHub.com/acme/plugins.git",
    ] {
        assert_eq!(repository(text, web).unwrap(), "acme/plugins");
    }
    for text in [
        "",
        "plugins",
        "https://github.com",
        "https://github.com.evil.example/acme/plugins",
        "https://github.com/acme/plugins/tree/main",
        "acme/..",
    ] {
        assert!(repository(text, web).is_err(), "{text}");
    }
}
