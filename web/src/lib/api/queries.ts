// Every API call the page makes, as TanStack Query options and mutations.

import {
  infiniteQueryOptions,
  keepPreviousData,
  queryOptions,
  useMutation,
  useQueryClient,
  type QueryClient,
} from '@tanstack/react-query'
import { api } from './client'
import type {
  AgentCard,
  Claimed,
  Cleaned,
  DefaultAgentResult,
  Info,
  LoginStatus,
  LoginView,
  Pending,
  ProjectEvents,
  Ticket,
  TicketCounts,
  TicketPage,
  TicketEvent,
  Worktrees,
} from './types'

/** How often the pages ask again, as the old page did. */
export const POLL = {
  list: 5_000,
  ticket: 3_000,
  stream: 1_500,
} as const

export const keys = {
  info: ['info'] as const,
  tickets: ['tickets'] as const,
  ticketPage: (params: string) => ['tickets', 'page', params] as const,
  ticketCounts: (repo: string | undefined) => ['tickets', 'counts', repo ?? ''] as const,
  projectEvents: (repo: string) => ['projects', repo, 'events'] as const,
  ticket: (id: number) => ['tickets', id] as const,
  events: (id: number) => ['tickets', id, 'events'] as const,
  pending: (id: number) => ['tickets', id, 'pending'] as const,
  agents: ['agents'] as const,
  agentStatus: (name: string) => ['agents', name, 'status'] as const,
  login: (name: string) => ['agents', name, 'login'] as const,
  install: (name: string) => ['agents', name, 'install'] as const,
  worktrees: ['worktrees'] as const,
}

const agentPath = (name: string) => `/api/agents/${encodeURIComponent(name)}`

export const infoQuery = queryOptions({
  queryKey: keys.info,
  queryFn: () => api.get<Info>('/api/info'),
  refetchInterval: POLL.list,
})

/** One page of tickets; `params` from `ticketParams`. The old page stays up while the next loads. */
export const ticketPageQuery = (params: string) =>
  queryOptions({
    queryKey: keys.ticketPage(params),
    queryFn: () => api.get<TicketPage>(`/api/tickets?${params}`),
    refetchInterval: POLL.list,
    placeholderData: keepPreviousData,
  })

/** Every ticket by state, and the unfinished ones by agent; of one project or of all. */
export const ticketCountsQuery = (repo?: string) =>
  queryOptions({
    queryKey: keys.ticketCounts(repo),
    queryFn: () =>
      api.get<TicketCounts>(
        repo ? `/api/tickets/counts?repo=${encodeURIComponent(repo)}` : '/api/tickets/counts',
      ),
    refetchInterval: POLL.list,
  })

const EVENTS_PER_PAGE = 30

/** A project's activity, newest first; each next page is older. */
export const projectEventsQuery = (repo: string) =>
  infiniteQueryOptions({
    queryKey: keys.projectEvents(repo),
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ repo, limit: String(EVENTS_PER_PAGE) })
      if (pageParam !== null) params.set('before', String(pageParam))
      return api.get<ProjectEvents>(`/api/projects/events?${params}`)
    },
    initialPageParam: null as number | null,
    getNextPageParam: (last) => last.next_before,
    refetchInterval: POLL.list,
  })

export const ticketQuery = (id: number) =>
  queryOptions({
    queryKey: keys.ticket(id),
    queryFn: () => api.get<Ticket>(`/api/tickets/${id}`),
    refetchInterval: POLL.ticket,
  })

export const pendingQuery = (id: number) =>
  queryOptions({
    queryKey: keys.pending(id),
    queryFn: () => api.get<Pending>(`/api/tickets/${id}/pending`),
    refetchInterval: POLL.ticket,
  })

/**
 * The ticket's event log. Each fetch asks only for events after the last one
 * held, so a long timeline is downloaded once.
 */
