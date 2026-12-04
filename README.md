# Amaru Light

A personal daemon that turns GitHub issues, or Jira issues, into pull requests. It claims
issues, works each one in a single agent CLI session (Claude Code, Codex or IBM Bob),
runs the project's checks, opens a pull request and keeps fixing it from
review feedback and CI until you merge it. It never merges.

It is built for one person on a laptop, a home server or a cloud VM, not for a
team. The design and the reasons behind it are in [docs/design.md](docs/design.md).

| Guide | For |
| --- | --- |
| [Web interface](docs/web-ui.md) | Following tickets, claiming issues and signing agent CLIs in from the browser. |
| [Jira tickets](docs/jira.md) | Working on Jira issues, such as the ASF's `CAMEL-12345`, with the code and pull requests on GitHub. |
| [Configuration reference](docs/configuration.md) | Every key of the daemon and project files, with defaults. |
| [GitHub access](docs/github-access.md) | The bot account, its token, fork or direct pushes, and what works without write access. |
| [Build a project container](docs/building-project-containers.md) | A derived image with your agent CLI and toolchain. |
| [The coding bot](docs/coding-bot.md) | Amaru Light's own bot: building and running the image in `coding-bot/`. |
| [A prompt to set up a coding bot](docs/coding-bot-prompt.md) | Paste it into a coding agent in your project to get its image, settings and docs. |
| [Troubleshooting](docs/troubleshooting.md) | Following a ticket, and the errors you are likely to meet first. |
| [Migrating from v1](docs/migrating-from-v1.md) | Converting v1 settings, commands and containers. |

## How it works

```
claim → QUEUED → PREPARING → IMPLEMENTING → CHECKING → SELF_REVIEW → PUBLISHING
      → AWAITING_REVIEW ⇄ ADDRESSING_REVIEW → DONE (after you merge)
QUEUED → WAITING (for an issue it depends on) → QUEUED, by itself
any step → BLOCKED (with the reason on the issue) → resumes when unblocked
```

- **One agent session per ticket.** Implementation, check fixes, self-review
  and review rounds all resume the same CLI session, so the agent keeps its
  context and the prompt cache. If a session is lost, the daemon starts a new
  one with a compact context pack.
- **A result file, not prose.** At the end of every step the agent writes
  `.amaru/result.json` (done, blocked or needs clarification, with a summary,
  the assumptions it made and, to stop, a blocker). The daemon reads it
  instead of parsing the agent's output.
- **Only the change in the pull request.** The agent lists the files of its
  change in the result file and stages them by name. Amaru commits only
  those of the files it left behind, and before every push it sends back to
  the agent any other file the branch changes, such as build output, logs or
  scratch notes; what the agent still leaves there, Amaru takes out itself.
