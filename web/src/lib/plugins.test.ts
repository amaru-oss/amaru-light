import { describe, expect, it } from 'vitest'
import type {
  Manifest,
  Marketplace,
  Offer,
  Plugin,
  PluginSecret,
  PluginVersion,
} from './api/plugin-types'
import {
  approvalOf,
  firstChoice,
  isNewer,
  listed,
  matches,
  missingApproval,
  newPluginNode,
  newSecretName,
  newerFor,
  offerState,
  otherSource,
  reachText,
  updateOf,
  versionToUse,
  withVersion,
} from './plugins'

const manifest = (version: string, more: Partial<Manifest> = {}): Manifest => ({
  api: 1,
  id: 'say',
  name: 'Say',
  version,
  description: 'Says it',
  author: '',
  config: [{ name: 'text', type: 'text', description: '', required: true, options: [] }],
  outputs: [],
  hosts: [{ name: 'api', description: '', address: 'https://api.example.com' }],
  secrets: [{ name: 'TOKEN', description: '', host: 'api', required: true }],
  ...more,
})
const offer = (version: string): Offer => ({
  file: 'say.wasm',
  digest: `sha256:${version}`,
  manifest: manifest(version),
})
const installed = (version: string, source = 'acme/plugins', approved = true): PluginVersion => ({
  version,
  digest: `sha256:${version}`,
  source,
  size: 1,
  manifest: manifest(version),
  approval: approved ? { hosts: { api: 'https://chat.test' }, secrets: { TOKEN: 'CHAT' } } : null,
  created_at: '',
  used_by: [],
  missing_secrets: [],
})
const plugin = (...versions: PluginVersion[]): Plugin => ({
  id: 'say',
  enabled: true,
  versions,
  created_at: '',
  updated_at: '',
})

describe('isNewer', () => {
  it.each([
    ['1.10.0', '1.9.9'],
    ['2.0.0', '1.99.0'],
    ['1.0.1', '1.0.0'],
    ['1.0.0', '1.0.0-beta.2'],
    ['1.0.0-beta.10', '1.0.0-beta.9'],
  ])('puts %s after %s', (a, b) => {
    expect(isNewer(a, b)).toBe(true)
    expect(isNewer(b, a)).toBe(false)
  })
  it('does not put a version after itself, whatever its build', () => {
    expect(isNewer('1.0.0', '1.0.0')).toBe(false)
    expect(isNewer('1.0.0+2', '1.0.0+1')).toBe(false)
  })
})

describe('offerState', () => {
  const state = (version: string, p?: Plugin) => offerState(offer(version), 'Acme/plugins', p)
  it('tells what a person can do with an offer', () => {
    expect(state('1.0.0')).toBe('new')
    expect(state('1.0.0', plugin(installed('1.0.0')))).toBe('installed')
    expect(state('1.1.0', plugin(installed('1.0.0')))).toBe('update')
    expect(state('0.9.0', plugin(installed('1.0.0')))).toBe('older')
  })
  it('offers no update that is older than a version from elsewhere', () => {
    const both = plugin(installed('2.0.0', 'other/plugins'), installed('1.0.0'))
    expect(state('1.1.0', both)).toBe('older')
    expect(state('2.1.0', both)).toBe('update')
  })
  it('tells another file with a version that is installed', () => {
    const rebuilt = { ...installed('1.0.0'), digest: 'sha256:other' }
    expect(state('1.0.0', plugin(rebuilt))).toBe('clash')
    expect(state('1.0.0', plugin({ ...rebuilt, source: '' }))).toBe('clash')
  })
  it('never calls a plugin of another source an update', () => {
    expect(state('9.0.0', plugin(installed('1.0.0', 'other/plugins')))).toBe('other')
    expect(state('9.0.0', plugin(installed('1.0.0', '')))).toBe('other')
  })
})

describe('listed', () => {
  const market = (repo: string, version: string): Marketplace => ({
    repo,
    default: false,
    plugins: [offer(version)],
    problems: [],
    read_at: null,
    error: null,
  })
  it('finds the update of a plugin only where it came from', () => {
    const p = plugin(installed('1.0.0'))
    const all = listed([market('other/plugins', '3.0.0'), market('acme/plugins', '2.0.0')], [p])
    expect(all.map((l) => l.state)).toEqual(['other', 'update'])
    expect(updateOf(p, all)?.offer.manifest.version).toBe('2.0.0')
  })
  it('searches the name, the text and the repository', () => {
    const [found] = listed([market('acme/plugins', '1.0.0')], [])
    expect(['SAY', 'says it', 'acme', ' '].every((q) => matches(found!, q))).toBe(true)
    expect(matches(found!, 'deploy')).toBe(false)
  })
})

