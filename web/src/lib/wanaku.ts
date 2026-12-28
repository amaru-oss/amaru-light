// What the MCP page shows of Wanaku: filters, counts and input schemas.

import type { WanakuEntry, WanakuForwardSpec, WanakuInventory, WanakuKind } from './api/types'

/** What narrows a list of entries, as the address keeps it. */
export interface EntryFilter {
  q?: string
  /** Only what came from this forward. */
  forward?: string
  /** Only what agents can use, or cannot. */
  state?: 'on' | 'off'
}

/** The filter an address holds, without what makes no sense. */
export function entryFilter(search: Record<string, unknown>): EntryFilter {
  const text = (value: unknown) => (typeof value === 'string' && value ? value : undefined)
  const state = search.state === 'on' || search.state === 'off' ? search.state : undefined
  const q = text(search.q)
  const forward = text(search.forward)
  return { ...(q && { q }), ...(forward && { forward }), ...(state && { state }) }
}

/** The entries a filter leaves. */
export function filterEntries(entries: WanakuEntry[], filter: EntryFilter): WanakuEntry[] {
  const needle = filter.q?.trim().toLowerCase() ?? ''
  return entries.filter(
    (e) =>
      (!needle ||
        [e.name, e.description, e.uri ?? ''].some((t) => t.toLowerCase().includes(needle))) &&
      (!filter.forward || e.forward === filter.forward) &&
      (!filter.state || e.enabled === (filter.state === 'on')),
  )
}

/** `1 tool`, `2 tools`: a number of what a forward offers. */
export function countOf(n: number, kind: WanakuKind): string {
  return `${n} ${n === 1 ? kind.slice(0, -1) : kind}`
}

/** What a forward offers, in words. */
export function offered(all: WanakuInventory, forward: string): string {
  const of = (kind: WanakuKind) =>
    countOf(all[kind].filter((e) => e.forward === forward).length, kind)
  return [of('tools'), of('resources'), of('prompts')].join(' · ')
}

/** The inventory with `entry` in place of the one it was. */
export function withEntry(
  all: WanakuInventory,
  kind: WanakuKind,
  entry: WanakuEntry,
): WanakuInventory {
  const same = (e: WanakuEntry) => e.name === entry.name && e.namespace === entry.namespace
  return { ...all, [kind]: all[kind].map((e) => (same(e) ? entry : e)) }
}

/** One thing a tool or a prompt takes. */
export interface InputField {
  name: string
  type?: string
  required: boolean
  description: string
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value)

/** The type a schema names; one that names none (`anyOf`, `$ref`) has none here. */
function typeOf(schema: Record<string, unknown>): string | undefined {
  if (typeof schema.type === 'string') return schema.type
  if (Array.isArray(schema.type)) return schema.type.join(' or ')
  return undefined
}

/** What an entry takes. A tool's schema is its server's: it can be anything. */
export function inputFields(entry: WanakuEntry): InputField[] {
  const schema = entry.input_schema
  if (!isRecord(schema) || !isRecord(schema.properties)) return entry.arguments
  const required = Array.isArray(schema.required) ? schema.required : []
  return Object.entries(schema.properties).map(([name, value]) => {
    const field = isRecord(value) ? value : {}
    return {
      name,
      type: typeOf(field),
      required: required.includes(name),
      description: typeof field.description === 'string' ? field.description : '',
    }
  })
}

/** Why a new forward cannot have this name, or null. Mirrors `ForwardSpec::check_name`. */
function nameProblem(raw: string): string | null {
  const name = raw.trim()
  if (!name) return 'Enter a name.'
  if (!/^[\w.-]*[A-Za-z0-9][\w.-]*$/.test(name)) {
    return "The name has only letters, digits, '-', '_' and '.'."
  }
  return null
}

/**
 * A reason the form cannot be saved yet, or null. Mirrors `ForwardSpec::clean`.
 * Only a new forward's name is checked: one made outside Amaru may have another.
 */
export function forwardProblem(spec: WanakuForwardSpec, isNew: boolean): string | null {
  const wrongName = isNew ? nameProblem(spec.name) : null
  if (wrongName) return wrongName
  if (!/^https?:\/\/[^/]/.test(spec.address.trim())) {
    return 'The address starts with http:// or https://.'
  }
  if (spec.address.includes('${')) {
    return 'Wanaku takes no secret in an address: add it as an MCP server instead.'
  }
  return null
}
