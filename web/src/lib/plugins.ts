// What the Plugins page and the workflow designer work out about plugins.

import type {
  Approval,
  Manifest,
  Marketplace,
  Offer,
  Plugin,
  PluginSecret,
  PluginVersion,
} from './api/plugin-types'
import type { PluginNode } from './api/workflow-types'

/** The numbers of a version, and what follows them after a `-`. */
function parts(version: string): { numbers: number[]; pre: string } {
  const [core = '', ...pre] = (version.split('+')[0] ?? '').split('-')
  return { numbers: core.split('.').map(Number), pre: pre.join('-') }
}

/** Whether version `a` comes after `b`; `1.0.0-beta` comes before `1.0.0`. */
export function isNewer(a: string, b: string): boolean {
  const [x, y] = [parts(a), parts(b)]
  for (let i = 0; i < 3; i++) {
    const by = (x.numbers[i] ?? 0) - (y.numbers[i] ?? 0)
    if (by) return by > 0
  }
  if (!x.pre || !y.pre) return !x.pre && Boolean(y.pre)
  return x.pre.localeCompare(y.pre, 'en', { numeric: true }) > 0
}

export const sameRepo = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

export const sourceText = (source: string) => source || 'From a file'

/** What a person can do with an offer. `other` is a plugin installed from elsewhere;
 *  `older` is behind what is installed, and `clash` another file with a version that is. */
export type OfferState = 'new' | 'installed' | 'update' | 'other' | 'older' | 'clash'

export function offerState(offer: Offer, repo: string, plugin: Plugin | undefined): OfferState {
  if (!plugin) return 'new'
  if (plugin.versions.some((v) => v.digest === offer.digest)) return 'installed'
  const { version } = offer.manifest
  if (plugin.versions.some((v) => v.version === version)) return 'clash'
  if (!plugin.versions.some((v) => sameRepo(v.source, repo))) return 'other'
  return plugin.versions.every((v) => isNewer(version, v.version)) ? 'update' : 'older'
}

export interface Listed {
  repo: string
  offer: Offer
  state: OfferState
}

/** Every plugin the marketplaces offer, by name. */
export function listed(markets: Marketplace[], installed: Plugin[]): Listed[] {
  return markets
    .flatMap(({ repo, plugins }) =>
      plugins.map((offer) => {
        const plugin = installed.find((p) => p.id === offer.manifest.id)
        return { repo, offer, state: offerState(offer, repo, plugin) }
      }),
    )
    .toSorted((a, b) => a.offer.manifest.name.localeCompare(b.offer.manifest.name))
}

/** The update a marketplace has for a plugin that came from it. */
export const updateOf = (plugin: Plugin, all: Listed[]) =>
  all.find((l) => l.state === 'update' && l.offer.manifest.id === plugin.id)

export function matches({ repo, offer: { manifest } }: Listed, query: string): boolean {
  const needle = query.trim().toLowerCase()
  const texts = [manifest.name, manifest.id, manifest.description, manifest.author, repo]
  return texts.some((t) => t.toLowerCase().includes(needle))
}

