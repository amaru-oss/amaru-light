import { expect, it } from 'vitest'
import { describe, mergeToolEvents, outcome } from './events'

let nextId = 1
const event = (kind: string, payload: Record<string, unknown>) => ({
  id: nextId++,
  at: '2026-12-01T10:00:00Z',
  kind,
  payload,
})

it('reads state changes', () => {
  const v = describe(event('STATE', { from: 'QUEUED', to: 'PREPARING' }))
  expect(v.tone).toBe('state')
  expect(v.text).toBe('queued → preparing')
})

it('shows tool name and folds input', () => {
  const v = describe(event('AGENT_TOOL', { tool: 'Bash', input: 'cargo test\n--workspace' }))
  expect(v).toMatchObject({ tone: 'tool', text: 'Bash', fold: true, code: true })
  expect(v.detail).toBe('cargo test\n--workspace')
})

it('shows tool name without input', () => {
  const v = describe(event('AGENT_TOOL', { tool: 'Bash' }))
  expect(v).toMatchObject({ tone: 'tool', text: 'Bash', code: true })
  expect(v.detail).toBeUndefined()
})

it('hides tool result events', () => {
  const v = describe(event('AGENT_TOOL_RESULT', { output: 'some output' }))
  expect(v.hidden).toBe(true)
})

it('describes the guard and sign-in events', () => {
  expect(describe(event('GUARD_REJECTED', { what: 'issue body', why: 'injection' }))).toMatchObject(
    { tone: 'bad', text: 'Stopped by the guard: issue body', detail: 'injection' },
  )
  expect(describe(event('AGENT_SIGNED_OUT', { agent: 'claude', detail: 'x' })).tone).toBe('bad')
  expect(describe(event('AGENT_RETRY', { notice: 'rate limited' })).text).toContain('rate limited')
})

it('folds agent prompt', () => {
  const v = describe(event('AGENT_PROMPT', { prompt: 'implement the feature' }))
  expect(v).toMatchObject({ tone: 'quiet', text: 'Prompt', fold: true })
  expect(v.detail).toBe('implement the feature')
})

it('shows unknown events as data', () => {
  const v = describe(event('SOMETHING_NEW', { a: 1 }))
  expect(v.detail).toBe('{"a":1}')
})

it('merges tool result into preceding tool event', () => {
  const events = [
    event('AGENT_TOOL', { tool: 'Bash', input: 'ls -la' }),
    event('AGENT_TOOL_RESULT', { output: 'file.txt\ndir/' }),
  ]
  const merged = mergeToolEvents(events)
  expect(merged).toHaveLength(1)
  expect(merged[0]!.view.text).toBe('Bash')
  expect(merged[0]!.view.detail).toContain('ls -la')
  expect(merged[0]!.view.detail).toContain('file.txt')
  expect(merged[0]!.view.fold).toBe(true)
})

it('keeps tool result as separate when no preceding tool', () => {
  const events = [
    event('STATE', { from: 'QUEUED', to: 'PREPARING' }),
    event('AGENT_TOOL_RESULT', { output: 'orphaned' }),
  ]
  const merged = mergeToolEvents(events)
  expect(merged).toHaveLength(1)
  expect(merged[0]!.view.tone).toBe('state')
})

it('reads Rust outcomes', () => {
  expect(outcome('Some(Done)')).toBe('done')
  expect(outcome('None')).toBe('no result reported')
})

it('names the profile, its runtime and the resource versions a turn used', () => {
  const v = describe(
    event('PROFILE_APPLIED', {
      profile: 'rev',
      name: 'Rev',
      role: 'code-reviewer',
      runtime: 'claude',
      model: 'opus',
      account: null,
      resources: [{ id: 'review', kind: 'skill', version: 2 }],
    }),
  )
  expect(v.text).toBe('Profile Rev (role code-reviewer) on claude · opus · default sign-in')
  expect(v.detail).toBe('Resources: review v2 (skill)')
})
