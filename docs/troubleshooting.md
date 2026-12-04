# Troubleshooting

In the commands below, `amaru` stands for the binary with your daemon file,
for example `amaru -c amaru.yaml`, or in a container
`podman exec <container> /app/bin/amaru -c /config/amaru.yaml`.

## Seeing what the daemon does

- **The log.** The daemon writes one line per state change, repository
  sync, agent turn, agent command and check result to stderr
  (`podman logs -f <container>` in a container):

  ```
  owner/app#42: QUEUED -> PREPARING
  owner/app#42: syncing owner/app
  owner/app#42: PREPARING -> IMPLEMENTING
  owner/app#42: codex turn started (new session)
  owner/app#42: codex runs /bin/bash -lc 'cargo test'
  owner/app#42: codex turn ended (Code(0))
  owner/app#42: running the checks
  ```

  An agent turn can take many minutes. Each command the agent runs appears
  as a line, cut to its first line.

- **The tickets.** `amaru status` lists recent tickets with their ID, state,
  issue, pull request and the reason a ticket is blocked.
  `amaru status --ticket <id>` shows every event of one ticket, including
  the agent's messages and its full commands.

- **The issue.** The bot comments when it starts an issue, with the branch
  name, and when it needs you, with the reason.

Ticket IDs are the daemon's own numbers, not issue numbers. Claiming the
same issue again after a cancel makes a new ticket with a new ID.

## Startup and settings

**`unknown field ...` when the daemon starts.** The settings are checked
strictly. The message names the key and the file. A v1 configuration
always fails this way; see [Migrating from v1](migrating-from-v1.md).

**`intake needs labels, an assignee, or both`.** Every project needs at
least one of `intake.labels` and `intake.assignee`, even if you only use
`claim` and `drain`.

**`repo 'owner/name/' must be owner/name`.** Drop the trailing slash.

**The project uses an agent that is not defined.** `agent:` in the project
file must be a name under `agents:` in the daemon file.

**Relative paths point to the wrong place.** `state_dir` and `projects` are
relative to the daemon file, not to the current directory.

## Claiming work

**`owner/name#42 already has an unfinished ticket`.** The issue already has
a ticket. Look it up with `amaru status`:

- `BLOCKED`: run `amaru unblock <id>`. It continues from the step where it
  stopped.
- `QUEUED` or another active state: nothing to do. The running daemon picks
  it up within one poll interval.
- To start over: `amaru cancel <id>`, then claim again. The new ticket
  reuses the branch if it exists.

**`zsh: no matches found: owner/name#42`.** Quote the reference:
`amaru claim 'owner/name#42'`.

**`claim` queued the ticket but nothing happens.** `claim` only queues. A
running `amaru serve` starts it on its next poll; without one, use
`amaru claim <issue> --now`, which starts a daemon for manual tickets in
that terminal.

**The daemon ignores an issue.** It skips closed issues, issues with a skip
label, issues already labelled `amaru:working` or `amaru:blocked`, and
issues that depend on an issue without a pull request yet. In autonomous
mode the issue must also match `intake.labels` or `intake.assignee`.

**Two daemons on the same state.** Run one daemon per `state_dir`. To
drain a milestone, stop `serve` first, run `drain`, then start `serve`
again. Both use the same database, so tickets carry over.

## GitHub

**`Must have admin rights to Repository. (HTTP 403)` when adding a label.**
The bot cannot label issues of the upstream repository, which is usual for
a bot that pushes to a fork. The daemon logs it and goes on without
labels. Blocked tickets then resume with `amaru unblock <id>` instead of
by removing the label. See [GitHub access](github-access.md).

