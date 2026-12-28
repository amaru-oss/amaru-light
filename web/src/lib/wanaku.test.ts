import { describe, expect, it } from 'vitest'
import type { WanakuEntry, WanakuInventory } from './api/types'
import {
  entryFilter,
  filterEntries,
  forwardProblem,
  inputFields,
  offered,
  withEntry,
} from './wanaku'

function entry(name: string, extra: Partial<WanakuEntry> = {}): WanakuEntry {
  return {
    name,
    namespace: 'amaru',
    description: '',
    enabled: true,
    forward: 'docs',
    uri: null,
    mime_type: null,
    input_schema: null,
    arguments: [],
    ...extra,
  }
}

const inventory: WanakuInventory = {
  namespace: 'amaru',
  namespaces: ['amaru'],
  tools: [entry('search'), entry('search', { namespace: 'staging', forward: 'other' })],
  resources: [entry('manual', { uri: 'docs://manual' })],
  prompts: [],
  forwards: [],
}

describe('entryFilter', () => {
  it('keeps only what the address can mean', () => {
    expect(entryFilter({ q: 'a', forward: 'docs', state: 'off' })).toEqual({
      q: 'a',
      forward: 'docs',
      state: 'off',
    })
    expect(entryFilter({ q: '', forward: 3, state: 'maybe' })).toEqual({})
  })
})

describe('filterEntries', () => {
  const all = [
    entry('search', { description: 'Finds pages.' }),
    entry('merge', { enabled: false, forward: 'github' }),
    entry('manual', { uri: 'docs://widgets' }),
  ]
  const names = (filter: Parameters<typeof filterEntries>[1]) =>
    filterEntries(all, filter).map((e) => e.name)

  it('looks in the name, the description and the address', () => {
    expect(names({ q: ' PAGES ' })).toEqual(['search'])
    expect(names({ q: 'widgets' })).toEqual(['manual'])
  })

  it('narrows by forward and by state', () => {
    expect(names({ forward: 'github' })).toEqual(['merge'])
    expect(names({ state: 'off' })).toEqual(['merge'])
    expect(names({ state: 'on', forward: 'github' })).toEqual([])
  })
})

describe('offered', () => {
  it('counts what came from one forward', () => {
    expect(offered(inventory, 'docs')).toBe('1 tool · 1 resource · 0 prompts')
  })
})

describe('withEntry', () => {
  it('replaces the entry of the same namespace only', () => {
    const { tools } = withEntry(inventory, 'tools', entry('search', { enabled: false }))
    expect(tools.map((t) => t.enabled)).toEqual([false, true])
  })
})

describe('inputFields', () => {
  it('reads the properties of a schema', () => {
    const input_schema = {
      properties: { q: { type: 'string', description: 'What.' }, n: { type: ['integer', 'null'] } },
      required: ['q'],
    }
    expect(inputFields(entry('search', { input_schema }))).toEqual([
      { name: 'q', type: 'string', required: true, description: 'What.' },
      { name: 'n', type: 'integer or null', required: false, description: '' },
    ])
  })

  it('takes any schema a server sends, and the arguments of a prompt', () => {
    for (const input_schema of [null, 'x', [], { properties: 3 }]) {
      expect(inputFields(entry('odd', { input_schema }))).toEqual([])
    }
    expect(inputFields(entry('odd', { input_schema: { properties: { a: true } } }))).toEqual([
      { name: 'a', type: undefined, required: false, description: '' },
    ])
    const args = [{ name: 'topic', required: true, description: '' }]
    expect(inputFields(entry('explain', { arguments: args }))).toEqual(args)
  })
})

describe('forwardProblem', () => {
  const spec = { name: 'docs', address: 'http://docs.test/mcp', namespace: 'amaru' }

  it('says what the daemon would refuse', () => {
    expect(forwardProblem(spec, true)).toBeNull()
    expect(forwardProblem({ ...spec, name: ' ' }, true)).toContain('name')
    for (const name of ['a b', 'a/b', '..']) {
      expect(forwardProblem({ ...spec, name }, true)).toContain('letters')
    }
    expect(forwardProblem({ ...spec, address: 'docs.test' }, true)).toContain('http')
    expect(forwardProblem({ ...spec, address: 'http://a.test/${KEY}' }, true)).toContain('secret')
  })

  it('leaves the name of a forward that exists alone', () => {
    expect(forwardProblem({ ...spec, name: 'team:docs' }, false)).toBeNull()
    expect(forwardProblem({ ...spec, name: 'team:docs', address: '' }, false)).toContain('http')
  })
})
