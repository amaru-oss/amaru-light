// The notification center: what each notification opens, what a pending read
// changes, and what is said to screen reader users.

import type { Notification, NotificationFilter, NotificationPage } from './api/types'
import { plural } from './format'

export const NOTIFICATION_FILTERS: {
  value: NotificationFilter
  label: string
  /** Shown when the filter has nothing. */
  empty: string
}[] = [
  { value: 'all', label: 'All', empty: 'No notifications yet' },
  { value: 'action_required', label: 'Action required', empty: 'Nothing waits for you' },
  { value: 'errors', label: 'Errors', empty: 'No errors' },
  { value: 'activity', label: 'Activity', empty: 'No activity yet' },
]

/** One notification, or every one up to the newest the user saw. */
export type Read = { id: number } | { upTo: number }

const covers = (read: Read, id: number) => ('id' in read ? read.id === id : id <= read.upTo)

/** Whether a notification is unread once `reads` are done. */
export function isUnread(n: Notification, reads: Read[]): boolean {
  return !n.read_at && !reads.some((read) => covers(read, n.id))
}

/** The unread count once `reads` are done. `page` has the newest notifications. */
export function unreadCount(page: NotificationPage | undefined, reads: Read[]): number {
  if (!page) return 0
  // Only what came after "mark all" was sent is still unread.
  if (reads.some((read) => 'upTo' in read)) {
    return page.notifications.filter((n) => isUnread(n, reads)).length
  }
  const ids = new Set(reads.flatMap((read) => ('id' in read ? [read.id] : [])))
  for (const n of page.notifications) if (n.read_at) ids.delete(n.id)
  return Math.max(0, page.unread - ids.size)
}

export function badgeText(unread: number): string {
  return unread > 99 ? '99+' : String(unread)
}

export function bellLabel(unread: number): string {
  return unread ? `Notifications, ${unread} unread` : 'Notifications'
}

export type NotificationTarget =
  | { to: '/tickets/$id'; params: { id: number } }
  | {
      to: '/projects/$owner/$name/runs/$runId'
      params: { owner: string; name: string; runId: number }
    }
  | { to: '/cron/$id'; params: { id: number } }
  | { to: '/agents/accounts' }
  | { to: '/projects/$owner/$name'; params: { owner: string; name: string } }

/** What there still is to open; a list that is not loaded rules nothing out. */
export interface Existing {
  repos?: string[]
  cronJobs?: number[]
}

/** The page a notification opens, or null when what it is about is gone. */
export function notificationTarget(n: Notification, existing: Existing): NotificationTarget | null {
  // It names the ticket that found the agent signed out, but is about the agent.
  if (n.kind === 'sign_in') return { to: '/agents/accounts' }
  if (n.cron_job_id !== null) {
    const gone = existing.cronJobs && !existing.cronJobs.includes(n.cron_job_id)
    return gone ? null : { to: '/cron/$id', params: { id: n.cron_job_id } }
  }
  const project = projectOf(n.repo, existing.repos)
  if (n.run_id !== null && project) {
    return { to: '/projects/$owner/$name/runs/$runId', params: { ...project, runId: n.run_id } }
  }
  if (n.ticket_id !== null) return { to: '/tickets/$id', params: { id: n.ticket_id } }
  return project && { to: '/projects/$owner/$name', params: project }
}

function projectOf(repo: string | null, repos: string[] | undefined) {
  const [owner, name] = repo?.split('/') ?? []
  if (!repo || !owner || !name) return null
  if (repos && !repos.some((r) => r.toLowerCase() === repo.toLowerCase())) return null
  return { owner, name }
}

/** The project to name under a notification, unless its title does already. */
export function relatedProject(n: Notification): string | null {
  if (!n.repo || n.kind === 'sign_in') return null
  return n.title.toLowerCase().includes(n.repo.toLowerCase()) ? null : n.repo
}

/** The words an alert is announced with: a rewrite under the same id changes them. */
const wordsOf = (n: Notification) => `${n.title}\n${n.description ?? ''}`

/** What screen reader users were told, by notification id, in the words it had then. */
export type Heard = ReadonlyMap<number, string>

/** `before`, plus the words of every notification in `notifications` as they are now. */
export function withHeard(before: Heard, notifications: Notification[]): Heard {
  const next = new Map(before)
  for (const n of notifications) next.set(n.id, wordsOf(n))
  return next
}

/** What to say about the action-required ones that wait for someone and were not
 *  heard in their present words, if any. */
export function announcement(notifications: Notification[], heard: Heard): string | null {
  // An id not heard before is new only when it is above every id heard: an older
  // alert that moves up into the newest page was already waiting, not news.
  const newest = Math.max(0, ...heard.keys())
  const alerts = notifications.filter(
    (n) =>
      n.severity === 'action_required' &&
      !n.resolved_at &&
      !n.read_at &&
      (heard.has(n.id) ? heard.get(n.id) !== wordsOf(n) : n.id > newest),
  )
  const [first] = alerts
  if (!first) return null
  return alerts.length === 1
    ? `Action required: ${first.title}`
    : plural(alerts.length, 'new notification requires', 'new notifications require') + ' action'
}

/** One page of notifications against what was heard before it: what to say now, if
 *  anything, and the record after. `heard` is null on the first load, and what was
 *  there then is not news. */
export function hear(
  notifications: Notification[],
  heard: Heard | null,
): { said: string | null; heard: Heard } {
  const said = heard === null ? null : announcement(notifications, heard)
  return { said, heard: withHeard(heard ?? new Map(), notifications) }
}