/** `https://chat.example.com` as `chat.example.com`. */
export const hostOf = (address: string) => address.replace(/^https?:\/\//, '')

/** Where a version may send requests and with which secrets, as one line. */
export function reachText({ manifest, approval }: PluginVersion): string {
  if (!manifest.hosts.length) return 'Reaches no network'
  if (!approval) return 'Not approved yet'
  const hosts = Object.values(approval.hosts).map(hostOf).join(', ')
  const secrets = Object.values(approval.secrets).join(', ')
  return `Reaches ${hosts}${secrets ? ` with ${secrets}` : ''}`
}

/** What the approval form holds for each secret: one Amaru has, or a new value. */
export interface SecretChoice {
  /** The name of a secret Amaru has, or empty for a new one. */
  existing: string
  value: string
}

/** The secret to begin with: only what a person approved before, for the same
 *  host. The plugin's author picks the names, so a name alone chooses none. One
 *  that is not `known` may be in the daemon's environment; it was deleted when
 *  the daemon says that it is missing. */
export function firstChoice(
  secret: PluginSecret,
  before: PluginVersion | undefined,
  known: string[],
): SecretChoice {
  const same = before?.manifest.secrets.some(
    (s) => s.name === secret.name && s.host === secret.host,
  )
  const name = same ? before?.approval?.secrets[secret.name] : undefined
  const isSet = name && (known.includes(name) || !before?.missing_secrets.includes(name))
  return { existing: isSet ? name : '', value: '' }
}

/** The name for a new secret of a plugin: never one that Amaru has already. It
 *  starts with the plugin, because a variable the daemon was started with, such
 *  as `GH_TOKEN`, would win over a secret of the same name. */
export function newSecretName(plugin: string, slot: string, known: string[]): string {
  const own = `PLUGIN_${plugin}_${slot}`.toUpperCase().replace(/[^A-Z0-9_]/g, '_')
  for (let i = 1; ; i++) {
    const end = i === 1 ? '' : `_${i}`
    const name = own.slice(0, 64 - end.length) + end
    if (!known.includes(name)) return name
  }
}

/** What the filled in form approves, and the new secrets to save for it. */
export function approvalOf(
  manifest: Manifest,
  hosts: Record<string, string>,
  choices: Record<string, SecretChoice>,
  known: string[],
): { approval: Approval; secrets: { name: string; value: string }[] } {
  const approval: Approval = { hosts: {}, secrets: {} }
  const secrets: { name: string; value: string }[] = []
  for (const h of manifest.hosts) approval.hosts[h.name] = (hosts[h.name] ?? '').trim()
  for (const { name: slot } of manifest.secrets) {
    const { existing = '', value = '' } = choices[slot] ?? {}
    if (existing) approval.secrets[slot] = existing
    else if (value.trim()) {
      const taken = [...known, ...secrets.map((s) => s.name)]
      const name = newSecretName(manifest.id, slot, taken)
      approval.secrets[slot] = name
      secrets.push({ name, value: value.trim() })
    }
  }
  return { approval, secrets }
}

/** What the form still needs before it can be sent, if anything. */
export function missingApproval(manifest: Manifest, approval: Approval): string | null {
  const host = manifest.hosts.find((h) => !approval.hosts[h.name])
  if (host) return `Enter the address for ${host.name}.`
  const secret = manifest.secrets.find((s) => s.required && !approval.secrets[s.name])
  return secret ? `Enter ${secret.name}.` : null
}

/** The version a new step runs: the newest that a person approved. */
export const versionToUse = (plugin: Plugin): PluginVersion | undefined =>
  plugin.versions.find((v) => v.approval) ?? plugin.versions[0]

/** What a step names of the version it runs. */
const pinned = ({ manifest, digest }: PluginVersion) => ({
  plugin: manifest.id,
  version: manifest.version,
  digest,
  outputs: manifest.outputs,
})

/** A new step that runs `version`. */
export function newPluginNode(
  version: PluginVersion,
  id: string,
  position: { x: number; y: number },
): PluginNode {
  const { name } = version.manifest
  const node = { id, name, description: '', position, kind: 'plugin' as const }
  return { ...node, ...pinned(version), config: {}, timeout_seconds: 60 }
}

/** The step with another version of its plugin, and the settings that one has. */
export function withVersion(node: PluginNode, version: PluginVersion): PluginNode {
  const names = version.manifest.config.map((f) => f.name)
  const kept = Object.entries(node.config ?? {}).filter(([name]) => names.includes(name))
  return { ...node, ...pinned(version), config: Object.fromEntries(kept) }
}

/** Where `newer` is from, when that is not where `version` is from. */
export const otherSource = (newer: PluginVersion, version: PluginVersion | undefined) =>
  version && sameRepo(newer.source, version.source) ? undefined : sourceText(newer.source)

/** A newer version that a step could run instead of its own. */
export function newerFor(node: PluginNode, plugin: Plugin | undefined): PluginVersion | undefined {
  const version = plugin && versionToUse(plugin)
  return version && isNewer(version.version, node.version) ? version : undefined
}
