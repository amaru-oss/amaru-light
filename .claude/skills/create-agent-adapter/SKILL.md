---
name: create-agent-adapter
description: Add support for a new agent CLI (a driver) to Amaru Light, or change an existing one (Claude Code, Codex, IBM Bob, OpenCode) — turn arguments, session resume, stream-json parsing into AgentEvents, cost and turn usage, environment, accounts and config directories, sign-in, install, setup and its web runtime card. Use when integrating a new coding agent CLI or fixing how one is driven. Not for roles, profiles or prompts (use create-agent-role or define-agent-capabilities).
---

# Create an agent adapter

## Purpose

Amaru drives agent CLIs, not SDKs: one resumable, streaming session per
ticket. An adapter (a `Driver` in `src/agent/`) turns a `Turn` into
command-line arguments and the CLI's output stream into events and a
`TurnResult`. Everything provider-specific stays in the adapter and in the
driver's defaults; the lifecycle never branches on the provider.

## Context and prerequisites

- `src/agent/mod.rs`: `Turn`, `AgentEvent` (`Session`, `Text`, `Tool`,
  `Retry`, `Finished`), `TurnResult` (`session_id`, `text`, `is_error`,
  `cost_usd`, `turns`, `exit`, `stderr`, `retry`), `trait Driver` (`args`,
  `parse`, `env`), `Agent::run` (timeouts, idle detection and cancellation
  come from `process::run_watched`, not the driver).
- Existing drivers to copy: `claude.rs` (simplest), `codex.rs`,
  `opencode.rs` (sets a config directory through `env`), `bob.rs` (keeps
  state across lines).
- `agent-cli/src/lib.rs`: `Cli`, the facts about a CLI, for the daemon and
  Runtime (its word in the contract of Runtime, name, vendor, package, install notice, sign-in,
  status and sign-out arguments, the status text that means signed out,
  account variable, instructions file, whether it takes a reasoning effort
  or an endpoint). The daemon asks for them through `DriverKind::cli()` in
  `src/agent/cli.rs`, which also has the code of each driver.
- `DriverKind` and `DriverKind::ALL` in `src/settings.rs`.
- Places the compiler does not point at: `RESERVED` in `src/configure.rs`
  (variables that move a CLI's directory) and the suggested secrets in
  `src/web/config.rs`.
- On the page: `Driver` in `web/src/lib/api/types.ts`, the driver tables
  and order in `web/src/lib/setup.ts`, `DRIVERS` in
  `web/src/features/setup/dialogs.tsx`, and the `'opencode'` checks that
  show the endpoint form (`setup.ts`, `features/agents/runtime-*.tsx`).
- The CLI's own documentation for its headless/JSON mode, resume flag,
  sign-in and where it keeps credentials. Fetch current docs; do not rely
  on memory.

## Procedure

1. **Check the CLI can be driven**: a non-interactive mode reading the
   prompt from stdin, a machine-readable event stream, a session id it
   prints and a way to resume it. Without resume, say so: the daemon's
   "one session per ticket" principle then falls back to a context pack
   on every turn — get the user's approval first.
2. **Driver** — `src/agent/<name>.rs` implementing `Driver`. `args` builds
   a new or resumed turn and appends `settings.args` last; `parse` reads
   one line, updates `TurnResult`, and returns at most one event. Ignore
   lines it does not know. Report reconnects as `AgentEvent::Retry` so idle
   detection does not count them as progress.
3. **Usage** — fill `cost_usd` and `turns` when the CLI reports them;
   leave them `None` otherwise. Do not estimate.
4. **Errors** — set `is_error` from the CLI's own error flag; the process
   exit code is recorded by `Agent::run`. Do not swallow stderr.
5. **Accounts** — find the variable or flag that moves the CLI's config
   directory, so two accounts never share credentials
   (`Cli::account_variable`). If none exists, accounts for that
   driver must be refused, not shared.
6. **Kind and facts** — add the `DriverKind` variant, list it in
   `DriverKind::ALL`, and write its `Cli` in `agent-cli/src/lib.rs` and list that in `ALL` there:
   the compiler asks for every field and for the arms in `src/agent/cli.rs`.
   Runtime takes only the kinds of the contract, so a new one needs a release
   of the contract first. Do not match on
   `DriverKind` anywhere else.
   Then go through the places above that the compiler does not check.
7. **Web** — the places on the page listed above. Use create-ui-component
   if the card needs a new state.
8. **Docs and examples** — the drivers table in `amaru-docs/08 Engineering/amaru-light/architecture.md`, a
   commented runtime in `examples/daemon.yaml`.

## Architectural constraints

- No provider SDKs; drive the CLI through `process`.
- Do not force capabilities a CLI lacks (tool events, cost); leave them
  empty.
- Do not add a trait method for one provider; use `env` or the settings.
- The agent never pushes or opens pull requests whatever the CLI allows;
  the result contract tells it so.
- Tests must not touch real credentials or network.

## Validation

- Unit tests in the driver file: `args` for new and resumed turns (model,
  extra args last); `parse` over a recorded stream sample including a
  malformed line, an error result and the session id.
- A run through `Agent::run` with a fake CLI script, as in the tests at
  the bottom of `src/agent/mod.rs`.
- `src/settings.rs` tests load `examples/daemon.yaml` with the new runtime.
- `env -u CLAUDE_CONFIG_DIR -u CODEX_HOME make check`, `make web-check`.
- By hand, when the CLI is installed: `amaru doctor`, sign in from the
  Runtimes page, run one ticket ([validation.md](../_reference/validation.md)).

## Deliverables

The driver with tests, the kind wired through settings, accounts, setup and
the web page, and the docs table and example updated.

## References

- `amaru-docs/08 Engineering/amaru-light/architecture.md` "Agent drivers"
- Skills: debug-agent-execution, create-agent-role
