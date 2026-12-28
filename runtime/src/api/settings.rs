//! What the settings of a project and the policy mean: the defaults, and the
//! rules that a schema cannot say.

use super::{Api, Failure, request::invalid};
use crate::domain::Refusal;
use amaru_contracts::{Problems, Schemas, signature};
use ring::digest::{SHA256, digest};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

pub const PROJECT: &str = "runtime/ProjectSettings.json";
/// Its `policy` has the defaults. `Policy.json` has them where they are filled in.
pub const POLICY: &str = "runtime/UpdatePolicy.json";

/// What the guard can screen.
const INPUTS: [&str; 3] = ["issue", "review", "checks"];
const LEVELS: [&str; 3] = ["lite", "balanced", "max"];

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> Refusal {
    Refusal::Failed(Box::new(error))
}

/// Settings with every default filled in. They are the same for the same
/// settings on every machine, and so is their digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub values: Value,
}

impl Resolved {
    /// `given` has to follow the schema with the name `schema`.
    pub fn new(schemas: &Schemas, schema: &str, given: &impl Serialize) -> Result<Self, Refusal> {
        let mut values = serde_json::to_value(given).map_err(broken)?;
        schemas.complete(schema, &mut values).map_err(broken)?;
        Ok(Self { values })
    }

    /// SHA-256 of the canonical form (RFC 8785), in hexadecimal digits.
    pub fn digest(&self) -> Result<String, Refusal> {
        let canonical = signature::canonical(&self.values).map_err(broken)?;
        let digest = digest(&SHA256, &canonical);
        Ok(digest.as_ref().iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// What settings must not be, although the schema allows it.
struct Rule {
    /// The problem, as in the contract's fixtures.
    id: &'static str,
    /// What has to hold.
    why: &'static str,
    /// Gets the repository of the project, and its settings with the defaults.
    broken: fn(&str, &Value) -> bool,
}

/// The rules of Amaru Light that a schema cannot say.
const RULES: [Rule; 9] = [
    Rule {
        id: "condition@/settings/fork",
        why: "fork is another repository than the project's",
        broken: |repository, s| is(&s["fork"], repository),
    },
    Rule {
        id: "condition@/settings/tracker/repository",
        why: "tracker.repository is another repository than the project's: leave it out",
        broken: |repository, s| is(&s["tracker"]["repository"], repository),
    },
    Rule {
        id: "condition@/settings/tracker/work",
        why: "tracker.work needs tracker.repository",
        broken: |_, s| !s["tracker"]["work"].is_null() && s["tracker"]["repository"].is_null(),
    },
    Rule {
        id: "condition@/settings/intake/brokenBuilds",
        why: "intake.brokenBuilds needs the issues of the project's own repository",
        broken: |_, s| {
            let tracker = &s["tracker"];
            let elsewhere = tracker["kind"] != "github" || !tracker["repository"].is_null();
            s["intake"]["brokenBuilds"] == true && elsewhere
        },
    },
    Rule {
        id: "required@/settings/review/reviewerProfileId",
        why: "a review by another agent needs review.reviewerProfileId",
        broken: |_, s| {
            let review = &s["review"];
            review["selfReview"] == "other_agent" && review["reviewerProfileId"].is_null()
        },
    },
    Rule {
        id: "condition@/settings/effort/max",
        why: "effort.max is not below effort.default",
        broken: |_, s| level(&s["effort"]["max"]) < level(&s["effort"]["default"]),
    },
    Rule {
        id: "required@/settings/effort/triageProfileId",
        why: "an adaptive plan or review needs effort.triageProfileId",
        broken: |_, s| {
            let adaptive = s["plan"] == "adaptive" || s["review"]["selfReview"] == "adaptive";
            adaptive && s["effort"]["triageProfileId"].is_null()
        },
    },
    Rule {
        id: "uniqueItems@/settings/pullRequestReview/reviewerProfileIds",
        why: "pullRequestReview.reviewerProfileIds has each profile once",
        broken: |_, s| {
            let reviewers = &s["pullRequestReview"]["reviewerProfileIds"];
            has_two(reviewers, ToString::to_string)
        },
    },
    Rule {
        id: "uniqueItems@/settings/effort/profiles",
        why: "effort.profiles has one profile for each phase and level",
        broken: |_, s| {
            let profiles = &s["effort"]["profiles"];
            has_two(profiles, |of| format!("{} {}", of["phase"], of["level"]))
        },
    },
];

/// GitHub does not tell names apart by their case.
fn is(value: &Value, repository: &str) -> bool {
    let value = value.as_str();
    value.is_some_and(|value| value.eq_ignore_ascii_case(repository))
}

fn level(value: &Value) -> Option<usize> {
    LEVELS.iter().position(|level| value == level)
}

/// Whether two items of a list have the same key.
fn has_two(list: &Value, key: impl Fn(&Value) -> String) -> bool {
    let mut seen = BTreeSet::new();
    let mut keys = list.as_array().into_iter().flatten().map(key);
    keys.any(|key| !seen.insert(key))
}

/// Refuse settings that contradict each other.
pub fn check_project(api: &Api, repository: &str, given: &impl Serialize) -> Result<(), Failure> {
    let settings = Resolved::new(&api.schemas, PROJECT, given)?.values;
    let broken = RULES.iter().filter(|r| (r.broken)(repository, &settings));
    let (ids, why): (Problems, Vec<&str>) = broken.map(|r| (r.id.to_owned(), r.why)).unzip();
    if ids.is_empty() {
        Ok(())
    } else {
        Err(Failure::Invalid(why.join("; "), ids))
    }
}

/// Refuse an input that nothing screens: it would look like protection.
pub fn check_policy(policy: &Value) -> Result<(), Failure> {
    let inputs = policy["guard"]["inputs"].as_array().into_iter().flatten();
    let mut inputs = inputs.filter_map(Value::as_str);
    if inputs.all(|input| INPUTS.contains(&input)) {
        return Ok(());
    }
    let message = format!("the guard screens only {}", INPUTS.join(", "));
    Err(invalid(message, "enum@/policy/guard/inputs"))
}
