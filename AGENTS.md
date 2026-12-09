# AGENTS.md

Instructions for AI coding agents (Claude Code, Codex, etc.) working on this
repository.

## Project overview

Amaru Light is a personal daemon that turns GitHub and Jira issues into pull
requests using an agent CLI (Claude Code, Codex, IBM Bob or OpenCode). It is
built in Rust with a React/TypeScript web interface.

### Repo layout

| Directory | What it holds |
| --- | --- |
| `src/` | Rust daemon: scheduler, lifecycle, agent drivers, forge, store, settings, web API |
| `web/` | React/TypeScript web page (TanStack Router, Query, Tailwind CSS, Radix UI) |
| `guard/` | `amaru-guard` crate: prompt injection classifier (ONNX Runtime) |
| `bot/` | `amaru-bot` crate: runs coding bots in containers |
| `prompts/` | Prompt templates compiled into the binary |
| `docs/` | Developer documentation (architecture, development, releasing) |
| `examples/` | Example configuration files (loaded by tests) |
| `design/` | Pencil design files for the web page |
| `tests/` | End-to-end CLI tests |
| `scripts/` | Build and packaging scripts |

### Key documents

- [docs/development.md](docs/development.md) — building, testing, linting and CI
- [docs/architecture.md](docs/architecture.md) — principles, components, modules and the ticket lifecycle
- [CONTRIBUTING.md](CONTRIBUTING.md) — how to propose a change and what a pull request needs

## Pre-push checks

Run these before pushing. They match what CI runs.

```sh
make check        # cargo fmt --all -- --check, cargo clippy --locked --workspace --all-targets -- -D warnings, cargo test --locked --workspace
make web-check    # cd web && npm ci && npm run typecheck && npm run lint && npm run format:check && npm test && npm run build
```

When you only change Rust code, `make check` is enough. When you only change
files in `web/`, `make web-check` is enough. Run both if you change both.

Run `make image-check` too when you change the `Containerfile`, `packaging/`
or anything the image copies.

## Auto-fix

```sh
make fmt                      # fix Rust formatting (cargo fmt --all)
cd web && npm run format      # fix web formatting (Prettier)
```

## Code rules

- No `unwrap`, `expect`, `panic` or `unsafe` outside tests.
- No `std::thread::spawn` or `std::thread::sleep` — the daemon runs on tokio.
- Use [Conventional Commits](https://www.conventionalcommits.org) for commit messages.
- A new setting needs an entry in the example files (`examples/`), which the tests load.
- When running tests from an agent session, unset `CLAUDE_CONFIG_DIR` and
  `CODEX_HOME` first so the tests cannot touch the session's agent settings.
