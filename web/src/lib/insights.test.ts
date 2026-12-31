import { describe, expect, it } from 'vitest'
import { costPerMerge, hourEnd, insightsSearch, median, percent, span, spans } from './insights'

describe('insightsSearch', () => {
  it('keeps a project and a tab', () => {
    const search = { project: 'acme/widgets', tab: 'stops' }
    expect(insightsSearch(search)).toEqual(search)
  })

  it('drops the first tab and anything else', () => {
    expect(insightsSearch({ project: 'nope', tab: 'overview', x: 1 })).toEqual({})
    expect(insightsSearch({ tab: 'nope' })).toEqual({})
  })
})

describe('spans', () => {
  it('gives periods that follow each other', () => {
    const end = hourEnd(Date.parse('2026-12-28T09:12:00Z'))
    expect(spans(end, 7, 2)).toEqual([
      { from: '2026-12-14T10:00:00.000Z', to: '2026-12-21T10:00:00.000Z' },
      { from: '2026-12-21T10:00:00.000Z', to: '2026-12-28T10:00:00.000Z' },
    ])
  })
})

describe('numbers', () => {
  it('takes the middle value', () => {
    expect(median([9, 1, 5])).toBe(5)
    expect(median([1, 3])).toBe(2)
    expect(median([])).toBeNull()
  })

  it('has no share of nothing', () => {
    expect(percent(1, 3)).toBe(33)
    expect(percent(0, 0)).toBeNull()
  })

  it('writes times in the unit that says enough', () => {
    expect([null, 20, 720, 5_400, 216_000].map(span)).toEqual([
      '-',
      'under 1 min',
      '12 min',
      '1.5 h',
      '2.5 days',
    ])
  })

  it('has no cost per merge when no session has a price', () => {
    const cost = { usd: 10, sessions: 4, unpriced: 1, cancelled_usd: 0 }
    expect(costPerMerge({ merged: 4, cost })).toBe(2.5)
    expect(costPerMerge({ merged: 0, cost })).toBeNull()
    expect(costPerMerge({ merged: 4, cost: { ...cost, usd: 0, unpriced: 4 } })).toBeNull()
  })
})
