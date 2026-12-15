import { describe, expect, it } from 'vitest'
import type { Project } from './api/types'
import { filterProjects, pageOf, projectSearch } from './projects'

const project = (repo: string, agent: string, extra: Partial<Project> = {}): Project =>
  ({ repo, agent, fork: null, settings: { jira: null }, ...extra }) as unknown as Project

const projects = [
  project('apache/camel', 'profile:engineer', {
    settings: { jira: { project: 'CAMEL' } },
  } as unknown as Partial<Project>),
  project('acme/web', 'claude', { fork: 'me/web' }),
  project('acme/api', 'profile:engineer'),
]

describe('projectSearch', () => {
  it('keeps valid values and drops defaults', () => {
    expect(projectSearch({ q: 'acme', agent: 'claude', page: '3', per_page: '25' })).toEqual({
      q: 'acme',
      page: 3,
      per_page: 25,
    })
    expect(projectSearch({ q: ' ', page: '1', per_page: '10' })).toEqual({})
    expect(projectSearch({ page: 'x', per_page: 7 })).toEqual({})
  })
})

describe('filterProjects', () => {
  it('matches repository, fork and Jira project, sorted by repository', () => {
    expect(filterProjects(projects, { q: 'ACME' }).map((p) => p.repo)).toEqual([
      'acme/api',
      'acme/web',
    ])
    expect(filterProjects(projects, { q: 'me/web' }).map((p) => p.repo)).toEqual(['acme/web'])
    expect(filterProjects(projects, { q: 'camel' }).map((p) => p.repo)).toEqual(['apache/camel'])
  })
})

describe('pageOf', () => {
  it('slices a page and clamps past the end', () => {
    const items = [1, 2, 3, 4, 5]
    expect(pageOf(items, 2, 2)).toEqual({ items: [3, 4], page: 2 })
    expect(pageOf(items, 9, 2)).toEqual({ items: [5], page: 3 })
    expect(pageOf([], 4, 10)).toEqual({ items: [], page: 1 })
  })
})
