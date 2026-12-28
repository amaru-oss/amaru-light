import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ChevronDown, Workflow as WorkflowIcon } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { runQuery, ticketRunsQuery } from '@/lib/api/workflow-queries'
import type { Intervention, Run } from '@/lib/api/workflow-types'
import { plural, relative, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { isActiveRun, latestSteps, RUN_LABEL } from '@/lib/workflows'
import { InterventionForm } from './intervention-form'
import { RunStatusBadge } from './run-status'

const ASKS: Record<Intervention['kind'], string> = {
  approval: 'approval',
  input: 'input',
  question: 'question',
  unblock: 'blocked',
}

/** Where the run is now, as "Now at Approve plan · approval". */
function Now({ run }: { run: Run }) {
  const detail = useQuery(runQuery(run.id))
  if (!detail.data) return null
  const { graph, steps, interventions } = detail.data
  const names = new Map(graph.nodes.map((n) => [n.id, n.name]))
  const asks = new Map(
    interventions.filter((i) => i.status === 'open').map((i) => [i.node, ASKS[i.kind]]),
  )
  const going = [...latestSteps(steps).values()].filter(
    (s) => s.status === 'running' || s.status === 'waiting',
  )
  if (going.length === 0) return null
  const where = going.map(
    (s) => `${names.get(s.node) ?? s.node} · ${asks.get(s.node) ?? `attempt ${s.attempt}`}`,
  )
  return <span className="text-body-sm text-muted-foreground">Now at {where.join(', ')}</span>
}

/** The run's open requests, answered in place. */
function Waiting({ run }: { run: Run }) {
  const detail = useQuery(runQuery(run.id))
  if (!detail.data) return null
  const { graph, interventions } = detail.data
  const names = new Map(graph.nodes.map((n) => [n.id, n.name]))
  const open = interventions.filter((i) => i.status === 'open')
  if (open.length === 0) return null
  return (
    <section aria-label="Waiting for you" className="flex flex-col gap-2">
      <h3 className="text-caption font-semibold tracking-wide text-muted-foreground uppercase">
        Waiting for you
      </h3>
      {open.map((i) => (
        <InterventionForm key={i.id} request={i} name={names.get(i.node)} />
      ))}
    </section>
  )
}

/** The ticket's earlier runs, newest first, each opening its monitor. */
function Earlier({ ticket, runs }: { ticket: number; runs: Run[] }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger className="ml-auto flex items-center gap-1 text-label text-primary hover:underline">
        {plural(runs.length, 'earlier run', 'earlier runs')}
        <ChevronDown className="size-3.5" aria-hidden="true" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {runs.map((r) => (
          <DropdownMenuItem key={r.id} asChild>
            <Link to="/tickets/$id/runs/$runId" params={{ id: ticket, runId: r.id }}>
              Run #{r.id} · {r.workflow_name} v{r.version} · {RUN_LABEL[r.status].toLowerCase()}
            </Link>
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The workflow run a ticket is on: its status, its step and what it asks of you. Hidden for a
 * ticket that never ran a workflow. */
export function TicketRunCard({ ticket, waits }: { ticket: number; waits: boolean }) {
  const zone = useTimeZone()
  const runs = useQuery(ticketRunsQuery(ticket))
  const [run, ...earlier] = runs.data ?? []
  if (!run) return null
  const live = isActiveRun(run.status)
  return (
    <Card>
      <CardHeader className="flex-row flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <CardTitle>Workflow run</CardTitle>
          <CardDescription>
            {run.workflow_name} v{run.version} · started{' '}
            <span title={stamp(run.started_at, zone)}>{relative(run.started_at)}</span>
          </CardDescription>
        </div>
        <Button size="sm" asChild>
          <Link to="/tickets/$id/runs/$runId" params={{ id: ticket, runId: run.id }}>
            <WorkflowIcon />
            Open run
          </Link>
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <RunStatusBadge status={run.status} waits={waits} />
          {live ? <Now run={run} /> : null}
          {earlier.length ? <Earlier ticket={ticket} runs={earlier} /> : null}
        </div>
        {run.error ? <p className="text-body-sm text-destructive">{run.error}</p> : null}
        {live ? <Waiting run={run} /> : null}
      </CardContent>
    </Card>
  )
}
