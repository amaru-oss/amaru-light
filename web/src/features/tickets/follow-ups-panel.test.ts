import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'
import { keys } from '@/lib/api/queries'
import type { FollowUp, FollowUps } from '@/lib/api/types'
import { FollowUpsPanel } from './follow-ups-panel'

const note = (id: number, over: Partial<FollowUp> = {}): FollowUp => ({
  id,
  at: '2026-12-01T10:00:00Z',
  feedback: {
    id: `line-${id}`,
    kind: 'line_comment',
    author: 'ana',
    body: `Note ${id}`,
    path: null,
    line: null,
    url: `https://github.com/me/app/pull/9#r${id}`,
  },
  status: 'open',
  issue: null,
  issue_url: null,
  title: `Note ${id}`,
  answered: false,
  ...over,
})

function html(over: Partial<FollowUps>): string {
  const client = new QueryClient()
  const all: FollowUps = { follow_ups: [], issues_in: 'me/app', can_fix: true, ...over }
  client.setQueryData(keys.followUps(1), all)
  const panel = createElement(FollowUpsPanel, { id: 1 })
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, panel))
}

it('offers what a person can do with an open note', () => {
  const open = html({ follow_ups: [note(1)] })
  for (const text of ['Create issue', 'Fix in this pull request', 'Dismiss', 'pull/9#r1']) {
    expect(open).toContain(text)
  }
  const merged = html({ follow_ups: [note(1)], can_fix: false, issues_in: null })
  expect(merged).not.toContain('Fix in this')
  expect(merged).not.toContain('Create issue')
})

it('shows what became of the others, and no dismissed one', () => {
  const decided = html({
    follow_ups: [
      note(1, { status: 'issue', issue: 'me/app#12', issue_url: 'https://example.com/12' }),
      note(2, { status: 'fix' }),
      note(3, { status: 'fix', answered: true }),
      note(4, { status: 'dismissed' }),
    ],
  })
  expect(decided).toContain('me/app#12')
  expect(decided).toContain('fix requested')
  expect(decided).toContain('answered on the pull request')
  expect(decided).not.toContain('Note 4')
  expect(decided).not.toContain('Dismiss')
  expect(html({ follow_ups: [note(4, { status: 'dismissed' })] })).toBe('')
})
