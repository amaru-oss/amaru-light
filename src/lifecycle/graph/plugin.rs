//! Plugin steps: one run of an installed plugin, in a process of its own.
//!
//! The plugin reports outputs and how it ended; the engine decides what
//! follows. What it reports is text of a third party: it is checked against the
//! outputs it declares and goes through the prompt guard, since a later step may
//! give it to an agent.

use super::{Exec, agent::Task};
use crate::{
    lifecycle::{Job, blocked},
    plugins::{
        Plugin, PluginVersion,
        gate::Gate,
        host::{self, Call, Ran},
        misused, typed, usable,
    },
    process,
    settings::{GuardInput, ProjectSettings},
    workflow::{
        model::{Field, PluginStep},
        plan::{Outcome, OutcomeKind},
        validate::TICKET,
    },
};
use amaru_plugin::protocol::{Ended, Input, Ticket};
use amaru_support::http::Curl;
use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, time::Duration};

/// The event before the first request of a step that may change something.
const WROTE: &str = "PLUGIN_WROTE";
/// The event that keeps what a plugin reported when the guard stopped the step.
const HELD: &str = "PLUGIN_HELD";
/// The most text a plugin may report.
const MAX_OUTPUTS: usize = 64 * 1024;
/// The longest reason of a plugin that failed or needs a person.
const MAX_REASON: usize = 2_000;

/// A setting with each `{{name}}` replaced by what `value` has for it. One
/// pass: a value that has a placeholder of its own keeps it.
fn filled(text: &str, value: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{") {
        let Some((name, next)) = after.split_once("}}") else {
            break;
        };
        out.push_str(before);
        let value = value(name).ok_or_else(|| {
            format!("the setting reads {{{{{name}}}}}, which no step reported in this run")
        })?;
        out.push_str(&value);
        rest = next;
    }
    out.push_str(rest);
    Ok(out)
}

/// The settings of a step as the plugin gets them, a JSON object.
fn settings(
    fields: &[Field],
    step: &PluginStep,
    value: &dyn Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let mut out = Map::new();
    for field in fields {
        let Some(text) = step.config.get(&field.name).filter(|t| !t.is_empty()) else {
            continue;
        };
        let text = filled(text, value)?;
        out.insert(field.name.clone(), typed(field, &text)?);
    }
    Ok(Value::Object(out).to_string())
}

/// The outputs a plugin reports, when they are the ones it declares.
fn outputs(text: &str, fields: &[Field]) -> Result<Map<String, Value>, String> {
    if text.len() > MAX_OUTPUTS {
        return Err(format!(
            "the outputs are larger than {} KB",
            MAX_OUTPUTS >> 10
        ));
    }
    let mut out: Map<String, Value> =
        serde_json::from_str(text).map_err(|e| format!("the outputs are no JSON object: {e}"))?;
    out.retain(|_, value| !value.is_null());
    if let Some(name) = out.keys().find(|k| !fields.iter().any(|f| f.name == **k)) {
        return Err(format!("it does not declare the output \"{name}\""));
    }
    for field in fields {
        match out.get(&field.name) {
            Some(value) => {
                if let Some(why) = super::agent::field_error(field, value) {
                    return Err(why);
                }
            }
            None if field.required => {
                return Err(format!("it does not report the output \"{}\"", field.name));
            }
            None => {}
        }
    }
    Ok(out)
}

/// How the step ended, by what the plugin says.
fn outcome(ended: Ended, fields: &[Field]) -> Outcome {
    let stopped = |kind, why: &str| Outcome {
        error: Some(process::tail(why.trim(), MAX_REASON)),
        ..Outcome::of(kind)
    };
    match ended {
        Ended::Completed(text) => match outputs(&text, fields) {
            Ok(outputs) => Outcome {
                outputs,
                ..Outcome::of(OutcomeKind::Completed)
            },
            Err(why) => stopped(
                OutcomeKind::Failed,
                &format!("the plugin's result was not valid: {why}"),
            ),
        },
        Ended::Failed(why) => stopped(OutcomeKind::Failed, &why),
        Ended::Blocked(why) => stopped(OutcomeKind::Blocked, &why),
    }
}

/// Everything a later step may read of an outcome.
fn told(outcome: &Outcome) -> String {
    let texts = outcome.outputs.values().map(|v| match v {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    let all: Vec<String> = texts.chain(outcome.error.clone()).collect();
    all.join("\n\n")
}

/// The version the step names. What keeps it from running is for a person.
fn runnable<'p>(plugin: Option<&'p Plugin>, spec: &PluginStep) -> Result<&'p PluginVersion> {
    let version =
        usable(plugin, spec, &|name| process::env_var(name).is_some()).map_err(blocked)?;
    match misused(version, spec).first() {
        Some(why) => Err(blocked(why.clone())),
        None => Ok(version),
    }
}