- **A senior engineer, not an intern.** Every turn starts with the agent's
  role ([prompts/role.md](prompts/role.md)): it owns the issue until it
  merges, decides what the issue leaves open and lists it under
  "Decisions to review" in the pull request, rebases and solves conflicts
  itself, and knows that Amaru pushes, opens the pull request and runs the
  checks. The role wins over user-wide and repository instructions about
  pushing, pull requests, approvals and questions. See
  [When it stops for you](#when-it-stops-for-you).
- **Deterministic checks.** The daemon runs the project's checks itself and
  sends the failures back to the same session, up to `max_fix_rounds`. A
  local check that passes when run again is reported as flaky instead, and
  when the rounds run out another agent gets one look before the ticket
  stops.
- **At most two tickets in progress.** A ticket waiting for review frees its
  slot. An issue that depends on another one (`Depends on #12` in its body)
  starts once #12 has a pull request, on a branch stacked on it.
- **Restartable.** Tickets live in SQLite. After a restart or a crash every
  unfinished ticket continues from its last state.

## Ways to claim work

| Mode | Command | What is claimed |
| --- | --- | --- |
| Autonomous | `amaru serve` | Issues with one of the project's `intake.labels` and/or assigned to `intake.assignee` |
| Milestone | `amaru drain owner/name --milestone "v1.2"` | Every open issue of the milestone, then the command exits |
| Manual | `amaru claim owner/name#42 [--now] [--analyze] [--agent <name>]`, or `amaru claim CAMEL-12345` for a [Jira project](docs/jira.md) | One issue you pick |

Issues with a skip label (`amaru:hold`, `needs-human` by default) are left
alone. Priority labels, then the milestone due date, then age decide the
order.

While the daemon works on an issue it adds the `amaru:working` label. When it
needs you, it comments on the issue with the reason and adds `amaru:blocked`.
Remove the label, or run `amaru unblock <ticket>`, to let it continue where it
stopped. On GitHub you can also just answer on the issue: a comment from one
of the logins in `review.reviewers`, made after the ticket stopped, resumes it
with the comment as directions for the agent. Comments from anyone else are
ignored. Closing the issue cancels the ticket, and closing the pull request
without merging it ends the ticket too.

Labelling needs write access to the repository. A bot that contributes
through a fork often has none: then the daemon works without the labels,
logs that it skipped them, and its comment on a blocked issue says to run
`amaru unblock <ticket>` instead.

When the agent is stuck, or going the wrong way, tell it what to do:
`amaru guide <ticket> "the pr-build failure is a flaky test; mark it and move on"`,
or the **Guide the agent** box on the ticket's web page. The directions go
into the agent's own session, so it keeps everything it knew. A blocked
ticket continues with them; a running agent is stopped and resumed with
them; a ticket waiting for review runs a turn for them, the checks, and
pushes again. The daemon acts on them at its next poll.

The agent cannot skip the project checks: the daemon runs them after every
turn. To skip them, as for a flaky or slow check you already trust, use
`amaru skip-checks <ticket>` or **Skip checks** on the ticket's web page.
The next time the checks would run the ticket goes on as if they passed;
checks that are running stop, a ticket blocked on failing checks continues,
and the pull request (or the daemon's comment after a review round) says
the checks were skipped. It applies once: later changes are checked again.

When a ticket stops as blocked with its work committed, `amaru publish
<ticket>` or **Publish** on the ticket's web page runs the checks, then
pushes the branch and opens or updates the pull request, without another
agent turn.

## When it stops for you

A ticket stops for a person only when it needs a decision, an access or a
fact that only a person has. Everything else is handled by the agent or the
daemon, and every recovery shows in the ticket's timeline.

| Situation | What happens |
| --- | --- |
| The agent reports `blocked` | It must give a `blocker`: `decision`, `access`, `external` or `unsafe`, with what a person must do and what it tried. A report without one, or about pushing, pull requests, rebases, conflicts or checks that run after the push, is sent back to the agent, twice at most, before the ticket blocks. |
| The issue leaves something open | The agent picks the reasonable choice and lists it under "Decisions to review" in the pull request; it asks a question only when no default fits. |
| The base branch moved | Rebased before the push; conflicts go to the agent. |
| Half-done rebase or merge, merge commits | The agent finishes it, or the daemon aborts it; merge commits are rebased away. |
| A check fails | Local checks run once more first (flaky ones are named in the pull request), then fix rounds, then one turn of another agent. |
| A turn runs past `step_timeout` | The session is resumed twice, asked to commit what is ready and go on. |
| The agent CLI fails, GitHub errors, network trouble | The ticket rests 1, 5, 15 and 60 minutes, and blocks on the fifth error in a row. |
| The issue depends on one without a pull request | `WAITING`, not blocked; it starts by itself once the pull request exists. |

## Switching agents

The daemon file can define several agents, for example Codex, Claude Code
and IBM Bob, and a project file names the one its tickets use. Some work
suits another one better, so the agent can change without a restart:

- For one issue: pick the agent when you claim it, on the web page or with
  `amaru claim owner/name#42 --agent claude`.
- For a ticket under way: the **Agent** list on its web page, or
  `amaru agent <ticket> claude`. The new agent takes over at the next agent
  turn. It cannot resume the other agent's session, so it starts a new one
  with the issue and the commits on the branch so far, as when a session is
  lost. A turn that is running finishes first; a blocked ticket still waits
  for **Unblock** or guidance.
- For a project: the **Agent** list on the Projects page, or
  `amaru default-agent owner/name claude` (without an agent, back to the
  project file's). New tickets get it, and so do queued tickets that have
  not started; tickets that started keep their agent.

The choices live in the daemon's database, so they survive a restart. An
agent that is not signed in holds back only the tickets and projects that
use it.

## Reviews

After the pull request is open, the daemon polls it. Review comments,
reviews that request changes and failing CI start a new round in the same
session, up to `review.max_rounds`. Only feedback from the logins in
`review.reviewers` reaches the agent, and the bot's own comments are ignored.
The bot puts a 👍 on each review and comment it picks up (`review.reaction`),
so the reviewer can see it is being addressed.

A pull request that conflicts with its base branch starts a round too, as
does a review that asks for a rebase. The agent rebases the branch onto the
freshly fetched base and solves the conflicts; it never merges the base into
the branch. The daemon then pushes the rewritten branch with
`--force-with-lease`, so it only replaces what it pushed itself.
The round goes through the checks and is pushed and answered like any other
change, and it is kept on the ticket until then: guidance, skipped checks or
a restart on the way do not lose the rebase or the feedback it answers.
Before every push, the first one too, the daemon also rebases the branch onto
its base when the base moved: by itself when that applies cleanly, through a
rebase turn of the agent when it conflicts. A rebase or merge the agent left
unfinished goes back to the agent and is aborted if it stays unfinished;
merge commits are rebased away.

Self-review is optional per project: `off` (only act on reviews received),
`same_agent` (the working session reviews its own diff) or `other_agent` (a
fresh session of `review.reviewer_agent` reviews it).

## Disk space

Each ticket gets its own worktree, and builds in it (`target/`,
`node_modules/`) can take gigabytes. The daemon deletes a worktree, with
its build output, as soon as nothing will run in it again: on every poll it
removes the worktrees of tickets that are done or cancelled, and any
worktree no unfinished ticket uses, including those left by older versions.
A blocked ticket keeps its worktree for `workspace.keep_blocked` (7 days by
default). Branches always stay, so unblocking recreates the worktree.

`amaru clean` does the same at once, also while the daemon runs;
`--blocked` also deletes the worktrees of blocked tickets, and `--dry-run`
lists what would go and how much space it takes. The **Disk** page of the
[web interface](docs/web-ui.md) shows every worktree with its size and
ticket, and the free space, and deletes them with a button.

## Direct pushes or a fork

Without `fork`, branches are pushed to the repository itself. With
`fork: my-bot/my-project`, they are pushed to the bot's fork and pull
requests are opened upstream from `my-bot:branch`. A stacked pull request
from a fork targets the base branch, because GitHub cannot open a pull
request against a branch of the fork; its body names the pull request it
builds on.

The daemon, not the agent, sets this up before every agent turn and push:
it creates the fork when it is missing, and keeps `origin` = the fork and
`upstream` = the repository in the clone and every worktree. A fork it
cannot use stops the ticket before the agent runs. See
[GitHub access](docs/github-access.md).

A bot that pushes to a fork usually cannot label the upstream issues. The
daemon then works without the labels, and you unblock a ticket with
`amaru unblock <ticket>`. See [GitHub access](docs/github-access.md).

## Requirements

- Git and the GitHub CLI (`gh`).
- A GitHub token for the bot account in `GH_TOKEN`. A separate bot account
  keeps its comments and pull requests apart from yours. Run
  `gh auth setup-git` once so Git pushes with that token. Which token to
  create depends on direct or fork pushes; see
  [GitHub access](docs/github-access.md#the-token).
- At least one agent CLI, signed in: `claude`, `codex` or `bob` (IBM Bob, with
  `BOB_API_KEY`). The agent runs
  unattended in its worktree, so it must be allowed to run the project's
  build and tests without asking.
- `amaru-guard`, the [prompt guard](docs/prompt-guard.md), on `PATH`; the
  container image and the packages include it. Its first start downloads a
  model of about 300 MB from Hugging Face.
- Rust (see `rust-toolchain.toml`) and Node.js 22 or later (for the web
  page, see [Building the page](docs/web-ui.md#building-the-page)) to build
  from source.

## Quick start

```sh
make install                     # web/dist, then target/release/amaru
mkdir -p ~/amaru && cp examples/*.yaml ~/amaru/
mv ~/amaru/daemon.yaml ~/amaru/amaru.yaml
# Edit ~/amaru/amaru.yaml: the agent (Claude Code, Codex or IBM Bob).
# Edit ~/amaru/project.yaml: repo, fork, intake, agent, checks, review.
export GH_TOKEN=...              # the bot account's token
target/release/amaru -c ~/amaru/amaru.yaml doctor
target/release/amaru -c ~/amaru/amaru.yaml serve
```

Other commands:

```sh
amaru -c amaru.yaml claim 'owner/name#42'          # queue one issue
amaru -c amaru.yaml drain owner/name --milestone "v1.2"
amaru -c amaru.yaml status              # recent tickets
amaru -c amaru.yaml status --ticket 7   # one ticket's events
amaru -c amaru.yaml unblock 7
amaru -c amaru.yaml guide 7 "skip the docs build; it needs network"
amaru -c amaru.yaml guide 7 --file directions.md
amaru -c amaru.yaml cancel 7
```

Ticket IDs (`7` above) are the daemon's own numbers from `amaru status`, not
issue numbers. Quote issue references in zsh, where `#` can be a glob
character. Run one daemon per state directory: stop `serve` before a
`drain`.

## Configuration

Two kinds of YAML files, both checked strictly (an unknown key is an error,
so a v1 configuration does not load; see
[Migrating from v1](docs/migrating-from-v1.md)):

- [`examples/daemon.yaml`](examples/daemon.yaml): machine-wide settings. The
  state directory, poll interval, parallel tickets (1 or 2), the agent CLIs
  and the list of project files.
- [`examples/project.yaml`](examples/project.yaml): one repository. Base
  branch, optional fork, intake selectors, the agent to use, step timeout,
  checks, fix rounds, review and self-review, and how long the worktree of a
  blocked ticket is kept (`workspace.keep_blocked`: `0`, `7d`, `forever`).

The state directory holds `amaru.db` (tickets and their event log) and
`repos/<owner>/<name>/`, a mirror clone with one worktree per ticket.

Every key is described in the [configuration reference](docs/configuration.md).

The prompts are in [`prompts/`](prompts) and compiled into the binary. To
change one, put a file with the same name in a `prompts/` directory next to
the daemon settings file.

## Package for another machine

```sh
make package
# Optional: another target, with the toolchain and linker installed:
make package TARGET=x86_64-unknown-linux-musl
scripts/test-package.sh dist/amaru-<version>-<target>.tar.gz
```

The archive holds the binary, the example settings, an installer and
[INSTALL.md](packaging/INSTALL.md). It has no database, credentials or
checkouts.

## Container image

```sh
make image          # localhost/amaru-light:latest
make image-check    # build it and run scripts/test-image.sh
```

The base image (Fedora Minimal) contains `amaru`, Git, the GitHub CLI,
common shell tools for the agents (`patch`, `rg`, `find`, `jq`, `which`, `ps`,
`less`, `tar`, `gzip`, `unzip`) and
[ripwire](https://github.com/redhat-et/ripwire), a code map tool that helps
agents find the code for a task in few tokens. The entrypoint activates the
ripwire skills for Claude Code and Codex at each start
(`AMARU_RIPWIRE_SKILLS=0` skips it). By default the image runs
`amaru --config /config/amaru.yaml serve`; mount your settings at `/config`
and a volume at `/data`, with `state_dir: /data`.

Derive one image per project with its agent CLI and build tools:
[docs/building-project-containers.md](docs/building-project-containers.md).

CI publishes the image to `ghcr.io/amaru-oss/amaru-light` for `amd64` and
`arm64`: `latest` and the commit SHA after a push to `main`, `X.Y.Z` for a
release, and `early-access` for the rolling early-access build
([docs/releasing.md](docs/releasing.md)).

## Safety

Worktrees separate changes, but they are not a sandbox. The agent and the
checks run with the daemon user's permissions and environment. Run the daemon
in a container or a VM, with a bot token that can only reach the repositories
it works on. The daemon pushes only to the branches it created and never
merges.

The [prompt guard](docs/prompt-guard.md), on by default, checks issue text
and review feedback with a local prompt injection classifier before the
agent reads them; a flagged issue stops its ticket until a human looks at
it.

## Development

```sh
make check          # cargo fmt --check, clippy -D warnings, cargo test
make image-check    # build the base image and smoke-test it (podman or docker)
```

The crate follows the lint configuration of
[Wanaku](https://github.com/wanaku-ai/wanaku) (`clippy.toml` and `[lints]` in
`Cargo.toml`): no `unwrap`, `expect`, `panic` or `unsafe` outside tests, and
short functions. The tests use fake agent and `gh` scripts and temporary Git
repositories; they need no credentials.

`rust-toolchain.toml` pins the Rust release. Keep it on the same release as
the Rust stage of the `Containerfile`.

The web page is a separate project in `web/`; `make web-check` runs its
quality gates, as CI does.

| Module | Role |
| --- | --- |
| `bin/amaru.rs`, `app.rs` | Command line and wiring |
| `scheduler` | Intake, slots, polling pull requests, retention |
| `lifecycle` | One ticket's steps, sessions and review rounds |
| `agent` | Claude Code, Codex and IBM Bob drivers |
| `contract.rs`, `prompts.rs` | The result file and the prompts |
| `forge` | GitHub issues and pull requests through `gh`, Jira issues through `curl` |
| `worktree.rs`, `checks.rs`, `process.rs` | Git, checks and child processes |
| `db.rs`, `ticket.rs`, `settings.rs` | State and configuration |
| `guard.rs`, `lifecycle/screen.rs` | Running the prompt guard on untrusted text |
| `guard/` (crate `amaru-guard`) | The prompt guard: model download and ONNX inference |

### Continuous integration

`.github/workflows/ci.yml` runs on each pull request and each push to `main`
or to a release branch (`X.Y.x`): `make fmt-check`, `make clippy`, `make test`, and an
image build with `scripts/test-image.sh` on `amd64` and `arm64`. After all
checks pass, pushes to `main` publish the image. The
optional repository variables `CONTAINER_REGISTRY` (default `ghcr.io`) and
`CONTAINER_GROUP` (default the repository owner) change its location.

### Releases

`main` carries the next version with a `-dev` suffix. The `early-access`
workflow, run by hand, publishes the rolling `early-access` prerelease and
image; pushing a bare `X.Y.Z` tag runs the `release` workflow, which
publishes the image and the GitHub release with packages for Linux and
macOS. See [docs/releasing.md](docs/releasing.md) for the procedure.

## License

Amaru Light is licensed under the [Apache License, Version 2.0](LICENSE).
