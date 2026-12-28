# Slack message

An example of an Amaru plugin: a step of a workflow that posts a message to a
Slack channel. Copy this folder to start your own.

## What is in it

| File          | What it is                                                                             |
| ------------- | -------------------------------------------------------------------------------------- |
| `index.ts`    | The step. Amaru calls `run` with the ticket and the step's settings                    |
| `plugin.json` | The manifest: the settings, the outputs, the servers it calls and the secrets it needs |
| `amaru.d.ts`  | The types of what Amaru gives a plugin                                                 |
| `build.mjs`   | Makes one `.wasm` file of them                                                         |

Outside of this repository, also copy `plugin/wit` to a folder `wit` next to
`plugin.json`.

## Build it

It needs Node.js 22 or later.

```sh
npm ci
npm run build    # dist/slack-message-1.0.0.wasm
```

## Install it

```sh
curl -H 'x-amaru-action: install' --data-binary @dist/slack-message-1.0.0.wasm \
  http://127.0.0.1:8765/api/plugins
```

The answer has the version with its `digest`. Then approve the address it may
call, and say which of Amaru's secrets its `SLACK_TOKEN` is:

```sh
curl -X PUT -H 'x-amaru-action: approve' -H 'content-type: application/json' \
  -d '{"hosts": {"slack": "https://slack.com"}, "secrets": {"SLACK_TOKEN": "SLACK_TOKEN"}}' \
  http://127.0.0.1:8765/api/plugins/slack-message/versions/1.0.0/approval
```

Add `-H "Authorization: Bearer $AMARU_WEB_TOKEN"` when the web page asks for a
token.

## Use it in a workflow

The step in the workflow's graph names the version and the digest. A setting
may read the ticket (`{{ticket.title}}`) and the outputs of earlier steps
(`{{plan.plan}}`), and later steps may read `{{tell.message}}`:

```json
{
  "id": "tell",
  "name": "Tell the team",
  "kind": "plugin",
  "plugin": "slack-message",
  "version": "1.0.0",
  "digest": "sha256:...",
  "config": { "channel": "#dev", "text": "Working on {{ticket.title}}" },
  "outputs": [
    {
      "name": "message",
      "type": "text",
      "description": "The id of the message",
      "required": true
    }
  ],
  "timeout_seconds": 60
}
```

`outputs` are the ones of the manifest.

## What a plugin can do

- It can call the servers in `plugin.json`, at the addresses a person
  approved. Redirects are not followed.
- It never sees a secret. It writes `${SLACK_TOKEN}` in a header, and Amaru puts
  the value in, only for the host the manifest names.
- It has no files, environment, sockets or timers. `amaru.now()` is its clock;
  `new Date()` without a time stops it, and `Math.random()` gives the same
  numbers in every run.
- It gets 128 MB of memory and the seconds its step allows.
- It ends as `completed` with the outputs the manifest declares, as `failed`,
  or as `blocked` when a person has to do something. The workflow decides what
  comes next.
- When it is interrupted after it sent anything but a `GET`, the step
  asks a person before it runs again.
- What it says when it fails or is blocked is on the ticket's page only. The
  comment on the issue names the plugin and the step.
