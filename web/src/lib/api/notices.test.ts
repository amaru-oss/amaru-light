import { environmentManager, QueryClient, QueryObserver } from '@tanstack/react-query'
import type { QueryKey } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { pollAll, refresher, type Notice } from './notices'
import { configKeys } from './config-queries'
import { keys } from './queries'
import { wfKeys } from './workflow-queries'

const defaultIsServer = environmentManager.isServer()

let client: QueryClient
let refresh: ReturnType<typeof refresher>
let fetched: string[]
let stops: (() => void)[]

/** Show a query on the page; its loads go to `fetched` under `name`. */
function show(
  name: string,
  queryKey: QueryKey,
  load = () => Promise.resolve<unknown>({}),
  meta = {},
) {
  const queryFn = () => {
    fetched.push(name)
    return load()
  }
  const observer = new QueryObserver(client, { queryKey, queryFn, staleTime: Infinity, meta })
  stops.push(observer.subscribe(() => {}))
}

/** The queries that load again after `notices`. */
async function after(...notices: Notice[]) {
  await vi.advanceTimersByTimeAsync(1_000)
  fetched = []
  for (const notice of notices) refresh.add(notice)
  await vi.advanceTimersByTimeAsync(1_000)
  return fetched.toSorted()
}

beforeEach(() => {
  environmentManager.setIsServer(() => false)
  vi.useFakeTimers()
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  refresh = refresher(client)
  fetched = []
  stops = []
})

afterEach(() => {
  refresh.stop()
  for (const stop of stops) stop()
  client.clear()
  vi.useRealTimers()
  environmentManager.setIsServer(() => defaultIsServer)
})

/** What the page of ticket 4 with run 7 shows, and the lists beside it. */
function ticketPage() {
  show('ticket', keys.ticket(4))
  show('events', keys.events(4), () => Promise.resolve({ events: [{ id: 10 }], has_more: false }))
  show('pending', keys.pending(4))
  show('costs', keys.ticketCosts(4))
  show('runs', wfKeys.ticketRuns(4))
  show('run', wfKeys.run(7))
  show('counts', keys.ticketCounts(undefined))
  show('info', keys.info)
}

it('loads only what a notice is about', async () => {
  ticketPage()
  expect(await after({ kind: 'ticket', id: 4 })).toEqual(['counts', 'pending', 'ticket'])
  expect(await after({ kind: 'events', ticket: 4, last: 11 })).toEqual(['events'])
  expect(await after({ kind: 'run', id: 7, ticket: 4 })).toEqual(['run', 'runs', 'ticket'])
  expect(await after({ kind: 'step', run: 7, step: 3, ticket: 4 })).toEqual(['run', 'runs'])
  expect(await after({ kind: 'costs', ticket: 4 })).toEqual(['costs'])
  expect(await after({ kind: 'config', what: 'projects' })).toEqual([
    'counts',
    'events',
    'info',
    'pending',
    'ticket',
  ])
})

it('a working ticket leaves the page of another alone, but for the counts', async () => {
  ticketPage()
  const others: Notice[] = [
    { kind: 'ticket', id: 5 },
    { kind: 'events', ticket: 5, last: 12, run: 8, step: 9 },
    { kind: 'run', id: 8, ticket: 5 },
    { kind: 'step', run: 8, step: 9, ticket: 5 },
    { kind: 'costs', ticket: 5 },
    { kind: 'cron', id: 1 },
    { kind: 'worktrees' },
  ]
  expect(await after(...others)).toEqual(['counts'])
})

it('follows the lists, the open step, the jobs and the commands', async () => {
  show('page', keys.ticketPage('state=open'))
  show('activity', keys.projectEvents('me/app'))
  show('step', wfKeys.step(7, 3))
  show('other step', wfKeys.step(7, 4))
  show('active runs', [...wfKeys.activeRuns, 'me/app'])
  show('jobs', keys.cronJobs)
  show('logs', keys.cronLogs(1))
  show('worktrees', keys.worktreeList)
  show('overview', [...keys.costsOverviews, 'all', 'all'])
  show('login', keys.login('a1'))
  show('install', keys.install('codex'))
  show('workflow', wfKeys.workflow('w'))
  expect(await after({ kind: 'ticket', id: 9 })).toEqual(['page', 'worktrees'])
  const event: Notice = { kind: 'events', ticket: 9, last: 1, run: 7, step: 3 }
  expect(await after(event)).toEqual(['activity', 'step'])
  expect(await after({ kind: 'step', run: 1, step: 2, ticket: 9 })).toEqual(['active runs'])
  expect(await after({ kind: 'cron', id: 1 })).toEqual(['jobs', 'logs'])
  expect(await after({ kind: 'cron', id: 2 })).toEqual(['jobs'])
  expect(await after({ kind: 'cron' })).toEqual(['jobs', 'logs'])
  expect(await after({ kind: 'costs' })).toEqual(['overview'])
  expect(await after({ kind: 'sign_in', account: 'a1' })).toEqual(['login'])
  expect(await after({ kind: 'install', runtime: 'codex' })).toEqual(['install'])
  expect(await after({ kind: 'config', what: 'workflows' })).toEqual(['workflow'])
})

it('does not ask for events the page has', async () => {
  ticketPage()
  expect(await after({ kind: 'events', ticket: 4, last: 10 })).toEqual([])
})

it('a resync loads all that is shown once, but not what runs tools', async () => {
  ticketPage()
  show('checks', configKeys.checks, undefined, { onDemand: true })
  const all = ['costs', 'counts', 'events', 'info', 'pending', 'run', 'runs', 'ticket']
  expect(await after({ kind: 'resync' }, { kind: 'ticket', id: 4 })).toEqual(all)
  show('runtimes', keys.runtimes)
  await vi.advanceTimersByTimeAsync(0)
  fetched = []
  pollAll(client)
  await vi.advanceTimersByTimeAsync(0)
  expect(fetched.toSorted()).toEqual(all)
})

it('a stream of notices loads a query at most every 500 ms, and once at the end', async () => {
  show('ticket', keys.ticket(4))
  await vi.advanceTimersByTimeAsync(1_000)
  fetched = []
  for (let i = 0; i < 60; i += 1) {
    refresh.add({ kind: 'ticket', id: 4 })
    await vi.advanceTimersByTimeAsync(50)
  }
  expect(fetched.length).toBeGreaterThanOrEqual(4)
  expect(fetched.length).toBeLessThanOrEqual(7)
  const before = fetched.length
  refresh.add({ kind: 'ticket', id: 4 })
  await vi.advanceTimersByTimeAsync(1_000)
  expect(fetched.length).toBe(before + 1)
  await vi.advanceTimersByTimeAsync(60_000)
  expect(fetched.length).toBe(before + 1)
})

it('a query that was loading when the change came loads again after', async () => {
  let answer: ((value: unknown) => void) | undefined
  show('ticket', keys.ticket(4), () => new Promise((resolve) => (answer = resolve)))
  refresh.add({ kind: 'ticket', id: 4 })
  await vi.advanceTimersByTimeAsync(3_000)
  expect(fetched).toEqual(['ticket'])
  answer?.({ state: 'before the change' })
  await vi.advanceTimersByTimeAsync(1_000)
  expect(fetched).toEqual(['ticket', 'ticket'])
})
