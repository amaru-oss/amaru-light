// Turn what a catalog page or a README shows into server specs: an install
// command (npx, uvx, docker run, node, python…), an http(s) URL, or an
// `mcpServers` JSON block (Claude, Cursor) or VS Code's `servers`. Runs in
// the page only: nothing is fetched.

import type { McpServerSpec } from './api/types'

export type ImportResult = { ok: true; servers: McpServerSpec[] } | { ok: false; error: string }

export const EMPTY_SPEC: McpServerSpec = {
  name: '',
  description: '',
  transport: 'stdio',
  command: '',
  args: [],
  url: '',
  env: {},
  headers: {},
  docs_url: null,
  enabled: true,
}

/** Names that look like a credential: offered to move into secrets. */
const CREDENTIAL = /(TOKEN|KEY|SECRET|PASSWORD|PASS|PAT)$/i

/** Whether `name = value` holds a credential written in plain text. */
export function looksLikeCredential(name: string, value: string): boolean {
  return CREDENTIAL.test(name.replace(/[^A-Za-z]/g, '')) && value !== '' && !value.includes('${')
}

/** The secret name a plain value moves to: `X-Api-Key` becomes `X_API_KEY`. */
export function secretName(name: string): string {
  return name
    .toUpperCase()
    .replace(/[^A-Z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .replace(/^(\d)/, '_$1')
}

/** The secret a server's credential moves to: named after the server and
 *  the field (`WIDGETS_SEARCH_API_KEY`), so that two servers reading `API_KEY`
 *  never share one, and a field named `GH_TOKEN` does not take the daemon's. */
export function moveTargetName(server: string, field: string): string {
  return secretName(server.trim() ? `${server} ${field}` : field)
}

/** Split a command line the way a shell does, with quotes and backslashes. */
export function splitCommand(line: string): string[] {
  const out: string[] = []
  let word = ''
  let quote: '"' | "'" | null = null
  let started = false
  for (let i = 0; i < line.length; i++) {
    const c = line[i]!
    if (quote) {
      if (c === quote) quote = null
      else if (c === '\\' && quote === '"' && i + 1 < line.length) word += line[++i]
      else word += c
    } else if (c === '"' || c === "'") {
      quote = c
      started = true
    } else if (c === '\\' && i + 1 < line.length) {
      const next = line[++i]
      if (next !== '\n') word += next
      started = true
    } else if (/\s/.test(c)) {
      if (started) out.push(word)
      word = ''
      started = false
    } else {
      word += c
      started = true
    }
  }
  if (quote) throw new Error('a quote is not closed')
  if (started) out.push(word)
  return out
}

/** A readable name from a package or image: `@playwright/mcp@latest` becomes `Playwright`. */
function nameFrom(words: string[], url?: string): string {
  if (url) {
    try {
      const host = new URL(url).hostname.replace(/^(mcp|api|www)\./, '')
      return title(host.split('.')[0] ?? 'Server')
    } catch {
      return 'Server'
    }
  }
  // A docker image comes last; a package comes first after the runner.
  const pkg =
    (words[0] === 'docker' ? words.at(-1) : words.find((w, i) => i > 0 && !w.startsWith('-'))) ??
    words[0] ??
    'server'
  const base = pkg
    .replace(/^@/, '')
    .replace(/@[^/]*$/, '')
    .split(/[/:]/)
    .filter((p) => p && p !== 'mcp' && p !== 'modelcontextprotocol')
  const last = (base.at(-1) ?? pkg).replace(/^(mcp-server-|server-|mcp-)|(-mcp-server|-mcp)$/g, '')
  return title(last)
}

function title(text: string): string {
  return text
    .split(/[-_]/)
    .filter(Boolean)
    .map((w) => w[0]!.toUpperCase() + w.slice(1))
    .join(' ')
}

/** Leading `NAME=value` words of a command line go to the environment. */
function fromCommand(line: string): McpServerSpec {
  const words = splitCommand(line.replace(/^\$\s+/, ''))
  const env: Record<string, string> = {}
  while (words[0] && /^[A-Za-z_][A-Za-z0-9_]*=/.test(words[0])) {
    const [name, ...rest] = words.shift()!.split('=')
    env[name!] = rest.join('=')
  }
  // `docker run -e NAME=value` passes variables too; keep them as written.
  for (let i = 0; i < words.length - 1; i++) {
    if ((words[i] === '-e' || words[i] === '--env') && words[i + 1]!.includes('=')) {
      const [name, ...rest] = words[i + 1]!.split('=')
      env[name!] = rest.join('=')
      words[i + 1] = name!
    }
  }
  const [command, ...args] = words
  if (!command) throw new Error('the command is empty')
  return { ...EMPTY_SPEC, name: nameFrom(words), command, args, env }
}

function fromUrl(url: string): McpServerSpec {
  return { ...EMPTY_SPEC, name: nameFrom([], url), transport: 'http', url }
}

type JsonServer = {
  type?: string
  command?: string
  args?: unknown[]
  env?: Record<string, unknown>
  url?: string
  serverUrl?: string
  headers?: Record<string, unknown>
}

const strings = (m: Record<string, unknown> | undefined) =>
  Object.fromEntries(Object.entries(m ?? {}).map(([k, v]) => [k, String(v)]))

/** VS Code's `${env:NAME}` and `${input:name}` become Amaru's `${NAME}`. */
function references(value: string): string {
  return value.replace(/\$\{(?:env|input):([^}]+)\}/g, (_, n: string) => `\${${secretName(n)}}`)
}

function withReferences(m?: Record<string, unknown>): Record<string, string> {
  return Object.fromEntries(Object.entries(strings(m)).map(([k, v]) => [k, references(v)]))
}

function fromJsonServer(name: string, s: JsonServer): McpServerSpec {
  const url = s.url ?? s.serverUrl
  if (url) {
    return { ...EMPTY_SPEC, name, transport: 'http', url, headers: withReferences(s.headers) }
  }
  if (!s.command) throw new Error(`${name} has neither a command nor a url`)
  return {
    ...EMPTY_SPEC,
    name,
    command: s.command,
    args: (s.args ?? []).map((a) => references(String(a))),
    env: withReferences(s.env),
  }
}

function fromJson(text: string): McpServerSpec[] {
  const data = JSON.parse(text) as Record<string, unknown>
  const block =
    (data.mcpServers as Record<string, JsonServer> | undefined) ??
    (data.servers as Record<string, JsonServer> | undefined) ??
    ((data.mcp as Record<string, unknown> | undefined)?.servers as
      Record<string, JsonServer> | undefined)
  // A single server object pasted on its own.
  if (!block) return [fromJsonServer('Server', data as JsonServer)]
  const servers = Object.entries(block).map(([name, s]) => fromJsonServer(name, s))
  if (servers.length === 0) throw new Error('the JSON lists no server')
  return servers
}

/** Read what was pasted; several servers come from JSON only. */
export function parseImport(input: string): ImportResult {
  const text = input.trim()
  if (!text) return { ok: false, error: 'Paste a command, a URL or a JSON configuration.' }
  try {
    if (text.startsWith('{')) return { ok: true, servers: fromJson(text) }
    if (/^https?:\/\/\S+$/.test(text)) return { ok: true, servers: [fromUrl(text)] }
    if (text.includes('\n') && !/\\\n/.test(text)) {
      return { ok: false, error: 'Paste one command line, or the JSON block as a whole.' }
    }
    return { ok: true, servers: [fromCommand(text)] }
  } catch (e) {
    const why = e instanceof Error ? e.message : String(e)
    return { ok: false, error: `Cannot read it: ${why}.` }
  }
}
