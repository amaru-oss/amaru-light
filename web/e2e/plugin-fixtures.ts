// Made-up plugins, marketplaces, and a workflow that runs plugins.

import type { Manifest, Marketplace, Offer, Plugin, PluginVersion } from '@/lib/api/plugin-types'
import type {
  Field,
  PluginNode,
  Run,
  RunDetail,
  StepRun,
  WorkflowDetail,
} from '@/lib/api/workflow-types'

const OFFICIAL = 'amaru-oss/amaru-plugins'
const ACME = 'acme/amaru-plugins'

const field = (name: string, description: string, more: Partial<Field> = {}): Field => ({
  name,
  type: 'text',
  description,
  required: true,
  options: [],
  ...more,
})

const manifest = (
  id: string,
  name: string,
  version: string,
  more: Partial<Manifest>,
): Manifest => ({
  api: 1,
  id,
  name,
  version,
  description: '',
  author: '',
  config: [],
  outputs: [],
  hosts: [],
  secrets: [],
  ...more,
})

const offer = (m: Manifest): Offer => ({
  file: `${m.id}/${m.id}-${m.version}.wasm`,
  digest: `sha256:${`${m.id}${m.version}`.replace(/[^0-9a-f]/g, '').padEnd(64, '9f2c71ab')}`,
  manifest: m,
})

const chat = manifest('chat-message', 'Post to chat', '1.2.0', {
  description: 'Sends a message to a chat channel, with the ticket and the pull request linked.',
  config: [
    field('channel', 'The channel, without #'),
    field('message', 'What it says; the link of the ticket when left empty', { required: false }),
    field('style', 'How it looks', {
      type: 'choice',
      options: ['plain', 'card'],
      required: false,
    }),
  ],
  outputs: [field('message_url', 'The address of the message')],
  hosts: [{ name: 'chat', description: 'Your chat server', address: 'https://chat.example.com' }],
  secrets: [{ name: 'CHAT_TOKEN', description: 'a bot token', host: 'chat', required: true }],
})
const titles = manifest('commit-titles', 'Commit title check', '1.0.3', {
  description: 'Fails when a commit title does not follow Conventional Commits.',
})
const changelog = manifest('changelog', 'Changelog entry', '0.4.1', {
  description: 'Writes the changelog line of a change from its issue and commits.',
})
const deploy = manifest('deploy-preview', 'Deploy preview', '2.1.0', {
  description: 'Starts a preview of the branch, waits until it is up and returns its address.',
  config: [
    field('environment', 'Where it runs', { type: 'choice', options: ['staging', 'preview'] }),
    field('note', 'Shown on the page of the preview', { required: false }),
  ],
  outputs: [field('url', 'Where the preview is'), field('status', 'What the server says')],
  hosts: [
    { name: 'deploy', description: 'The deploy server', address: 'https://deploy.acme.example' },
  ],
  secrets: [
    { name: 'DEPLOY_KEY', description: 'a key of the project', host: 'deploy', required: true },
  ],
})
const licenses = manifest('license-check', 'License check', '1.1.0', {
  description: 'Compares new dependencies with the licenses you allow.',
  hosts: [{ name: 'licenses', description: '', address: 'https://licenses.acme.example' }],
})

const version = (
  m: Manifest,
  source: string,
  more: Partial<PluginVersion> = {},
): PluginVersion => ({
  version: m.version,
  digest: offer(m).digest,
  source,
  size: 1_900_000,
  manifest: m,
  approval: {
    hosts: Object.fromEntries(m.hosts.map((h) => [h.name, h.address])),
    secrets: Object.fromEntries(m.secrets.map((s) => [s.name, s.name])),
  },
  created_at: '2026-11-24T09:00:00Z',
  used_by: [],
  missing_secrets: [],
  ...more,
})

const plugin = (newest: PluginVersion, more: Partial<Plugin> = {}): Plugin => ({
  id: newest.manifest.id,
  enabled: true,
  versions: [newest],
  created_at: '2026-11-24T09:00:00Z',
  updated_at: '2026-11-24T09:00:00Z',
  ...more,
})

const plugins: Plugin[] = [
  plugin(version({ ...changelog, version: '0.4.0' }, OFFICIAL, { used_by: ['Ship and tell'] })),
  plugin(version(titles, OFFICIAL, { used_by: ['Ship and tell', 'Quick fix'] })),
  plugin(version(deploy, ACME, { used_by: ['Ship and tell'], missing_secrets: ['DEPLOY_KEY'] })),
  plugin(version(manifest('release-notes', 'Release notes', '0.1.0', {}), ''), { enabled: false }),
]

