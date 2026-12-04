# Amaru Light

A personal daemon that turns GitHub issues, or Jira issues, into pull
requests. It claims issues, works each one in a single agent CLI session
(Claude Code, Codex or IBM Bob), runs the project's checks, opens a pull
request and keeps fixing it from review feedback and CI until you merge it.
It never merges.

It is built for one person on a laptop, a home server or a cloud VM, not for
a team.

```text
claim → QUEUED → PREPARING → IMPLEMENTING → CHECKING → SELF_REVIEW → PUBLISHING
      → AWAITING_REVIEW ⇄ ADDRESSING_REVIEW → DONE (after you merge)
any step → BLOCKED (with the reason on the issue) → resumes when unblocked
```

Amaru Light is in alpha: no stable release yet, and settings can still
change between versions.

## Documentation

The user documentation lives in the
[Amaru website repository](https://github.com/amaru-oss/website/tree/main/content/docs/amaru-light):

| Page | For |
| --- | --- |
| [Install](https://github.com/amaru-oss/website/blob/main/content/docs/amaru-light/get-started/install.mdx) | Requirements, building from source, packages and the container image. |
| [Quickstart](https://github.com/amaru-oss/website/blob/main/content/docs/amaru-light/get-started/quickstart.mdx) | From an empty directory to a first pull request. |
| [How it works](https://github.com/amaru-oss/website/blob/main/content/docs/amaru-light/get-started/how-it-works.mdx) | Tickets, sessions, checks and reviews. |
| [Use](https://github.com/amaru-oss/website/tree/main/content/docs/amaru-light/use) | Claiming issues, Jira tickets, steering tickets, handling reviews. |
| [Operate](https://github.com/amaru-oss/website/tree/main/content/docs/amaru-light/operate) | Containers, GitHub access, the web interface, the prompt guard, troubleshooting. |
| [Reference](https://github.com/amaru-oss/website/tree/main/content/docs/amaru-light/reference) | The CLI, the daemon and project files, environment variables, the result file. |

## Quick start

```sh
make install                     # target/release/amaru and amaru-guard
mkdir -p ~/amaru && cp examples/daemon.yaml ~/amaru/amaru.yaml && cp examples/project.yaml ~/amaru/
# Edit ~/amaru/amaru.yaml (the agent) and ~/amaru/project.yaml (the repository).
export GH_TOKEN=...              # the bot account's token
target/release/amaru -c ~/amaru/amaru.yaml doctor
target/release/amaru -c ~/amaru/amaru.yaml serve
```

Container images are published to `ghcr.io/amaru-oss/amaru-light`:
`latest` for the newest release, `nightly` for `main`. See
[releasing](docs/releasing.md).

## Safety

Worktrees separate changes, but they are not a sandbox. The agent and the
checks run with the daemon user's permissions and environment. Run the
daemon in a container or a VM, with a bot token that can only reach the
repositories it works on. The daemon pushes only to the branches it created
and never merges. The prompt guard, on by default, screens issue text and
review feedback with a local prompt injection classifier before the agent
reads them.

## Development

```sh
make check          # cargo fmt --check, clippy -D warnings, cargo test
make image-check    # build the base image and smoke-test it (podman or docker)
```

| Document | For |
| --- | --- |
| [Development](docs/development.md) | Building, testing, linting and CI. |
| [Architecture](docs/architecture.md) | Principles, components, modules and the ticket lifecycle in the code. |
| [Releasing](docs/releasing.md) | Nightly builds, versions and making a release. |
| [The coding bot](docs/coding-bot.md) | Amaru Light's own bot, built from `coding-bot/`. |
| [A prompt to set up a coding bot](docs/coding-bot-prompt.md) | A prompt that has a coding agent make a project's bot image and settings. |

## License

Amaru Light is licensed under the [Apache License, Version 2.0](LICENSE).