describe('approving', () => {
  const hosts = { api: ' https://chat.test ' }
  it('saves a new secret under a name of the plugin', () => {
    const choices = { TOKEN: { existing: '', value: ' s ' } }
    const { approval, secrets } = approvalOf(manifest('1.0.0'), hosts, choices, [])
    expect(approval).toEqual({
      hosts: { api: 'https://chat.test' },
      secrets: { TOKEN: 'PLUGIN_SAY_TOKEN' },
    })
    expect(secrets).toEqual([{ name: 'PLUGIN_SAY_TOKEN', value: 's' }])
    expect(missingApproval(manifest('1.0.0'), approval)).toBeNull()
  })
  it('never names a new secret like a variable the daemon may have', () => {
    expect(newSecretName('say', 'GH_TOKEN', [])).toBe('PLUGIN_SAY_GH_TOKEN')
    expect(newSecretName('say', 'PATH', [])).toBe('PLUGIN_SAY_PATH')
  })
  it('never writes over a secret Amaru has', () => {
    expect(newSecretName('say-it', 'TOKEN', [])).toBe('PLUGIN_SAY_IT_TOKEN')
    expect(newSecretName('say', 'TOKEN', ['TOKEN', 'PLUGIN_SAY_TOKEN'])).toBe('PLUGIN_SAY_TOKEN_2')
    const long = newSecretName('p'.repeat(64), 'TOKEN', ['TOKEN'])
    expect(long).toHaveLength(64)
    expect(newSecretName('p'.repeat(64), 'TOKEN', ['TOKEN', long])).toHaveLength(64)
  })
  it('uses a secret Amaru has when the person chooses it', () => {
    const choices = { TOKEN: { existing: 'CHAT', value: 'left over' } }
    const { approval, secrets } = approvalOf(manifest('1.0.0'), hosts, choices, ['CHAT'])
    expect(approval.secrets).toEqual({ TOKEN: 'CHAT' })
    expect(secrets).toEqual([])
  })
  it('says what is missing', () => {
    const { approval } = approvalOf(manifest('1.0.0'), {}, {}, [])
    expect(missingApproval(manifest('1.0.0'), approval)).toContain('address for api')
    approval.hosts.api = 'https://chat.test'
    expect(missingApproval(manifest('1.0.0'), approval)).toContain('TOKEN')
  })
  it('starts from what was approved, and never from a name the author chose', () => {
    const before = installed('1.0.0')
    const [secret] = manifest('1.0.0').secrets
    const first = (s: PluginSecret, b: PluginVersion | undefined, known: string[]) =>
      firstChoice(s, b, known).existing
    expect(first(secret!, before, ['CHAT', 'TOKEN'])).toBe('CHAT')
    expect(first(secret!, undefined, ['TOKEN'])).toBe('')
    // Sent to another host now.
    expect(first({ ...secret!, host: 'log' }, before, ['CHAT'])).toBe('')
    // Deleted since.
    expect(first(secret!, { ...before, missing_secrets: ['CHAT'] }, ['TOKEN'])).toBe('')
  })
  it('keeps an approved secret that is only in the environment of the daemon', () => {
    const [secret] = manifest('1.0.0').secrets
    expect(firstChoice(secret!, installed('1.0.0'), []).existing).toBe('CHAT')
  })
})

describe('plugin steps', () => {
  it('run the newest version that was approved', () => {
    const p = plugin(installed('2.0.0', 'acme/plugins', false), installed('1.0.0'))
    expect(versionToUse(p)?.version).toBe('1.0.0')
    expect(versionToUse(plugin(installed('2.0.0', '', false)))?.version).toBe('2.0.0')
  })
  it('keep only the settings another version has', () => {
    const at = { x: 1, y: 2 }
    const node = newPluginNode(installed('1.0.0'), 'say', at)
    expect(node).toMatchObject({ kind: 'plugin', version: '1.0.0', digest: 'sha256:1.0.0' })
    const p = plugin(installed('1.1.0'), installed('1.0.0'))
    const newer = newerFor(node, p)!
    const next = withVersion({ ...node, config: { text: 'hi', old: 'x' } }, newer)
    expect(next).toMatchObject({ version: '1.1.0', digest: 'sha256:1.1.0', config: { text: 'hi' } })
    expect(next.position).toEqual(at)
    expect(newerFor(next, p)).toBeUndefined()
  })
  it('say when a newer version is from elsewhere', () => {
    const version = installed('1.0.0')
    expect(otherSource(installed('2.0.0', 'Acme/Plugins'), version)).toBeUndefined()
    expect(otherSource(installed('2.0.0', 'other/plugins'), version)).toBe('other/plugins')
    expect(otherSource(installed('2.0.0', ''), version)).toBe('From a file')
    // Where a version that is gone was from, nobody knows.
    expect(otherSource(installed('2.0.0'), undefined)).toBe('acme/plugins')
  })
  it('say what they reach', () => {
    expect(reachText(installed('1.0.0'))).toBe('Reaches chat.test with CHAT')
    expect(reachText(installed('1.0.0', '', false))).toBe('Not approved yet')
  })
})
