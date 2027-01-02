// A project's dispatch rules as the web page edits them: the form of one rule,
// what is wrong with it, and how a rule reads in one line. Pure, for tests.

import type { DispatchAction, DispatchEvent, DispatchRule } from './api/workflow-types'

export const EVENTS: readonly { value: DispatchEvent; label: string; description: string }[] = [
  { value: 'opened', label: 'Opened', description: 'Someone opens a pull request' },
  { value: 'pushed', label: 'Pushed', description: 'New commits arrive on it' },
  { value: 'labeled', label: 'Labeled', description: 'Someone adds a label' },
  {
    value: 'ready_for_review',
    label: 'Ready for review',
    description: 'A draft is marked ready',
  },
]

export const ACTIONS: readonly { value: DispatchAction; label: string; description: string }[] = [
  {
    value: 'babysit',
    label: 'Babysit',
    description: 'Keep it green: fix checks and conflicts, answer reviews',
  },
  {
    value: 'takeover',
    label: 'Take over',
    description: 'Finish the work on it as if Amaru had opened it',
  },
  {
    value: 'ignore',
    label: 'Ignore',
    description:
      'Leave it alone for now: a later event, such as a new label, can match another rule',
  },
]

const EVENT_TEXT: Record<DispatchEvent, string> = {
  opened: 'Opened',
  pushed: 'New commits',
  labeled: 'Labeled',
  ready_for_review: 'Ready for review',
}

const ACTION_TEXT: Record<DispatchAction, string> = {
  babysit: 'babysit',
  takeover: 'take over',
  ignore: 'ignore',
}

/** A rule as its dialog edits it: text where the rule has lists and nulls. */
export interface RuleForm {
  event: DispatchEvent
  label: string
  /** Logins separated by commas. */
  authors: string
  include_drafts: boolean
  base: string
  action: DispatchAction
  enabled: boolean
}

export const NEW_RULE: RuleForm = {
  event: 'opened',
  label: '',
  authors: '',
  include_drafts: false,
  base: '',
  action: 'babysit',
  enabled: true,
}

/** "renovate-bot, @me ,," reads as ["renovate-bot", "me"]: no @, no blanks, no repeats. */
export function parseAuthors(text: string): string[] {
  const logins = text
    .split(/[,\s]+/)
    .map((l) => l.trim().replace(/^@/, ''))
    .filter(Boolean)
  return [...new Set(logins)]
}

/** Trimmed text, or null when nothing is left. */
function orNull(text: string): string | null {
  const trimmed = text.trim()
  return trimmed ? trimmed : null
}

export function toForm(rule: DispatchRule): RuleForm {
  return {
    event: rule.event,
    label: rule.label ?? '',
    authors: rule.authors.join(', '),
    include_drafts: rule.include_drafts,
    base: rule.base ?? '',
    action: rule.action,
    enabled: rule.enabled,
  }
}

/** What keeps the form from being a rule, or null when nothing does. */
export function formProblem(form: RuleForm): string | null {
  if (form.event === 'labeled' && !orNull(form.label)) return 'Name the label that adopts it.'
  return null
}

/** The rule the form makes, keeping the id of the rule it edits. */
export function fromForm(form: RuleForm, id?: number | null): DispatchRule {
  return {
    ...(id == null ? {} : { id }),
    event: form.event,
    label: orNull(form.label),
    authors: parseAuthors(form.authors),
    include_drafts: form.include_drafts,
    base: orNull(form.base),
    action: form.action,
    enabled: form.enabled,
  }
}

/** "Opened, by renovate-bot, into main → babysit": a rule in a line. */
export function describeRule(rule: DispatchRule): string {
  const when = rule.event === 'labeled' ? `Labeled ${rule.label ?? '?'}` : EVENT_TEXT[rule.event]
  const filters = [
    rule.event !== 'labeled' && rule.label ? `with ${rule.label}` : '',
    rule.authors.length ? `by ${rule.authors.join(' or ')}` : '',
    rule.base ? `into ${rule.base}` : '',
    rule.include_drafts ? 'drafts too' : '',
  ].filter(Boolean)
  return `${[when, ...filters].join(', ')} → ${ACTION_TEXT[rule.action]}`
}

/** The rules with the one at `index` swapped with its neighbour; unchanged at an end. */
export function moveRule<T>(rules: T[], index: number, by: -1 | 1): T[] {
  const other = index + by
  const [a, b] = [rules[index], rules[other]]
  if (a === undefined || b === undefined) return rules
  return rules.map((r, i) => (i === index ? b : i === other ? a : r))
}
