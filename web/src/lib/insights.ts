// Pure helpers for the Insights page.

import type { AgentCost, Insights } from './api/types'
import { costsSearch } from './costs'

export const TABS = ['overview', 'stops', 'cost'] as const
export type InsightsTab = (typeof TABS)[number]

export interface InsightsSearch {
  project?: string
  /** The open tab; the overview without it. */
  tab?: InsightsTab
}

/** The Insights page's address: `?project=owner/name&tab=stops`. */
export function insightsSearch(search: Record<string, unknown>): InsightsSearch {
  const tab = TABS.find((t) => t === search.tab)
  return { ...costsSearch(search), ...(tab && tab !== 'overview' ? { tab } : {}) }
}

export interface Span {
  from: string
  to: string
}

const HOUR = 3_600_000
const DAY = 24 * HOUR

/** The end of the hour of `now`, so that a reload within it asks for the same. */
export const hourEnd = (now: number) => (Math.floor(now / HOUR) + 1) * HOUR

/** `count` periods of `days` days one after another, the last one up to `end`. */
export function spans(end: number, days: number, count: number): Span[] {
  const at = (back: number) => new Date(end - back * days * DAY).toISOString()
  return Array.from({ length: count }, (_, i) => ({ from: at(count - i), to: at(count - i - 1) }))
}

/** The middle value; null without any. */
export function median(values: number[]): number | null {
  const sorted = values.toSorted((a, b) => a - b)
  const high = sorted[Math.floor(sorted.length / 2)]
  const low = sorted[Math.floor((sorted.length - 1) / 2)]
  return high === undefined || low === undefined ? null : (low + high) / 2
}

/** `part` of `whole` in percent; null without a whole. */
export const percent = (part: number, whole: number) =>
  whole ? Math.round((part / whole) * 100) : null

/** A length of time in the unit that says enough: "12 min", "3.4 h", "2.5 days". */
export function span(secs: number | null): string {
  if (secs === null) return '-'
  if (secs < 60) return 'under 1 min'
  if (secs < 3_600) return `${Math.round(secs / 60)} min`
  return secs < 2 * 86_400 ? `${(secs / 3_600).toFixed(1)} h` : `${(secs / 86_400).toFixed(1)} days`
}

/** All that was spent for each merged pull request; null when no session has a price. */
export function costPerMerge({ cost, merged }: Pick<Insights, 'cost' | 'merged'>): number | null {
  return merged && cost.sessions > cost.unpriced ? cost.usd / merged : null
}

export function agentLabel({ profile, runtime, model }: AgentCost): string {
  return [profile ?? runtime, model].filter(Boolean).join(', ')
}