export const eventsQuery = (client: QueryClient, id: number) =>
  queryOptions({
    queryKey: keys.events(id),
    queryFn: async () => {
      let all = client.getQueryData<TicketEvent[]>(keys.events(id)) ?? []
      // The daemon returns at most 1000 events a request.
      for (;;) {
        const after = all.at(-1)?.id ?? 0
        const fresh = await api.get<TicketEvent[]>(`/api/tickets/${id}/events?after=${after}`)
        if (!fresh.length) return all
        all = [...all, ...fresh]
        if (fresh.length < 1000) return all
      }
    },
    refetchInterval: POLL.ticket,
  })

export const agentsQuery = queryOptions({
  queryKey: keys.agents,
  queryFn: () => api.get<AgentCard[]>('/api/agents'),
})

export const agentStatusQuery = (name: string, installed: boolean) =>
  queryOptions({
    queryKey: keys.agentStatus(name),
    queryFn: () => api.get<LoginStatus>(`${agentPath(name)}/status`),
    enabled: installed,
    staleTime: Infinity,
  })

const streamQuery = (key: readonly string[], path: string, initial: LoginView | null) =>
  queryOptions({
    queryKey: key,
    queryFn: () => api.get<LoginView | null>(path),
    initialData: initial,
    refetchInterval: (query) => (query.state.data?.running ? POLL.stream : false),
  })

export const loginQuery = (name: string, initial: LoginView | null) =>
  streamQuery(keys.login(name), `${agentPath(name)}/login`, initial)

export const installQuery = (name: string, initial: LoginView | null) =>
  streamQuery(keys.install(name), `${agentPath(name)}/install`, initial)

export const worktreesQuery = queryOptions({
  queryKey: keys.worktrees,
  queryFn: () => api.get<Worktrees>('/api/worktrees'),
  // Measuring walks every file: only on demand.
  staleTime: Infinity,
})

// ---------- mutations ----------

export function useClaim() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { issue: string; analyze: boolean; agent: string }) =>
      api.post<Claimed>('/api/tickets', body),
    onSuccess: () => client.invalidateQueries({ queryKey: keys.tickets }),
  })
}

export type TicketAction = 'unblock' | 'publish' | 'skip-checks' | 'cancel'

/** Refresh everything a change to one ticket shows up in. */
function refreshTicket(client: QueryClient, ticket: Ticket) {
  client.setQueryData(keys.ticket(ticket.id), ticket)
  void client.invalidateQueries({ queryKey: keys.ticket(ticket.id) })
  void client.invalidateQueries({ queryKey: ['tickets', 'page'] })
  void client.invalidateQueries({ queryKey: ['tickets', 'counts'] })
  void client.invalidateQueries({ queryKey: ['projects'] })
}

export function useTicketAction(id: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (action: TicketAction) => api.post<Ticket>(`/api/tickets/${id}/${action}`),
    onSuccess: (ticket) => refreshTicket(client, ticket),
  })
}

export function useGuide(id: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (text: string) => api.post<Ticket>(`/api/tickets/${id}/guide`, { text }),
    onSuccess: (ticket) => refreshTicket(client, ticket),
  })
}

export function useChooseAgent(id: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (agent: string) => api.post<Ticket>(`/api/tickets/${id}/agent`, { agent }),
    onSuccess: (ticket) => refreshTicket(client, ticket),
  })
}

export function useDefaultAgent() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { repo: string; agent: string }) =>
      api.post<DefaultAgentResult>('/api/projects/agent', body),
    onSuccess: () => client.invalidateQueries({ queryKey: keys.info }),
  })
}

export function useLogin(name: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ path, body }: { path: '' | '/input' | '/cancel'; body?: unknown }) =>
      api.post<LoginView>(`${agentPath(name)}/login${path}`, body),
    onSuccess: (view) => client.setQueryData(keys.login(name), view),
  })
}

export function useInstall(name: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (path: '' | '/cancel') => api.post<LoginView>(`${agentPath(name)}/install${path}`),
    onSuccess: (view) => client.setQueryData(keys.install(name), view),
  })
}

export function useClean() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (blocked: boolean) => api.post<Cleaned>('/api/worktrees/clean', { blocked }),
    onSettled: () => client.invalidateQueries({ queryKey: keys.worktrees }),
  })
}
