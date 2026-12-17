// Pure helpers for the Costs page.

import type { Info, ProfileBreakdown } from './api/types'

/** Whether `value` names a project as `owner/name`. */
export function isRepo(value: unknown): value is string {
  if (typeof value !== 'string') return false
  const parts = value.split('/')
  return parts.length === 2 && parts.every((p) => p.length > 0)
}

/** The Costs page's address: `?project=owner/name`, dropped when it is not a project. */
export function costsSearch(search: Record<string, unknown>): { project?: string } {
  return isRepo(search.project) ? { project: search.project } : {}
}

/** What a By profile row is called. */
export function profileLabel(row: Pick<ProfileBreakdown, 'profile_id' | 'name'>): string {
  if (row.name) return row.name
  if (row.profile_id) return `${row.profile_id} (deleted)`
  return 'No profile'
}

/** The projects to pick from: the configured ones, plus `current` when it is not one of them
 * (a removed project whose costs are still recorded). */
export function projectOptions(info: Pick<Info, 'projects'> | undefined, current?: string) {
  const repos = info?.projects.map((p) => p.repo) ?? []
  return current && !repos.includes(current) ? [...repos, current] : repos
}
