import { describe as group, expect, it } from 'vitest'
import type { StateInfo, Ticket } from './api/types'
import {
  canPublish,
  canSkipChecks,
  countGroups,
  filterTickets,
  groupOf,
  selfReviewLabel,
  stateLabel,
} from './tickets'

function ticket(over: Partial<Ticket> = {}): Ticket {
  return {
    id: 1,
    repo: 'me/app',
    number: 4,
    key: null,
    title: 'Fix the login',
    body: '',
    origin: 'manual',
    goal: 'implement',
    state: 'QUEUED',
    reason: null,
    branch: null,
    base: null,
    stacked_on: null,
    worktree: null,
    session_id: null,
    session_agent: null,
    pr_number: null,
    fix_rounds: 0,
    review_rounds: 0,
    blocked_at: null,
    blocked_from: null,
    summary: null,
    complete: false,
    self_reviewed: false,
    labels: [],
    guard_rejected: null,
    guard_allowed: [],
    review: null,
    checks_skipped_by: null,
    created_at: '2026-12-01T10:00:00Z',
    updated_at: '2026-12-01T10:00:00Z',
    reference: 'me/app#4',
    issue_url: 'https://github.com/me/app/issues/4',
    pr_url: null,
    branch_url: null,
    agent: 'claude',
    ...over,
  }
}

const states: StateInfo[] = [
  { name: 'QUEUED', active: true, terminal: false },
  { name: 'AWAITING_REVIEW', active: false, terminal: false },
  { name: 'BLOCKED', active: false, terminal: false },
  { name: 'DONE', active: false, terminal: true },
  { name: 'CANCELLED', active: false, terminal: true },
]

group('groupOf', () => {
  it('follows the daemon list', () => {
    expect(groupOf('QUEUED', states)).toBe('active')
    expect(groupOf('AWAITING_REVIEW', states)).toBe('review')
    expect(groupOf('BLOCKED', states)).toBe('blocked')
    expect(groupOf('DONE', states)).toBe('done')
    expect(groupOf('CANCELLED', states)).toBe('cancelled')
  })
  it('falls back before the daemon answered', () => {
    expect(groupOf('IMPLEMENTING')).toBe('active')
  })
})

group('canPublish', () => {
  const blocked = { state: 'BLOCKED', blocked_from: 'CHECKING', branch: 'amaru/4' } as const
  it('needs committed work on a branch', () => {
    expect(canPublish(ticket(blocked))).toBe(true)
    expect(canPublish(ticket({ ...blocked, branch: null }))).toBe(false)
  })
  it('never publishes an analysis', () => {
    expect(canPublish(ticket({ ...blocked, goal: 'analyze' }))).toBe(false)
  })
  it('needs a blocked ticket stopped while working', () => {
    expect(canPublish(ticket({ ...blocked, blocked_from: 'PREPARING' }))).toBe(false)
    expect(canPublish(ticket({ ...blocked, state: 'CHECKING' }))).toBe(false)
  })
})

group('canSkipChecks', () => {
  it('allows checks ahead or failing ones', () => {
    expect(canSkipChecks(ticket({ state: 'IMPLEMENTING' }))).toBe(true)
    expect(canSkipChecks(ticket({ state: 'BLOCKED', blocked_from: 'CHECKING' }))).toBe(true)
    expect(canSkipChecks(ticket({ state: 'BLOCKED', blocked_from: 'PREPARING' }))).toBe(false)
    expect(canSkipChecks(ticket({ state: 'AWAITING_REVIEW' }))).toBe(false)
  })
})

group('filterTickets', () => {
  const all = [
    ticket({ id: 1, state: 'QUEUED' }),
    ticket({ id: 2, state: 'BLOCKED', title: 'Slow build', agent: 'other' }),
    ticket({ id: 3, state: 'DONE', origin: 'autonomous' }),
    ticket({ id: 4, state: 'CANCELLED', goal: 'analyze' }),
  ]
  const ids = (f: Parameters<typeof filterTickets>[1]) =>
    filterTickets(all, f, states).map((t) => t.id)

  it('filters by group, finished counting cancelled', () => {
    expect(ids({ group: 'blocked' })).toEqual([2])
    expect(ids({ group: 'done' })).toEqual([3, 4])
    expect(ids({ group: 'open' })).toEqual([1, 2])
  })
  it('searches id, title and reference', () => {
    expect(ids({ q: '#2' })).toEqual([2])
    expect(ids({ q: 'slow' })).toEqual([2])
    expect(ids({ q: 'me/app#4' })).toEqual([1, 2, 3, 4])
  })
  it('filters by facets', () => {
    expect(ids({ agent: 'other' })).toEqual([2])
    expect(ids({ origin: 'autonomous' })).toEqual([3])
    expect(ids({ goal: 'analyze' })).toEqual([4])
  })
  it('counts the groups', () => {
    expect(countGroups(all, states)).toEqual({ active: 1, review: 0, blocked: 1, done: 2 })
  })
})

group('labels', () => {
  it('reads states and settings as words', () => {
    expect(stateLabel('SELF_REVIEW')).toBe('self review')
    expect(selfReviewLabel('same_agent')).toBe('same agent')
  })
})
