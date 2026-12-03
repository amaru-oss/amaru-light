// What the page may offer for a ticket. Pure functions; the daemon refuses
// anything it does not allow (src/actions.rs), these only hide what it would.

import type {
  Project,
  ProjectSettings,
  SelfReview,
  StateInfo,
  Ticket,
  TicketState,
} from './api/types'

export type Group = 'active' | 'review' | 'blocked' | 'done' | 'cancelled'

/** Used until /api/info has answered; the same as the daemon's states. */
const FALLBACK: Record<TicketState, Group> = {
  QUEUED: 'active',
  PREPARING: 'active',
  ANALYZING: 'active',
  IMPLEMENTING: 'active',
  CHECKING: 'active',
  SELF_REVIEW: 'active',
  PUBLISHING: 'active',
  ADDRESSING_REVIEW: 'active',
  AWAITING_REVIEW: 'review',
  BLOCKED: 'blocked',
  DONE: 'done',
  CANCELLED: 'cancelled',
}

/** The group of a state, from the daemon's own list when there is one. */
export function groupOf(state: TicketState, states?: StateInfo[]): Group {
  const known = states?.find((s) => s.name === state)
  if (!known) return FALLBACK[state] ?? 'cancelled'
  if (known.terminal) return state === 'DONE' ? 'done' : 'cancelled'
  if (known.active) return 'active'
  return state === 'BLOCKED' ? 'blocked' : 'review'
}

/** `SELF_REVIEW` reads as "self review". */
export function stateLabel(state: string): string {
  return state.toLowerCase().replace(/_/g, ' ')
}

export function isOpen(t: Pick<Ticket, 'state'>): boolean {
  return t.state !== 'DONE' && t.state !== 'CANCELLED'
}

const PUBLISHABLE_FROM: readonly TicketState[] = [
  'IMPLEMENTING',
  'CHECKING',
  'SELF_REVIEW',
  'PUBLISHING',
]

/** Whether the ticket stopped with committed work it has not published. */
export function canPublish(t: Pick<Ticket, 'state' | 'goal' | 'blocked_from' | 'branch'>): boolean {
  return (
    t.state === 'BLOCKED' &&
    t.goal !== 'analyze' &&
    t.branch !== null &&
    t.blocked_from !== null &&
    PUBLISHABLE_FROM.includes(t.blocked_from)
  )
}

const CHECKS_AHEAD: readonly TicketState[] = [
  'IMPLEMENTING',
  'CHECKING',
  'SELF_REVIEW',
  'ADDRESSING_REVIEW',
]

/** Whether the ticket has checks ahead, or is blocked on failing ones. */
export function canSkipChecks(
  t: Pick<Ticket, 'state' | 'blocked_from'>,
  project?: Pick<ProjectSettings, 'checks'>,
): boolean {
  // A project without checks has nothing to skip.
  if (project && !project.checks.length) return false
  if (t.state === 'BLOCKED') return t.blocked_from === 'CHECKING'
  return CHECKS_AHEAD.includes(t.state)
}

export function canUnblock(t: Pick<Ticket, 'state'>): boolean {
  return t.state === 'BLOCKED'
}

/** What happens to guidance sent now, by the ticket's state. */
export function guideHint(state: TicketState): string {
  switch (state) {
    case 'BLOCKED':
      return 'The ticket continues with your directions.'
    case 'AWAITING_REVIEW':
      return 'The agent follows them, the checks run, and the branch is pushed again.'
    case 'QUEUED':
    case 'PREPARING':
      return 'The agent gets them with the issue when it starts.'
    default:
      return 'A running agent is stopped and resumed with them.'
  }
}

/** `SameAgent` from the daemon reads as "same agent". */
export function selfReviewLabel(value: SelfReview): string {
  return { off: 'off', same_agent: 'same agent', other_agent: 'another agent' }[value]
}

/** `2 of 3`, or the count alone when the limit is unknown. */
export function roundsText(done: number, max: number | undefined): string {
  return max === undefined ? String(done) : `${done} of ${max}`
}

/** The project file of a ticket, when the daemon still lists it. */
export function projectOf(
  projects: readonly Project[] | undefined,
  repo: string,
): ProjectSettings | undefined {
  return projects?.find((p) => p.repo.toLowerCase() === repo.toLowerCase())?.settings
}

/** The ticket's filters, as kept in the page's address. */
export interface TicketFilters {
  q?: string
  group?: Group | 'open'
  repo?: string
  agent?: string
  origin?: Ticket['origin']
  goal?: Ticket['goal']
}

/** Whether a ticket matches the search text: id, reference, title, branch or reason. */
export function matchesText(t: Ticket, q: string): boolean {
  const needle = q.trim().toLowerCase()
  if (!needle) return true
  const id = needle.replace(/^#/, '')
  if (String(t.id) === id) return true
  return [t.reference, t.title, t.branch, t.reason, t.agent, t.pr_number ? `#${t.pr_number}` : null]
    .filter((v): v is string => typeof v === 'string')
    .some((v) => v.toLowerCase().includes(needle))
}

export function filterTickets(tickets: Ticket[], f: TicketFilters, states?: StateInfo[]): Ticket[] {
  return tickets.filter((t) => {
    const group = groupOf(t.state, states)
    if (f.group === 'open' && (group === 'done' || group === 'cancelled')) return false
    if (f.group === 'done' && group !== 'done' && group !== 'cancelled') return false
    if (f.group && f.group !== 'open' && f.group !== 'done' && group !== f.group) return false
    if (f.repo && t.repo.toLowerCase() !== f.repo.toLowerCase()) return false
    if (f.agent && t.agent !== f.agent) return false
    if (f.origin && t.origin !== f.origin) return false
    if (f.goal && t.goal !== f.goal) return false
    return f.q ? matchesText(t, f.q) : true
  })
}

/** How many tickets each group has; done counts cancelled ones too. */
export function countGroups(tickets: Ticket[], states?: StateInfo[]) {
  const counts = { active: 0, review: 0, blocked: 0, done: 0 }
  for (const t of tickets) {
    const g = groupOf(t.state, states)
    if (g === 'cancelled') counts.done += 1
    else counts[g] += 1
  }
  return counts
}
