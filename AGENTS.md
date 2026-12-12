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
- Untrusted text must go through the prompt guard before an agent reads it.
  Untrusted text is anything written by third parties or produced by an
  automated source: issue titles, bodies and comments (GitHub or Jira),
  pull request reviews and comments, CI and project check output, and any
  new source of the same kind. Screen it with the helpers in
  `src/lifecycle/screen.rs` (`screen_or_block`, `screen_issue`,
  `screen_feedback`) on every path that puts it in a prompt, including
  workflow steps.
  - Exceptions: guidance a user gives directly (the web page, or
    `amaru guide` on the command line), and text Amaru produces itself
    (role text, prompt templates, handovers between steps).
  - Pick the `GuardInput` (`src/settings.rs`) that matches the kind of
    source. Add a variant only for a new kind, and update
    `default_guard_inputs` and `examples/` when you do.
- When running tests from an agent session, unset `CLAUDE_CONFIG_DIR` and
  `CODEX_HOME` first so the tests cannot touch the session's agent settings.

## UI and Design Guidelines

When a pull request includes UI changes, all applicable guidelines in this section must be followed.

### Design consistency

- Strictly follow the existing design system. Never invent colors, typography, spacing, shadows, border radii, or other design tokens.
- Reuse existing design tokens, styles, and components whenever possible.
- If a required design token or component does not exist, evaluate whether the existing design system can accommodate the requirement before introducing anything new.
- New UI components must be implemented in the application and added to `design/amaru-light.pen`, following the existing design system and component conventions.
- Document new components and their variants, states, and usage conventions as appropriate.
- Preserve visual consistency across existing screens and components.

### Pencil design file

- The canonical Pencil design file is `design/amaru-light.pen`.
- Keep `design/amaru-light.pen` synchronized with the implemented UI.
- When introducing new components or significantly changing existing UI, update the corresponding designs in `design/amaru-light.pen` using [Pencil](https://www.pen.dev/).
- Pencil can be used in either headless or graphical mode, depending on the available environment and workflow.
- Never create duplicate Pencil files or alternative design files elsewhere in the repository.
- Updating `design/amaru-light.pen` is recommended but is not a merge blocker.
- If the design file is not updated as part of the pull request, create a follow-up GitHub issue describing the required design synchronization work. Reference that issue in the pull request.

### Screenshots

- Do not take screenshots or add them to pull requests: a reviewer does
  that after reviewing (see [docs/development.md](docs/development.md#screenshots)).
- When a change adds or alters a screen, add it to `SCREENS` in
  `web/e2e/screenshots.spec.ts`, and give `web/e2e/fixtures.ts` the API
  answers it needs, so that the screenshots show the change.
- Fixtures hold made-up data only: never credentials, tokens or real user
  data.

### Component states and responsiveness

- New components must account for all relevant interaction states, including loading, empty, error, disabled, hover, focus, and active states, where applicable.
- Ensure UI changes preserve accessibility and keyboard navigation.
- Maintain responsive behavior across supported screen sizes, especially desktop and mobile.
- Reuse existing responsive patterns and breakpoints instead of introducing arbitrary values.

### Frontend dependencies

- Avoid adding frontend dependencies unless they provide clear and necessary value.
- Before introducing a dependency, check whether the requirement can be satisfied with existing libraries, components, browser APIs, or project utilities.
- Prefer native platform capabilities and existing project dependencies over introducing new packages.
- Avoid dependencies that duplicate existing functionality.
- Any new dependency must have a clear justification in the pull request.

### Asset format preference

When selecting or introducing visual assets, prefer the following formats, in order:

1. **SVG** — preferred for icons, logos, illustrations, and scalable vector graphics.
2. **WebP** — preferred for photographic and raster images where vector graphics are not suitable.
3. **PNG** — use when lossless raster quality, transparency, or compatibility is required.
4. **JPEG/JPG** — use primarily for photographs when the alternatives are not appropriate.

- Prefer vector assets whenever possible.
- Optimize raster assets for web delivery.
- Avoid unnecessarily large assets and redundant image formats.
- Do not replace existing assets or introduce new ones without considering their impact on bundle size and visual quality.
