# Contributing to Amaru Light

Thanks for helping. This page says how to propose a change and what a pull
request needs before it is merged. How to build, test and run the code is in
[docs/development.md](docs/development.md); how the code is laid out is in
[docs/architecture.md](docs/architecture.md).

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
  repository. This repository holds the developer documentation in `docs/`.

## Set up

You need Rust at the release pinned in `rust-toolchain.toml`, a C compiler,
Node.js 22 or later, and Podman or Docker for the image checks.

```sh
make install        # the web page, then target/release/amaru, amaru-guard and amaru-bot
make check          # cargo fmt --check, clippy -D warnings, cargo test
make web-check      # the web page: type check, lint, format check, tests, build
```

`make check` and `make web-check` are what CI runs. Run `make image-check`
too when you change the `Containerfile`, `packaging/` or anything the image
copies. The tests need no credentials and no network.

## Make the change

1. Fork the repository and branch from `main`. Name the branch after the
   kind of change and the issue, for example `feat/42-jira-labels` or
   `fix/57-stuck-review`.
2. Keep the change focused on one thing. Unrelated refactors go in their own
   pull request.
3. Follow the rules in [docs/development.md](docs/development.md): no
   `unwrap`, `expect`, `panic` or `unsafe` outside tests, short functions,
   and no blocking threads in the daemon.
4. Add or change tests with the code. Unit tests live next to the code;
   `src/testing.rs` has the shared test doubles.
5. Update the docs the change makes stale: `docs/`, `examples/*.yaml`,
   `README.md` and code comments. A new setting needs an entry in the example
   files, which the tests load.

### Changes to the web page

Screens are designed in `design/amaru-light.pen` (open it with the Pencil
app) and built in `web/`. Follow the design system
in [docs/design-system/](docs/design-system/README.md): use its tokens and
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
  ([docs/development.md](docs/development.md#screenshots)). Do not commit
  screenshots to the repository.
- A maintainer reviews every pull request. Expect questions; reply in the
  thread and push fixes as new commits. A maintainer merges it once
  approved.

## License

Amaru Light is licensed under the [Apache License, Version 2.0](LICENSE). By
contributing you agree that your contribution is licensed under the same
terms.
