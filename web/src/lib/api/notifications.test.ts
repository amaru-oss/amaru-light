import {
  InfiniteQueryObserver,
  MutationObserver,
  QueryClient,
  QueryObserver,
} from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { NOTIFICATION_FILTERS, unreadCount, type Read } from '@/lib/notifications'
import {
  keys,
  newestNotificationsQuery,
  notificationsQuery,
  readNotificationsMutation,
} from './queries'
import type { NotificationPage } from './types'

let client: QueryClient
let asked: { path: string; body: unknown }[]
let answer: (path: string, method: string) => Promise<Response>
const onError = vi.fn()
const stops: (() => void)[] = []

beforeEach(() => {
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  asked = []
  onError.mockReset()
  vi.stubGlobal('fetch', (path: string, init: RequestInit) => {
    asked.push({ path, body: init.body ? JSON.parse(String(init.body)) : undefined })
    return answer(path, init.method ?? 'GET')
  })
})

afterEach(() => {
  for (const stop of stops.splice(0)) stop()
  client.clear()
  vi.unstubAllGlobals()
})

/** An answer the test gives when it wants to. */
function deferred() {
  let resolve: (response: Response) => void = () => {}
  const promise = new Promise<Response>((done) => (resolve = done))
  return { promise, resolve }
}

/** The count the bell shows, with the reads under way. */
function shown() {
  const pending = client.getMutationCache().findAll({
    mutationKey: keys.readNotifications,
    status: 'pending',
  })
  const reads = pending.map((m) => m.state.variables as Read)
  return unreadCount(client.getQueryData<NotificationPage>(keys.newestNotifications), reads)
}

/** Show the bell for a daemon with `unread` unread notifications, whose
 *  answer to a change is `change`. */
async function bell(state: { unread: number }, change: Promise<Response>) {
  answer = async (_path, method) =>
    method === 'POST'
      ? change
      : Response.json({ notifications: [], next_before: null, unread: state.unread })
  stops.push(new QueryObserver(client, newestNotificationsQuery).subscribe(() => {}))
  await vi.waitFor(() => expect(shown()).toBe(state.unread))
}

const read = (what: Read) =>
  new MutationObserver(client, readNotificationsMutation(client, onError)).mutate(what)

it('asks the daemon for each filter, and then for older ones', async () => {
  answer = async () => Response.json({ notifications: [], next_before: 5, unread: 0 })
  for (const { value } of NOTIFICATION_FILTERS) {
    // oxlint-disable-next-line no-await-in-loop -- one filter is shown at a time
    await client.fetchInfiniteQuery(notificationsQuery(value))
  }
  expect(asked.map((a) => a.path)).toEqual([
    '/api/notifications?filter=all&limit=30',
    '/api/notifications?filter=action_required&limit=30',
    '/api/notifications?filter=errors&limit=30',
    '/api/notifications?filter=activity&limit=30',
  ])
  await new InfiniteQueryObserver(client, notificationsQuery('errors')).fetchNextPage()
  expect(asked.at(-1)?.path).toBe('/api/notifications?filter=errors&limit=30&before=5')
})

it('shows a read at once, and until the daemon’s count is loaded', async () => {
  const daemon = { unread: 3 }
  const change = deferred()
  await bell(daemon, change.promise)
  const counts: number[] = []
  const done = read({ id: 7 })
  await vi.waitFor(() => expect(shown()).toBe(2))
  stops.push(client.getQueryCache().subscribe(() => counts.push(shown())))
  daemon.unread = 2
  change.resolve(Response.json({}))
  await done
  expect(asked.some((a) => a.path === '/api/notifications/7/read')).toBe(true)
  expect(shown()).toBe(2)
  // It never went back up on the way.
  expect(Math.max(...counts)).toBe(2)
  expect(onError).not.toHaveBeenCalled()
})

it('goes back and says so when the daemon refuses', async () => {
  const change = deferred()
  await bell({ unread: 3 }, change.promise)
  const done = read({ upTo: 9 })
  await vi.waitFor(() => expect(shown()).toBe(0))
  change.resolve(Response.json({ error: 'disk full' }, { status: 500 }))
  await expect(done).rejects.toThrow('disk full')
  expect(asked.at(-1)).toEqual({ path: '/api/notifications/read', body: { up_to: 9 } })
  expect(shown()).toBe(3)
  expect(onError).toHaveBeenCalledOnce()
})
