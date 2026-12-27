import { expect, it } from 'vitest'
import { effortSourceLabel, levelLabel, planApplies, planState } from './effort'

it('names effort levels', () => {
  expect(levelLabel('lite')).toBe('Lite')
  expect(levelLabel('balanced')).toBe('Balanced')
  expect(levelLabel('max')).toBe('Max')
})

it('names where a level came from', () => {
  expect(effortSourceLabel('triage')).toBe('triage')
  expect(effortSourceLabel('user')).toBe('a person')
  expect(effortSourceLabel('escalated')).toBe('escalation')
  expect(effortSourceLabel('default')).toContain('default')
})

it('shows the plan state the way `read_plan` reads it', () => {
  // `on` always plans, whatever the choice.
  expect(planState('on', { plan_needed: false })).toBe('planned')
  // A plan is only ignored when it is explicitly turned off and not `on`.
  expect(planState('off', { plan_needed: false })).toBe('skipped')
  expect(planState('adaptive', { plan_needed: false })).toBe('skipped')
  // A plan that was asked for is followed, whoever the level ended up with —
  // a forced self-review raising the level does not read as "no plan".
  expect(planState('off', { plan_needed: true })).toBe('planned')
  expect(planState('adaptive', { plan_needed: true })).toBe('planned')
  // Undecided (`null`): the file the planner may have written is still used,
  // so the badge stays silent rather than claiming "no plan".
  expect(planState('off', { plan_needed: null })).toBe('auto')
  expect(planState('adaptive', { plan_needed: null })).toBe('auto')
  expect(planState(undefined, null)).toBe('auto')
})

it('plans only for a fresh implement ticket', () => {
  expect(planApplies({ goal: 'implement', origin: 'manual' })).toBe(true)
  expect(planApplies({ goal: 'implement', origin: 'adopted' })).toBe(false)
  expect(planApplies({ goal: 'analyze', origin: 'manual' })).toBe(false)
  expect(planApplies({ goal: 'review', origin: 'manual' })).toBe(false)
  expect(planApplies({ goal: 'backport', origin: 'manual' })).toBe(false)
})
