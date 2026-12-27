// The ticket's effort as the page reads it. The daemon (src/ticket.rs and
// src/lifecycle) is the authority; these only mirror its labels so the ticket
// page can name a level and where it came from.

import type { Effort, EffortLevel, EffortSource, PlanMode, Ticket } from './api/types'

const LEVEL_LABEL: Record<EffortLevel, string> = {
  lite: 'Lite',
  balanced: 'Balanced',
  max: 'Max',
}

/** `balanced` reads as "Balanced". */
export function levelLabel(level: EffortLevel): string {
  return LEVEL_LABEL[level]
}

const SOURCE_LABEL: Record<EffortSource, string> = {
  default: 'the project default',
  user: 'a person',
  triage: 'triage',
  rules: 'the diff rules',
  escalated: 'escalation',
}

/** `triage` reads as "triage"; what set the ticket's level. */
export function effortSourceLabel(source: EffortSource): string {
  return SOURCE_LABEL[source]
}

/**
 * Whether a plan phase runs for the ticket at all. Only a fresh `implement`
 * ticket plans; an analysis, review or backport goal has no plan step, and an
 * adopted ticket runs a workflow without one — `plan_phase` in
 * src/lifecycle/plan.rs returns early for all of them. The page hides the plan
 * badge and the plan text when this is false, so a project set to always plan
 * (`on`) does not make those tickets claim a plan that never runs.
 */
export function planApplies(ticket: Pick<Ticket, 'goal' | 'origin'>): boolean {
  return ticket.goal === 'implement' && ticket.origin !== 'adopted'
}

/**
 * How the page should show the plan for a ticket that plans (`planApplies`).
 * This follows `read_plan` in src/lifecycle/plan.rs — which decides whether a
 * written plan is used — not `should_plan`, so the page never says "no plan"
 * about a plan the implement turn still follows: a plan is ignored only when
 * the project is not `on` and the choice is an explicit `false`. `'planned'`
 * when the project always plans or a plan was asked for; `'skipped'` only when
 * it was explicitly turned off; `'auto'` while nothing has decided (`null`),
 * where any file the planner wrote is still used, so the badge stays silent but
 * the plan text shows.
 */
export function planState(
  mode: PlanMode | undefined,
  effort: Pick<Effort, 'plan_needed'> | null | undefined,
): 'planned' | 'skipped' | 'auto' {
  const needed = effort?.plan_needed
  if (mode !== 'on' && needed === false) return 'skipped'
  if (mode === 'on' || needed === true) return 'planned'
  return 'auto'
}