impl Job<'_> {
    pub(super) async fn plugin_step(&mut self, t: &Task<'_>, spec: &PluginStep) -> Result<Exec> {
        let plugin = self.svc.store.plugin(&spec.plugin)?;
        let version = runnable(plugin.as_ref(), spec)?;
        if let Some(outcome) = self.held(t)? {
            return self.passed_on(t, spec, outcome).await;
        }
        if let Some(request) = self.wrote_before(t)? {
            return Err(blocked(format!(
                "the plugin {} was interrupted after it sent a request that may have changed \
                 something ({request}). Look whether it did before you let the step run again.",
                spec.plugin
            )));
        }
        let ran = Box::pin(self.run_plugin(t, spec, version)).await?;
        self.event(
            "PLUGIN_RAN",
            &json!({ "node": t.node.id, "plugin": spec.plugin, "version": spec.version,
                     "requests": ran.sent, "log": ran.log }),
        )?;
        let outcome = outcome(ran.ended, &version.manifest.outputs);
        self.passed_on(t, spec, outcome).await
    }

    /// End the step with `outcome` once the guard passed its text. A completed
    /// one is kept when it does not: a person who lets the text through gets
    /// this result, without a second run that sends everything again.
    async fn passed_on(
        &mut self,
        t: &Task<'_>,
        spec: &PluginStep,
        outcome: Outcome,
    ) -> Result<Exec> {
        let what = format!("what the plugin {} reported", spec.plugin);
        let text = told(&outcome);
        let screened = Box::pin(self.screen_or_block(GuardInput::Issue, &what, &text)).await;
        if screened.is_err() && outcome.kind == OutcomeKind::Completed {
            let kept = json!({ "node": t.node.id, "visit": t.step.visit,
                               "plugin": spec.plugin, "outputs": outcome.outputs });
            self.event(HELD, &kept)?;
        }
        screened.map(|()| Exec::Ended(Box::new(outcome)))
    }

    /// What the plugin reported when the guard stopped this visit of the step.
    fn held(&self, t: &Task<'_>) -> Result<Option<Outcome>> {
        let last = self
            .svc
            .store
            .last_node_event(t.run.id, HELD, &t.node.id)?
            .filter(|e| e.payload["visit"] == json!(t.step.visit));
        Ok(last.map(|e| Outcome {
            outputs: e.payload["outputs"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
            ..Outcome::of(OutcomeKind::Completed)
        }))
    }

    /// The first request that must not go out twice, when this same step sent
    /// one before it was interrupted. A step that a person lets run again is
    /// another one.
    fn wrote_before(&self, t: &Task<'_>) -> Result<Option<String>> {
        let last = self
            .svc
            .store
            .last_node_event(t.run.id, WROTE, &t.node.id)?
            .filter(|e| e.step_id == Some(t.step.id));
        let text = |e: &Value, name: &str| e[name].as_str().unwrap_or_default().to_owned();
        Ok(last.map(|e| {
            let e = &e.payload["request"];
            format!(
                "{} {}{}",
                text(e, "method"),
                text(e, "host"),
                text(e, "path")
            )
        }))
    }

    async fn run_plugin(
        &self,
        t: &Task<'_>,
        spec: &PluginStep,
        version: &PluginVersion,
    ) -> Result<Ran> {
        let approval = version.approval.as_ref().context("nobody approved it")?;
        let values = self.plugin_values(t)?;
        let config = settings(&version.manifest.config, spec, &|name| {
            values.get(name).cloned()
        })
        .map_err(blocked)?;
        let input = Input {
            ticket: self.plugin_ticket(),
            config,
        };
        let file = self.svc.store.plugin_file(&spec.plugin, &spec.digest)?;
        let call = Call {
            program: &self.svc.plugin_host,
            file: &file,
            input,
            timeout: Duration::from_secs(u64::from(spec.timeout_seconds)),
            cancel: self.cancel.clone(),
            before_write: &|request| {
                let wrote = json!({ "node": t.node.id, "plugin": spec.plugin, "request": request });
                self.event(WROTE, &wrote)
            },
        };
        let mut gate = Gate::new(&Curl, version, approval, &|name| process::env_var(name));
        Box::pin(host::run(call, &mut gate)).await
    }

    /// The ticket as a plugin sees it.
    fn plugin_ticket(&self) -> Ticket {
        let t = &self.ticket;
        let web = self.svc.settings.daemon.github_url();
        let provider = self
            .svc
            .settings
            .project(&t.repo)
            .map(ProjectSettings::provider);
        let link = t.subject().link(&t.repo, provider.as_deref(), &web);
        Ticket {
            repo: t.repo.clone(),
            number: t.key.clone().unwrap_or_else(|| t.number.to_string()),
            title: t.title.clone(),
            url: link.unwrap_or_else(|| format!("{web}/{}/issues/{}", t.repo, t.number)),
            pull_request: t.pr_number.map(|n| format!("{web}/{}/pull/{n}", t.repo)),
        }
    }

    /// What the placeholders in a setting may name (`validate::TICKET_FIELDS`
    /// and the outputs of earlier steps).
    fn plugin_values(&self, t: &Task<'_>) -> Result<HashMap<String, String>> {
        let ticket = self.plugin_ticket();
        let summary = self.ticket.summary.clone().unwrap_or_default();
        let mut values: HashMap<String, String> = self.prior_outputs(t)?.into_iter().collect();
        for (name, value) in [
            ("repo", ticket.repo),
            ("number", ticket.number),
            ("title", ticket.title),
            ("url", ticket.url),
            ("pull_request", ticket.pull_request.unwrap_or_default()),
            ("summary", summary),
        ] {
            values.insert(format!("{TICKET}.{name}"), value);
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests;
