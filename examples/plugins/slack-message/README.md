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

On Amaru's web page, open **Plugins** and choose **Install from file**. Amaru
shows what the plugin asks for. Approve the address it may call, and say which
of Amaru's secrets its `SLACK_TOKEN` is, or type a new one.

A script can do the same with `POST /api/plugins` and
`PUT /api/plugins/slack-message/versions/1.0.0/approval`.

## Use it in a workflow

In the workflow designer, choose **Slack message** in the list of steps. A setting may
read the ticket (`{{ticket.title}}`) and the outputs of earlier steps
(`{{plan.plan}}`), and later steps may read this step's output, such as
`{{tell.message}}` for a step with the id `tell`.

A published workflow keeps the version of the plugin it was made with.

## Share it in a marketplace

A marketplace is a GitHub repository with a file `index.json` in its root, on
the default branch. The index lists the plugins of the repository: where each
file is, its digest and its manifest. Amaru reads it as data and never runs
anything from it.

1. Copy `dist/slack-message-1.0.0.wasm` to the repository, for example to
   `slack-message/slack-message-1.0.0.wasm`. Keep one version of each plugin.
2. Copy [`marketplace.mjs`](../marketplace.mjs) to its root and run
   `node marketplace.mjs` there. It writes `index.json` from the plugin files.
3. Commit the plugin and the index together, and push them.

Then add the repository under **Plugins**, **Marketplaces**. Amaru reads it with
its own GitHub account, so a private repository works when that account can see
it.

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
