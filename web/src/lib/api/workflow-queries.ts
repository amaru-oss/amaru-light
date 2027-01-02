// The workflow API as TanStack Query options and mutations.

import {
  keepPreviousData,
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from '@tanstack/react-query'
import { api } from './client'
import { ON_DEMAND } from './queries'
import type {
  DispatchRule,
  Graph,
  Intervention,
  Issue,
  Mapping,
  Run,
  RunDetail,
  RunList,
  StepDetail,
  Workflow,
  WorkflowDetail,
  WorkflowVersion,
} from './workflow-types'

const enc = encodeURIComponent

export const wfKeys = {
  all: ['workflows'] as const,
  list: (repo: string) => ['workflows', 'list', repo] as const,
  workflow: (id: string) => ['workflows', id] as const,
  mappings: (repo: string) => ['workflows', 'mappings', repo] as const,
  dispatchRules: (repo: string) => ['workflows', 'dispatch-rules', repo] as const,
  runs: ['runs'] as const,
  activeRuns: ['runs', 'active'] as const,
  workflowRuns: ['runs', 'workflow'] as const,
  ticketRuns: (ticket: number) => ['runs', 'ticket', ticket] as const,
  run: (id: number) => ['runs', id] as const,
  step: (run: number, step: number) => ['runs', run, 'steps', step] as const,
}

export const workflowsQuery = (repo: string) =>
  queryOptions({
    queryKey: wfKeys.list(repo),
    queryFn: () => api.get<Workflow[]>(`/api/workflows?repo=${enc(repo)}`),
  })

export const workflowQuery = (id: string) =>
  queryOptions({
    queryKey: wfKeys.workflow(id),
    queryFn: () => api.get<WorkflowDetail>(`/api/workflows/${enc(id)}`),
  })

export const mappingsQuery = (repo: string) =>
  queryOptions({
    queryKey: wfKeys.mappings(repo),
    queryFn: () => api.get<Mapping[]>(`/api/projects/workflows?repo=${enc(repo)}`),
  })

/** A project's dispatch rules, in the order they are tried. */
export const dispatchRulesQuery = (repo: string) =>
  queryOptions({
    queryKey: wfKeys.dispatchRules(repo),
    queryFn: () => api.get<DispatchRule[]>(`/api/projects/dispatch-rules?repo=${enc(repo)}`),
  })

export const useDispatchRules = (repo: string) => useQuery(dispatchRulesQuery(repo))

/** A project's runs that are going, to count them by workflow. */
export const activeRunsQuery = (repo: string) =>
  queryOptions({
    queryKey: [...wfKeys.activeRuns, repo] as const,
    queryFn: () => api.get<RunList>(`/api/runs?repo=${enc(repo)}&active=true&limit=200`),
  })

export type RunFilter = 'active' | 'waiting' | 'finished' | 'all'

const RUN_FILTER: Record<RunFilter, string> = {
  active: '&active=true',
  waiting: '&waiting=true',
  finished: '&active=false',
  all: '',
}

export const RUNS_PAGE = 25

/** One workflow's runs in a project, newest first, a page at a time. */
export const workflowRunsQuery = (repo: string, workflow: string, filter: RunFilter, page = 1) =>
  queryOptions({
    queryKey: [...wfKeys.workflowRuns, repo, workflow, filter, page] as const,
    queryFn: () =>
      api.get<RunList>(
        `/api/runs?repo=${enc(repo)}&workflow=${enc(workflow)}${RUN_FILTER[filter]}` +
          `&limit=${RUNS_PAGE}&offset=${(page - 1) * RUNS_PAGE}`,
      ),
  })

/** A ticket's runs, newest first. */
export const ticketRunsQuery = (ticket: number) =>
  queryOptions({
    queryKey: wfKeys.ticketRuns(ticket),
    queryFn: () => api.get<Run[]>(`/api/tickets/${ticket}/runs`),
  })

export const runQuery = (id: number) =>
  queryOptions({
    queryKey: wfKeys.run(id),
    queryFn: () => api.get<RunDetail>(`/api/runs/${id}`),
  })

export const stepQuery = (run: number, step: number) =>
  queryOptions({
    queryKey: wfKeys.step(run, step),
    queryFn: () => api.get<StepDetail>(`/api/runs/${run}/steps/${step}`),
  })

/** The server's checks of a graph, as JSON without the positions. */
export const validateQuery = (graph: string) =>
  queryOptions({
    queryKey: ['workflows', 'validate', graph],
    queryFn: () =>
      api.post<{ valid: boolean; issues: Issue[] }>('/api/workflows/validate', {
        graph: JSON.parse(graph) as Graph,
      }),
    staleTime: Infinity,
    placeholderData: keepPreviousData,
    meta: ON_DEMAND,
  })

// ---------- mutations ----------

function refreshWorkflows(client: QueryClient) {
  void client.invalidateQueries({ queryKey: wfKeys.all })
}

function refreshRuns(client: QueryClient) {
  void client.invalidateQueries({ queryKey: wfKeys.runs })
  void client.invalidateQueries({ queryKey: ['interventions'] })
  void client.invalidateQueries({ queryKey: ['tickets'] })
}

export function useCreateWorkflow() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { name: string; description: string; repo: string; from?: string }) =>
      api.post<{ workflow: Workflow; version: WorkflowVersion }>('/api/workflows', body),
    onSuccess: () => refreshWorkflows(client),
  })
}

export function useRenameWorkflow(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { name: string; description: string }) =>
      api.patch<Workflow>(`/api/workflows/${enc(id)}`, body),
    onSuccess: () => refreshWorkflows(client),
  })
}

export function useArchiveWorkflow() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api.delete<{ archived: string }>(`/api/workflows/${enc(id)}`),
    onSuccess: () => refreshWorkflows(client),
  })
}

export function useSaveDraft(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { graph: Graph; note?: string }) =>
      api.put<WorkflowVersion>(`/api/workflows/${enc(id)}/draft`, body),
    onSuccess: () => refreshWorkflows(client),
  })
}

export function usePublish(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (version: number) =>
      api.post<WorkflowVersion>(`/api/workflows/${enc(id)}/versions/${version}/publish`),
    onSuccess: () => refreshWorkflows(client),
  })
}

export function useSetMappings(repo: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (mappings: Mapping[]) =>
      api.put<Mapping[]>('/api/projects/workflows', { repo, mappings }),
    onSuccess: (mappings) => {
      client.setQueryData(wfKeys.mappings(repo), mappings)
      refreshWorkflows(client)
    },
  })
}

/** Replace a project's dispatch rules with `rules`, in that order. */
export function useSaveDispatchRules(repo: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (rules: DispatchRule[]) =>
      api.put<DispatchRule[]>('/api/projects/dispatch-rules', { repo, rules }),
    onSuccess: (rules) => client.setQueryData(wfKeys.dispatchRules(repo), rules),
  })
}

export function useStartRun() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { issue: string; workflow: string; agent?: string }) =>
      api.post<Run>('/api/runs', body),
    onSuccess: () => refreshRuns(client),
  })
}

export function useCancelRun(id: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.post<Run>(`/api/runs/${id}/cancel`),
    onSuccess: () => refreshRuns(client),
  })
}

export function useRetryStep(run: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (step: number) => api.post<unknown>(`/api/runs/${run}/steps/${step}/retry`),
    onSuccess: () => refreshRuns(client),
  })
}

export function useAnswer() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, response }: { id: number; response: Record<string, unknown> }) =>
      api.post<Intervention>(`/api/interventions/${id}/answer`, response),
    onSuccess: () => refreshRuns(client),
  })
}
