import { describe, expect, it } from 'vitest'
import type { DispatchRule } from './api/workflow-types'
import {
  NEW_RULE,
  describeRule,
  formProblem,
  fromForm,
  moveRule,
  parseAuthors,
  toForm,
} from './dispatch-rules'

const rule = (over: Partial<DispatchRule> = {}): DispatchRule => ({
  id: 1,
  event: 'opened',
  label: null,
  authors: [],
  include_drafts: false,
  base: null,
  action: 'babysit',
  enabled: true,
  ...over,
})

describe('parseAuthors', () => {
  it('splits on commas and spaces, drops @, blanks and repeats', () => {
    expect(parseAuthors(' renovate-bot, @me ,,me  you')).toEqual(['renovate-bot', 'me', 'you'])
  })

  it('reads nothing as anyone', () => {
    expect(parseAuthors('  , ')).toEqual([])
  })
})

describe('formProblem', () => {
  it('asks a labeled rule for its label', () => {
    expect(formProblem({ ...NEW_RULE, event: 'labeled', label: '  ' })).toMatch(/label/)
    expect(formProblem({ ...NEW_RULE, event: 'labeled', label: 'amaru-adopt' })).toBeNull()
  })

  it('lets other events go without a label', () => {
    expect(formProblem(NEW_RULE)).toBeNull()
  })
})

describe('fromForm', () => {
  it('trims text, turns empty text into null and keeps the id', () => {
    const made = fromForm(
      { ...NEW_RULE, label: ' ', base: ' main ', authors: 'a, b', action: 'takeover' },
      7,
    )
    expect(made).toEqual({
      id: 7,
      event: 'opened',
      label: null,
      authors: ['a', 'b'],
      include_drafts: false,
      base: 'main',
      action: 'takeover',
      enabled: true,
    })
  })

  it('leaves the id out of a new rule', () => {
    expect(fromForm(NEW_RULE)).not.toHaveProperty('id')
    expect(fromForm(NEW_RULE, null)).not.toHaveProperty('id')
  })

  it('gives back the rule it was made from', () => {
    const saved = rule({ event: 'labeled', label: 'x', authors: ['a', 'b'], base: 'dev' })
    expect(fromForm(toForm(saved), saved.id)).toEqual(saved)
  })
})

describe('describeRule', () => {
  it('reads the event, the filters and the action', () => {
    expect(describeRule(rule({ authors: ['renovate-bot'] }))).toBe(
      'Opened, by renovate-bot → babysit',
    )
    expect(describeRule(rule({ event: 'labeled', label: 'amaru-adopt', action: 'takeover' }))).toBe(
      'Labeled amaru-adopt → take over',
    )
    expect(
      describeRule(
        rule({
          event: 'pushed',
          label: 'deps',
          authors: ['a', 'b'],
          base: 'main',
          include_drafts: true,
          action: 'ignore',
        }),
      ),
    ).toBe('New commits, with deps, by a or b, into main, drafts too → ignore')
  })
})

describe('moveRule', () => {
  it('swaps a rule with its neighbour', () => {
    expect(moveRule(['a', 'b', 'c'], 1, -1)).toEqual(['b', 'a', 'c'])
    expect(moveRule(['a', 'b', 'c'], 1, 1)).toEqual(['a', 'c', 'b'])
  })

  it('leaves the list alone at an end', () => {
    const list = ['a', 'b']
    expect(moveRule(list, 0, -1)).toBe(list)
    expect(moveRule(list, 1, 1)).toBe(list)
  })
})
