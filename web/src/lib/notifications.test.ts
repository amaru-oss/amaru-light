import { expect, it } from 'vitest'
import type { Notification, NotificationPage } from './api/types'
import {
  announcement,
  badgeText,
  bellLabel,
  isUnread,
  notificationTarget,
  relatedProject,
  unreadCount,
} from './notifications'

const make = (id: number, rest: Partial<Notification> = {}): Notification => ({
  id,
  subject: `ticket:${id}:attention`,
  source: `event:${id}`,
  kind: 'blocked',
  severity: 'action_required',
  title: `me/app#${id} is blocked`,
  description: null,
  ticket_id: null,
  run_id: null,
  step_id: null,
  cron_job_id: null,
  repo: 'me/app',
  count: 1,
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  read_at: null,
  resolved_at: null,
  ...rest,
})
const READ = { read_at: '2026-01-02T00:00:00Z' }
const pageOf = (unread: number, ...notifications: Notification[]): NotificationPage => ({
  notifications,
  next_before: null,
  unread,
})

const existing = { repos: ['Me/App'], cronJobs: [3] }
const project = { owner: 'me', name: 'app' }

it.each([
  ['a ticket', { ticket_id: 4 }, { to: '/tickets/$id', params: { id: 4 } }],
  [
    'a run, step or intervention',
    { ticket_id: 4, run_id: 7, step_id: 2 },
    { to: '/projects/$owner/$name/runs/$runId', params: { ...project, runId: 7 } },
  ],
  ['a cron job', { cron_job_id: 3 }, { to: '/cron/$id', params: { id: 3 } }],
  ['a sign-in', { kind: 'sign_in', ticket_id: 4 }, { to: '/agents/accounts' }],
  ['only a project', {}, { to: '/projects/$owner/$name', params: project }],
  [
    'a kind of a newer daemon',
    { kind: 'new', ticket_id: 4 },
    { to: '/tickets/$id', params: { id: 4 } },
  ],
])('opens %s', (_what, rest, target) => {
  expect(notificationTarget(make(1, rest), existing)).toEqual(target)
  // Before the projects and jobs are loaded, too.
  expect(notificationTarget(make(1, rest), {})).toEqual(target)
})

it('opens the ticket when the project is gone, and else nothing', () => {
  const none = { repos: [], cronJobs: [] }
  const ticket = { to: '/tickets/$id', params: { id: 4 } }
  expect(notificationTarget(make(1, { ticket_id: 4, run_id: 7 }), none)).toEqual(ticket)
  expect(notificationTarget(make(1), none)).toBeNull()
  expect(notificationTarget(make(1, { repo: null }), existing)).toBeNull()
  expect(notificationTarget(make(1, { cron_job_id: 3 }), none)).toBeNull()
})

it('names the project unless the title does', () => {
  expect(relatedProject(make(1))).toBeNull()
  expect(relatedProject(make(1, { title: 'APP-7 is blocked' }))).toBe('me/app')
  expect(relatedProject(make(1, { title: 'Agent x is not signed in', kind: 'sign_in' }))).toBeNull()
})

it('counts one as read at once, wherever it is in the list', () => {
  const page = pageOf(30, make(9), make(8, READ))
  expect(unreadCount(page, [])).toBe(30)
  expect(unreadCount(page, [{ id: 9 }])).toBe(29)
  // Older than the newest ones.
  expect(unreadCount(page, [{ id: 2 }, { id: 9 }])).toBe(28)
  // The daemon counted it already.
  expect(unreadCount(page, [{ id: 8 }])).toBe(30)
  expect(unreadCount(undefined, [{ id: 8 }])).toBe(0)
})

it('keeps what arrives while all are marked as read unread', () => {
  const reads = [{ upTo: 9 }]
  expect(unreadCount(pageOf(30, make(9), make(8)), reads)).toBe(0)
  const later = pageOf(31, make(10), make(9), make(8))
  expect(unreadCount(later, reads)).toBe(1)
  expect(later.notifications.map((n) => isUnread(n, reads))).toEqual([true, false, false])
})

it('caps the badge, and names the whole count', () => {
  expect([1, 99, 100].map(badgeText)).toEqual(['1', '99', '99+'])
  expect([0, 3, 120].map(bellLabel)).toEqual([
    'Notifications',
    'Notifications, 3 unread',
    'Notifications, 120 unread',
  ])
})

it('announces only new alerts that wait for someone', () => {
  const quiet = [
    make(9, { severity: 'error' }),
    make(8, READ),
    make(7, { resolved_at: '2026-01-02T00:00:00Z' }),
  ]
  expect(announcement(quiet, 5)).toBeNull()
  expect(announcement([make(6), ...quiet], 5)).toBe('Action required: me/app#6 is blocked')
  expect(announcement([make(6)], 6)).toBeNull()
  expect(announcement([make(7), make(6)], 5)).toBe('2 new notifications require action')
})
