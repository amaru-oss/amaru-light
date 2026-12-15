// The projects list: its address, filters and pages.

import type { Project } from './api/types'
import { pick } from './ticket-search'

export const PROJECT_PAGE_SIZES = [10, 25, 50] as const

export interface ProjectSearch {
  q?: string
  page?: number
  per_page?: (typeof PROJECT_PAGE_SIZES)[number]
}

function text(value: unknown): string | undefined {
  return typeof value === 'string' && value.trim() ? value : undefined
}

function whole(value: unknown): number | undefined {
  const n = typeof value === 'number' ? value : typeof value === 'string' ? Number(value) : NaN
  return Number.isInteger(n) && n > 0 ? n : undefined
}

/** The projects list's address, checked; defaults are left out. */
export function projectSearch(search: Record<string, unknown>): ProjectSearch {
  const page = whole(search.page)
  const perPage = pick(String(whole(search.per_page)), PROJECT_PAGE_SIZES.map(String))
  return Object.fromEntries(
    Object.entries({
      q: text(search.q),
      page: page && page > 1 ? page : undefined,
      per_page: perPage && perPage !== '10' ? Number(perPage) : undefined,
    }).filter(([, v]) => v !== undefined),
  ) as ProjectSearch
}

/** Projects whose repository, fork or Jira project has `q`. */
export function filterProjects(projects: Project[], { q }: { q?: string }): Project[] {
  const needle = q?.trim().toLowerCase() ?? ''
  return projects
    .filter(
      (p) =>
        !needle ||
        [p.repo, p.fork ?? '', p.settings.jira?.project ?? ''].some((s) =>
          s.toLowerCase().includes(needle),
        ),
    )
    .toSorted((a, b) => a.repo.localeCompare(b.repo))
}

/** The items of one page; a page past the end gives the last one. */
export function pageOf<T>(items: T[], page: number, perPage: number): { items: T[]; page: number } {
  const last = Math.max(1, Math.ceil(items.length / perPage))
  const p = Math.min(Math.max(1, page), last)
  return { items: items.slice((p - 1) * perPage, p * perPage), page: p }
}