**The clone works but the push fails with an authentication error.** Git
does not read `GH_TOKEN` by itself. Run `gh auth setup-git` once, or set
the credential helper in the image; see
[Git credentials](github-access.md#git-credentials).

**The pull request cannot be created.** With a fork, check that `fork`
names a fork the bot owns, and that the token can act on the upstream
repository: a fine-grained token cannot for a repository it was not
granted. Use a classic token with `public_repo`.

**Assigning the bot does nothing.** GitHub only lets you assign people with
access to the repository. Use `intake.labels` for a bot without access.

**Review comments are ignored.** Only feedback from `review.reviewers`
reaches the agent, and none from `bot_login`. Check the spelling of the
logins.

## Agents

**The agent stops to ask for permission, or cannot run the build.** Give
it the arguments for unattended work in `args`:
`[--permission-mode, bypassPermissions]` for Claude Code,
`[--dangerously-bypass-approvals-and-sandbox]` for Codex in a container.
Codex's `--full-auto` keeps its own sandbox, which blocks the network that
most builds need.

**`doctor` fails for an agent.** The `command` must start as the user that
runs the daemon, from that user's `PATH`. Sign in to the CLI as that user:
`claude` then `/login`, or `codex login --device-auth`.

**The log says `agent codex is not signed in, so no work is claimed or
started for it until it is`.** Every poll runs each agent's status command
(`login_status`), and while it fails the daemon claims no issue and starts
no ticket for the projects that use that agent. Tickets already claimed
wait where they are, without counting errors, and a turn that fails because
the agent signed out midway waits the same way. Sign the agent in, from the
web page's Agents tab or a shell; the next poll picks the work up again. The
Tickets page shows a notice while a project waits. An agent with
`login_status: []` is never checked and is always taken to be signed in.

**A ticket blocks with `the agent did not report its result`.** The agent
ended its turn without writing the result file, `.amaru/result.json`, even
after two reminders. Read its last messages with `amaru status --ticket <id>`,
then `amaru unblock <id>`.

**A ticket blocks with `the agent did not finish within 2700s, even after being resumed 2 times`.** The turn hit
`step_timeout` three times in a row. Raise it in the project file for large issues, then
`amaru unblock <id>`: the next turn resumes the same session.

**A ticket blocks with `the agent failed: ...`.** The CLI exited with an
error five times in a row, over about an hour and a half (the daemon pauses
1, 5, 15 and 60 minutes between tries), for example on a usage limit. The
reason holds the end of its output.
An expired login does not block the ticket: the daemon asks the CLI whether
it is still signed in, and when it is not the ticket waits for a sign-in.

**The log says `the agent made no progress for 1800s and was stopped`.** The
agent CLI printed nothing but retry notices for `idle_timeout`, often because
it cannot reach the model, for example after the machine changed networks.
The reason ends with its last notice, such as Codex's `Reconnecting...
waiting for network`; the log shows each new one as it arrives. Check the
container's network with
`podman exec <container> curl -sS -o /dev/null -w "%{http_code}\n" https://chatgpt.com/backend-api/codex`
(`https://api.openai.com/v1` with an API key; any HTTP code, even 401 or
404, means the network works) and the login with
`podman exec <container> codex login status`. The daemon
resumes the same session after a pause (1, 5, 15, then 60 minutes) and blocks
the ticket on the fifth error in a row. If the agent was only running a long build, raise
`idle_timeout` in the project file.

**The agent is stuck, loops on a failing check, or goes the wrong way.**
Give it directions with `amaru guide <id> "..."` or the ticket's web page.
They reach the agent in its own session at the daemon's next poll: a
running agent is stopped (the timeline shows `interrupted`) and resumed
with them on the poll after, a blocked ticket continues with them and a
fresh fix budget, and a ticket waiting for review runs a turn for them, the
checks, and pushes. Guidance sent before the agent's first turn goes into
that turn's prompt. After the guidance turn the checks always run again.
To get past a check, not the agent, use `amaru skip-checks <id>` or **Skip
checks** on the web page: the agent cannot skip the checks itself.

**The agent committed its work but stopped as blocked, and no pull request
opened.** A blocked report stops the ticket before the checks and the
publish step, so the branch is never pushed. When the work is good, use
`amaru publish <id>` or **Publish** on the web page: the ticket runs the
checks (or skips them, with **Skip checks**), then pushes the branch to the
fork and opens the pull request, with no agent turn. To have the agent
finish the work first, guide it instead.

**An unblocked ticket shows as in progress but no agent runs.** Look for
`waiting for a worker slot` in the log or on the ticket page, which names the
tickets that hold the slots: every slot of `max_parallel` is taken by another
ticket, and this one starts when a slot frees. A ticket running its checks holds
no slot; one whose check failed holds one while its agent fixes it. When the ticket
that holds the slot seems stuck, `amaru cancel <id>` stops it on the next poll.

## Containers

**`ps` shows zombie `gh` or `git` processes.** Processes an agent started and
left behind are handed to process 1 when their parent exits, and process 1
has to reap them. When the daemon is process 1 (a container started without
`--init`), it starts itself again as a child and stays behind as a small
init that reaps them and passes `SIGTERM` and the other stop signals on, so
`ps` shows two `amaru` processes. Versions before this one did not, and
zombies piled up under it: start such a container with `--init` (Podman and
Docker both have it), or update the image.

**`/home/mini-amaru/...` is empty: where is the code?** Under `state_dir`:
`<state_dir>/repos/<owner>/<name>/mirror` is the clone and
`<state_dir>/repos/<owner>/<name>/worktrees/<branch>` holds one worktree
per ticket, with `/` in the branch name replaced by `-`. The clone is made
when the first ticket starts preparing.

**An unused anonymous volume appears for `/data`.** The base image declares
`/data` as a volume for `state_dir`. If you keep the state in the home
volume instead, Podman still creates an empty volume for `/data`;
`podman rm -v` removes it with the container.

**The settings in the image are out of date.** If the image copies
`amaru.yaml` and the project file at build time, rebuild it after each
change, or mount the directory at `/config` instead.

**The disk fills up.** Worktrees and their build output are the usual
cause. The daemon deletes the worktree of a ticket that is done or
cancelled on its next poll, and any worktree no unfinished ticket uses on
every poll, so a restart on a new version also removes what older versions
left. Blocked tickets keep theirs for `workspace.keep_blocked` (7 days by
default; lower it, or set `0`). To free space at once, in the container:
`/app/bin/amaru --config /config/amaru.yaml clean --dry-run`, then without
`--dry-run`; add `--blocked` to also delete the worktrees of blocked
tickets. Their branches stay, and unblocking recreates the worktree. The
**Disk** page of the web interface does the same with a button.

**A ticket blocks with "Amaru sent this back to the agent 2 time(s)".** The
agent reported `blocked` for a reason the daemon did not accept (no blocker,
or one about pushing, pull requests, rebases, conflicts or checks), and
insisted twice. Read its reason and what it tried; if it is right, act on it
and unblock, otherwise guide it with what to do.

**A ticket is `WAITING`.** Its issue depends on another one that has no pull
request yet. It starts by itself, stacked on that pull request, once there is
one; nothing is posted on the issue meanwhile.
