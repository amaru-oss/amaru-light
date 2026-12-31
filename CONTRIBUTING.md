# Contributing to Amaru Light

Thanks for helping. This page says how to propose a change and what a pull
request needs before it is merged. How to build, test and run the code is in
[development](https://github.com/amaru-oss/amaru-docs/blob/main/08%20Engineering/amaru-light/development.md); how the code is laid out is in
[architecture](https://github.com/amaru-oss/amaru-docs/blob/main/08%20Engineering/amaru-light/architecture.md).

By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).
Report security problems privately, as [SECURITY.md](SECURITY.md) says, never
in a public issue.

## Before you start

- **Bugs**: open an issue with the bug form. Include the version
  (`amaru --version`), how you run it and the output of `amaru doctor`.
- **Features**: open an issue with the feature form first, so the idea can be
  agreed on before you spend time on code. Small fixes, typos and docs can go
  straight to a pull request.
- **User documentation** lives on the
  [Amaru website](https://amaru-oss.github.io/docs/amaru-light), in another
  repository.
- **Decisions and developer documentation** live in the
  [Amaru knowledge base](https://github.com/amaru-oss/amaru-docs), not here.

## Set up

You need Rust at the release pinned in `rust-toolchain.toml`, a C compiler,
Node.js 22 or later, and Podman or Docker for the image checks.

```sh
make install        # the web page, then target/release/amaru, amaru-guard and amaru-bot
make check          # cargo fmt --check, clippy -D warnings, cargo test
make test-fast      # cargo test without the slow lifecycle:: and scheduler:: tests
make itest          # amaru serve end to end against simhub (needs gh)
make web-check      # the web page: type check, lint, unused code, format check, tests, build
```

`make check`, `make web-check` and `make itest` (the end-to-end scenarios)
are what CI runs. Before a push, `make fmt-check`, `make clippy`,
`make test-fast` and the `lifecycle::`, `scheduler::` or `tests/serve.rs`
tests related to your change are enough: CI runs the rest. Run `make image-check` too when you change the
`Containerfile`, `packaging/` or anything the image copies. The tests need no credentials and no network.

## Make the change

1. Fork the repository and branch from `main`. Name the branch after the
   kind of change and the issue, for example `feat/42-jira-labels` or
   `fix/57-stuck-review`.
2. Keep the change focused on one thing. Unrelated refactors go in their own
   pull request.
3. Follow the rules in [development](https://github.com/amaru-oss/amaru-docs/blob/main/08%20Engineering/amaru-light/development.md): no
   `unwrap`, `expect`, `panic` or `unsafe` outside tests, short functions,
   and no blocking threads in the daemon.
4. Add or change tests with the code, including an end-to-end scenario for
   a change to what the bot does: see [Testing a change](#testing-a-change).
5. Update what the change makes stale: `examples/*.yaml`, `README.md` and
   code comments here, and the notes in the
   [knowledge base](https://github.com/amaru-oss/amaru-docs) in a pull request
   there, which you link. A new setting needs an entry in the example
   files, which the tests load.

### Testing a change

Every change comes with tests, at two levels:

- **Unit and component tests** for the logic itself, next to the code.
  `src/testing.rs` has the shared test doubles: an in-memory forge, a
  scripted agent and local Git remotes.
- **End-to-end scenarios** in `tests/serve.rs`, which `make itest` runs and
  CI runs on every pull request. Each scenario starts the real `amaru
  serve` with the real `gh` and Git, against simhub (a stand-in for GitHub
  backed by real Git repositories, and for Jira) and simhub-agent (an agent CLI that
  follows a script). A scenario reads as a user story: a person opens an
  issue, reviews, comments, pushes to `main` or merges, and the test checks
  what they would see on GitHub or Jira (pull requests, branches, comments,
  reactions) and what reached the agent.

A feature that changes what the bot does on GitHub or with the agent needs
an end-to-end scenario that shows it working from the user's side. That
covers a new kind of ticket or intake, a lifecycle or review step, how the
bot recovers from a failure or a restart, and a new agent driver. Add one
for a bug fix in those areas too, when the bug can be reproduced there:
the scenario must fail without the fix. A change to the web page alone,
docs, or a refactor that unit tests cover needs no scenario.

When you write one:

- Play the people through simhub's methods (`open_issue`, `add_review`,
  `add_line_comment`, `push`, `merge`, and `add_jira_issue` for Jira) and script the agent's turns in
  `scenario.json` (see the comment at the top of
  `simhub/src/bin/simhub-agent.rs`).
- Make GitHub fail with `fail` (before or after it acts), and crash the
  daemon with `kill` and `start`, to test recovery.
- Assert outcomes, not calls, and end with `check_invariants`.
- When Amaru starts calling GitHub in a new way, give simhub the route,
  keeping GitHub's rules: a test fails on any call simhub does not know.
  When you add a prompt template, add its marker to simhub-agent's `KINDS`.

`make itest` needs `gh` and Git 2.38 or later, and no credentials or
network.

### Changes to the web page

Screens are designed in `design/amaru-light.pen` (open it with the Pencil
app) and built in `web/`. Follow the design system
in [design-system](https://github.com/amaru-oss/amaru-docs/blob/main/08%20Engineering/amaru-light/design-system/README.md): use its tokens and
components rather than new colours or one-off styles. Check the page in
light and dark themes and at a narrow width.

Keep `design/amaru-light.pen` in step with the page when you add a component
or change a screen. This is recommended, not a merge blocker: if you do not
update it, open a follow-up issue for the design work and link it in the pull
request.

When a change adds or alters a screen, add it to `SCREENS` in
`web/e2e/screenshots.spec.ts` and give `web/e2e/fixtures.ts` the made-up API
answers it needs, so that its screenshots show the change.

### Working with a coding agent

Agent-written changes are welcome, and held to the same standard. The
[engineering skills](.claude/skills/README.md) tell an agent how each kind of
change is made here; point your agent at them. You are responsible for
reading and understanding what you submit.

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org): the release
notes are generated from them.

```text
feat: edit a runtime's extra arguments on the web page
fix: keep account directories in the state directory next to the database
docs: describe the setup, stored settings and the optional daemon file
```

Common types are `feat`, `fix`, `docs`, `test`, `refactor`, `build`, `ci`
and `chore`. Write the subject in the imperative, in lower case, without a
full stop, and say what changes for the user rather than which file changed.

## Pull requests

- Fill in the pull request template and link the issue (`Closes #42`).
- CI must pass.
- For a change to the web page, do not take or attach screenshots: a
  reviewer does that after reviewing the pull request
  ([development](https://github.com/amaru-oss/amaru-docs/blob/main/08%20Engineering/amaru-light/development.md#screenshots)). Do not commit
  screenshots to the repository.
- A maintainer reviews every pull request. Expect questions; reply in the
  thread and push fixes as new commits. A maintainer merges it once
  approved.

## License

Amaru Light is licensed under the [Apache License, Version 2.0](LICENSE). By
contributing you agree that your contribution is licensed under the same
terms.
