// What each change notice of the daemon (`Notice` in src/changes.rs) means
// for the page: which of its queries to ask again.

import type { Query, QueryClient, QueryKey } from '@tanstack/react-query'
import { configKeys } from './config-queries'
import { keys } from './queries'
import type { TicketEvents } from './types'
import { wfKeys } from './workflow-queries'

export type Notice =
  | { kind: 'ticket'; id: number }
  | { kind: 'events'; ticket: number; last: number; run?: number; step?: number }
  | { kind: 'run'; id: number; ticket: number }
  | { kind: 'step'; run: number; step: number; ticket: number }
  | { kind: 'costs'; ticket?: number }
  | { kind: 'cron'; id?: number }
  | { kind: 'config'; what: string }
  | { kind: 'sign_in'; account: string }
  | { kind: 'install'; runtime: string }
  | { kind: 'worktrees' }
  | { kind: 'resync' }

/** The queries of a key, and of the longer keys it starts unless `exact`. */
export interface Stale {
  queryKey: QueryKey
  exact?: boolean
}

const only = (queryKey: QueryKey): Stale => ({ queryKey, exact: true })
const under = (queryKey: QueryKey): Stale => ({ queryKey })

const runLists = (ticket: number) => [
  under(wfKeys.activeRuns),
  under(wfKeys.workflowRuns),
  only(wfKeys.ticketRuns(ticket)),
]

/** Everything set on the page; what the page shows of a ticket names its
 *  agent and links, which come from the settings. */
const SETTINGS: Stale[] = [
  keys.info,
  keys.runtimes,
  keys.accounts,
  keys.roles,
  keys.resources,
  keys.profiles,
  keys.mcpServers,
  keys.mcpCatalog,
  configKeys.policy,
  configKeys.secrets,
  keys.tickets,
]
  .map(under)
  // Not the checks under it, which run tools.
  .concat(only(configKeys.setup))

/** What to ask again after a notice; a `resync` is about every query. */
export function staleAfter(notice: Notice): Stale[] {
  switch (notice.kind) {
    case 'ticket':
      return [
        only(keys.ticket(notice.id)),
        only(keys.pending(notice.id)),
        under(keys.ticketPages),
        under(keys.ticketCountsAll),
        // Whether a worktree is still needed depends on its ticket.
        only(keys.worktreeList),
      ]
    case 'events':
      return [
        only(keys.events(notice.ticket)),
        under(keys.projects),
        ...(notice.run !== undefined && notice.step !== undefined
          ? [only(wfKeys.step(notice.run, notice.step))]
          : []),
      ]
    case 'run':
      return [
        under(wfKeys.run(notice.id)),
        ...runLists(notice.ticket),
        // Whether the ticket waits for an answer on the page.
        only(keys.ticket(notice.ticket)),
      ]
    case 'step':
      return [under(wfKeys.run(notice.run)), ...runLists(notice.ticket)]
    case 'costs':
      return [
        under(keys.costsOverviews),
        ...(notice.ticket === undefined ? [] : [only(keys.ticketCosts(notice.ticket))]),
      ]
    case 'cron':
      return [
        under(keys.cronJobs),
        under(notice.id === undefined ? keys.cronLogsAll : keys.cronLogs(notice.id)),
      ]
    case 'config':
      return notice.what === 'workflows' ? [under(wfKeys.all)] : SETTINGS
    case 'sign_in':
      return [only(keys.login(notice.account))]
    case 'install':
      return [only(keys.install(notice.runtime))]
    case 'worktrees':
      return [only(keys.worktreeList)]
    case 'resync':
      return [under([])]
    default:
      // A newer daemon's: the page is loaded again after an upgrade.
      return []
  }
}

/** Queries that only run when asked: they run tools or walk the disk. */
const onDemand = (query: Query) => query.meta?.onDemand === true

/** Ask again for all the page shows, while no notices come. The runtimes are
 *  left out: each answer runs every agent CLI to know its version. */
export function pollAll(client: QueryClient) {
  void client.invalidateQueries({
    predicate: (query) => !onDemand(query) && query.queryKey[0] !== keys.runtimes[0],
  })
}

/** Notices often come together: a saved ticket, its event and its run. */
const TOGETHER_MS = 100
/** A working agent writes several events a second: ask at most this often. */
const APART_MS = 500

/**
 * Collects notices and marks the queries they are about as stale, so that
 * the ones on screen load again and the others do when they are next shown.
 * A query that is loading is left until it is done: its answer may be older
 * than the change, and stopping it each time would keep a slow one from ever
 * getting an answer.
 */
export function refresher(client: QueryClient) {
  const stale = new Map<string, Stale>()
  let timer: ReturnType<typeof setTimeout> | undefined
  let flushed = 0

  const later = () => {
    timer ??= setTimeout(flush, Math.max(TOGETHER_MS, flushed + APART_MS - Date.now()))
  }

  function flush() {
    timer = undefined
    flushed = Date.now()
    const all = [...stale.values()]
    stale.clear()
    const ready = new Map<string, Query>()
    for (const query of all.flatMap((filter) => client.getQueryCache().findAll(filter))) {
      if (onDemand(query)) continue
      if (query.state.fetchStatus === 'fetching') {
        stale.set(query.queryHash, only(query.queryKey))
      } else {
        ready.set(query.queryHash, query)
      }
    }
    for (const query of ready.values()) void client.invalidateQueries(only(query.queryKey))
    if (stale.size) later()
  }

  return {
    add(notice: Notice) {
      for (const filter of staleAfter(notice)) {
        if (!isLoaded(client, notice, filter)) stale.set(JSON.stringify(filter), filter)
      }
      later()
    },
    stop() {
      clearTimeout(timer)
      timer = undefined
      stale.clear()
    },
  }
}

/** Whether `filter` is the event log a notice is about, and the page has it
 *  up to the notice's `last` already. */
function isLoaded(client: QueryClient, notice: Notice, filter: Stale): boolean {
  if (notice.kind !== 'events' || filter.queryKey[2] !== keys.events(notice.ticket)[2]) return false
  const newest = client.getQueryData<TicketEvents>(filter.queryKey)?.events.at(-1)
  return newest !== undefined && newest.id >= notice.last
}
