# {{name}} coding bot

An [Amaru Light](https://github.com/amaru-oss/amaru-light) daemon that works
on the issues of [{{repo}}](https://github.com/{{repo}}): it picks open
issues labelled `needs-implementation`, has an agent CLI change the code and
run the checks, pushes to the bot account's fork `{{fork}}` and opens a pull
request. It never merges.

Made with `amaru-bot new {{name}} --type={{kind}}`. {{toolchain}}

- `Containerfile`: the image, built on the Amaru Light base image
  `{{base_image}}`.
- `amaru.yaml`: how the daemon starts: the state directory and the web port.
- `amaru-config.yaml`: the bot account, how many tickets at once, and the
  agent CLIs (Codex, Claude Code, IBM Bob).
- `project.yaml`: the repository, the intake label, the agent, the checks
  and who may review.
- `agent-instructions.md`: standing instructions every agent reads.

## Before the first start

1. Use your own bot account: a separate GitHub user that the bot acts as,
   with a token in `amaru-bot`'s config file (`gh_token`). Set its login as
   `bot_login` in `amaru-config.yaml` and as the owner of `fork` in `project.yaml`.
2. Check `repo`, `base_branch` and `review.reviewers` (your own login) in
   `project.yaml`, and make its `checks` run what the project's CI runs.
3. Create the label `needs-implementation` on {{repo}}.

## Build and run

```sh
podman build -t localhost/amaru-light-{{name}}:dev .     # or docker build
amaru-bot run {{name}} --image localhost/amaru-light-{{name}}:dev
```

`amaru-bot run` prints the address of the web interface and its token. On
its Agents > Runtimes page, install the agent CLI and sign it in. The
container keeps its state, the CLIs and their logins on the volume
`amaru-light-{{name}}`.

The image applies what changed in `amaru-config.yaml` and `project.yaml`
each time the container starts. A setting changed on the web page stays until
a new image has another value for it. Rebuild the image after you change them.

## Checks

{{checks}}