const market = (
  repo: string,
  offers: Manifest[],
  more: Partial<Marketplace> = {},
): Marketplace => ({
  repo,
  default: repo === OFFICIAL,
  plugins: offers.map(offer),
  problems: [],
  read_at: '2026-12-01T11:48:00Z',
  error: null,
  ...more,
})

const marketplaces: Marketplace[] = [
  market(OFFICIAL, [chat, titles, changelog]),
  market(ACME, [deploy, licenses], {
    problems: ['old-one: It is for plugin interface 0, and this Amaru has 1.'],
  }),
]

const step = (m: Manifest, id: string, name: string, x: number, config = {}): PluginNode => ({
  id,
  name,
  kind: 'plugin',
  plugin: m.id,
  version: m.version,
  digest: offer(m).digest,
  config,
  outputs: m.outputs,
  timeout_seconds: 30,
  position: { x, y: 0 },
})

const graph: RunDetail['graph'] = {
  start: 'implement',
  nodes: [
    {
      id: 'implement',
      name: 'Implement issue',
      kind: 'system',
      action: 'implement',
      position: { x: 0, y: 0 },
    },
    step(deploy, 'preview', 'Deploy preview', 300, {
      environment: 'preview',
      note: '{{ticket.title}}',
    }),
    step({ ...changelog, version: '0.3.0' }, 'log', 'Changelog entry', 600),
    { id: 'done', name: 'Done', kind: 'terminal', result: 'success', position: { x: 900, y: 0 } },
  ],
  edges: [
    { id: 'e1', from: 'implement', to: 'preview' },
    { id: 'e2', from: 'preview', to: 'log' },
    { id: 'e3', from: 'log', to: 'done' },
  ],
}

const workflow: WorkflowDetail = {
  workflow: {
    id: 'ship-and-tell',
    repo: 'acme/widgets',
    name: 'Ship and tell',
    description: 'Shows a preview of each change.',
    builtin: false,
    archived: false,
    published: null,
    item: 'issue',
    draft: 1,
    created_at: '2026-11-24T09:00:00Z',
    updated_at: '2026-11-24T09:00:00Z',
  },
  versions: [
    {
      workflow_id: 'ship-and-tell',
      version: 1,
      graph,
      issues: [],
      note: '',
      created_at: '2026-11-24T09:00:00Z',
      updated_at: '2026-11-24T09:00:00Z',
      published_at: null,
    },
  ],
  mappings: [],
}

const run: Run = {
  id: 8,
  ticket_id: 1,
  repo: 'acme/widgets',
  number: 101,
  reference: 'acme/widgets#101',
  title: 'Add a dark mode toggle to the settings page',
  workflow_id: 'ship-and-tell',
  workflow_name: 'Ship and tell',
  version: 1,
  status: 'running',
  error: null,
  started_at: '2026-12-01T11:20:00Z',
  updated_at: '2026-12-01T11:58:00Z',
  finished_at: null,
  current: 'log',
  waiting: false,
  waits_for_slot: null,
}

const ran = (id: number, node: string, more: Partial<StepRun>): StepRun => ({
  id,
  run_id: run.id,
  node,
  visit: 1,
  attempt: 1,
  status: 'done',
  outcome: null,
  from_step: null,
  agent: null,
  created_at: '2026-12-01T11:33:00Z',
  started_at: '2026-12-01T11:33:00Z',
  finished_at: '2026-12-01T11:34:00Z',
  ...more,
})

const preview = ran(2, 'preview', {
  outcome: {
    kind: 'completed',
    summary: 'The preview is up. It answered after 48 seconds.',
    outputs: { url: 'https://pr-114.preview.acme.example', status: 'ready' },
    artifacts: [],
    assumptions: [],
    files: [],
    questions: [],
    handover: null,
    error: null,
  },
})

const detail: RunDetail = {
  run,
  graph,
  steps: [
    ran(1, 'implement', {}),
    preview,
    ran(3, 'log', { status: 'running', finished_at: null }),
  ],
  interventions: [],
}

/** What reading an index before adding its repository answers. */
export const PREVIEW = { repo: ACME, plugins: [deploy, licenses].map(offer), problems: [] }

/** What to answer about them, by path. */
export const PLUGIN_ANSWERS = {
  '/api/plugins': plugins,
  '/api/marketplaces': marketplaces,
  '/api/workflows/ship-and-tell': workflow,
  '/api/runs/8': detail,
  '/api/runs/8/steps/2': { step: preview, attempts: [preview], events: [], interventions: [] },
}
