import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ChevronRight, History, Play } from 'lucide-react'
import { useState } from 'react'
import { IssueTitle } from '@/components/app/issue-title'
import { EmptyState, ErrorState } from '@/components/app/page'
import { Pagination } from '@/components/app/pagination'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { useProject } from '@/features/projects/project-context'
import {
  RUNS_PAGE,
  workflowQuery,
  workflowRunsQuery,
  type RunFilter,
} from '@/lib/api/workflow-queries'
import type { Run } from '@/lib/api/workflow-types'
import { relative } from '@/lib/format'
import { cn } from '@/lib/utils'
import { EditorActions } from './editor-layout'
import { RunStatusBadge } from './run-status'
import { StartRunDialog } from './start-run-dialog'

const FILTERS: { value: RunFilter; label: string; empty: string }[] = [
  { value: 'active', label: 'Active', empty: 'No run is going' },
  { value: 'waiting', label: 'Waiting for you', empty: 'No run waits for you' },
  { value: 'finished', label: 'Finished', empty: 'No run has ended yet' },
  { value: 'all', label: 'All', empty: 'No run of this workflow yet' },
]

function Filters({
  id,
  filter,
  onPick,
}: {
  id: string
  filter: RunFilter
  onPick: (f: RunFilter) => void
}) {
  const { project } = useProject()
  const active = useQuery(workflowRunsQuery(project.repo, id, 'active')).data?.total
  const waiting = useQuery(workflowRunsQuery(project.repo, id, 'waiting')).data?.total
  const all = useQuery(workflowRunsQuery(project.repo, id, 'all')).data?.total
  const counts = { active, waiting, all }
  return (
    <fieldset className="flex flex-wrap items-center gap-1">
      <legend className="sr-only">Show runs</legend>
      {FILTERS.map((f) => {
        const n = f.value === 'finished' ? undefined : counts[f.value]
        return (
          <Button
            key={f.value}
            size="sm"
            variant={filter === f.value ? 'secondary' : 'ghost'}
            aria-pressed={filter === f.value}
            className={cn(filter === f.value && 'text-primary')}
            onClick={() => onPick(f.value)}
          >
            {f.label}
            {n === undefined ? null : ` · ${n}`}
          </Button>
        )
      })}
    </fieldset>
  )
}

function RunRow({ run }: { run: Run }) {
  const now = run.current ? `${run.current}${run.waiting ? ' · waiting' : ''}` : '—'
  return (
    <li>
      <Link
        to="/tickets/$id/runs/$runId"
        params={{ id: run.ticket_id, runId: run.id }}
        className="flex items-center gap-4 border-t border-border px-5 py-3 hover:bg-muted/50"
      >
        <span className="w-11 shrink-0 font-mono text-caption text-muted-foreground">
          #{run.id}
        </span>
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="truncate text-control">
            <IssueTitle title={run.title || `Ticket ${run.ticket_id}`} />
          </span>
          <span className="truncate font-mono text-caption text-muted-foreground">
            Ticket {run.ticket_id} · {run.repo}#{run.number}
          </span>
        </span>
        <span className="hidden w-10 shrink-0 text-body-sm text-muted-foreground md:block">
          v{run.version}
        </span>
        <span className="w-36 shrink-0">
          <RunStatusBadge status={run.status} waits={run.waits_for_slot !== null} />
        </span>
        <span className="hidden w-48 shrink-0 truncate font-mono text-caption text-muted-foreground md:block">
          {now}
        </span>
        <span className="hidden w-20 shrink-0 text-body-sm text-muted-foreground md:block">
          {relative(run.started_at)}
        </span>
        <span className="hidden w-20 shrink-0 text-body-sm text-muted-foreground md:block">
          {run.finished_at ? relative(run.finished_at) : '—'}
        </span>
        <ChevronRight className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      </Link>
    </li>
  )
}

/** Every run of one workflow in the project: the editor's Runs tab. */
export function WorkflowRunsPage({
  id,
  filter,
  page,
  onSearch,
}: {
  id: string
  filter: RunFilter
  page: number
  onSearch: (next: { runs?: RunFilter; page?: number }) => void
}) {
  const { project } = useProject()
  const [starting, setStarting] = useState(false)
  const flow = useQuery(workflowQuery(id)).data?.workflow
  const runs = useQuery({
    ...workflowRunsQuery(project.repo, id, filter, page),
    placeholderData: keepPreviousData,
  })
  const empty = FILTERS.find((f) => f.value === filter)?.empty ?? ''
  const pick = (next: RunFilter) => onSearch(next === 'active' ? {} : { runs: next })

  return (
    <div className="flex flex-col gap-4 overflow-y-auto px-8 py-6">
      <EditorActions>
        <Button size="sm" onClick={() => setStarting(true)}>
          <Play />
          Run on an issue
        </Button>
      </EditorActions>
      <Filters id={id} filter={filter} onPick={pick} />
      <Card className="gap-0 overflow-hidden pb-0">
        <CardHeader className="pb-3">
          <CardTitle>Runs of {flow?.name ?? id}</CardTitle>
          <CardDescription>
            Newest first, every version. A run belongs to its ticket: open one to watch it there.
          </CardDescription>
        </CardHeader>
        {runs.isError ? (
          <ErrorState error={runs.error} retry={() => void runs.refetch()} />
        ) : !runs.data ? (
          <div className="flex flex-col gap-2 p-5">
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
          </div>
        ) : runs.data.runs.length === 0 ? (
          <EmptyState icon={History} title={empty} />
        ) : (
          <>
            <ul>
              {runs.data.runs.map((r) => (
                <RunRow key={r.id} run={r} />
              ))}
            </ul>
            <Pagination
              page={page}
              perPage={RUNS_PAGE}
              total={runs.data.total}
              noun="runs"
              busy={runs.isFetching}
              onPage={(p) =>
                onSearch({ ...(filter === 'active' ? {} : { runs: filter }), page: p })
              }
            />
          </>
        )}
      </Card>
      {starting ? <StartRunDialog workflow={id} onOpenChange={setStarting} /> : null}
    </div>
  )
}
