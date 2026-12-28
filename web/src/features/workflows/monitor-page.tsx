import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { Ban, SearchX } from 'lucide-react'
import { useMemo } from 'react'
import { ReactFlowProvider } from '@xyflow/react'
import { IssueTitle } from '@/components/app/issue-title'
import { Markdown } from '@/components/app/markdown'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, ErrorState, PageHeader, errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { ApiError } from '@/lib/api/client'
import { runQuery, useCancelRun } from '@/lib/api/workflow-queries'
import type { Intervention, RunDetail, StepRun } from '@/lib/api/workflow-types'
import { elapsed, hm, plainTitle, relative, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { slotText } from '@/lib/tickets'
import { isActiveRun, latestSteps, toFlow } from '@/lib/workflows'
import { RunStatusBadge, StepStatusBadge } from './run-status'
import { StepDrawer, type StepTab } from './step-drawer'
import { WorkflowCanvas, styleEdges } from './workflow-canvas'

const ASKING: Record<Intervention['kind'], string> = {
  approval: 'an approval',
  input: 'input',
  question: 'an answer',
  unblock: 'you to unblock it',
}

/** Where the run is: what it waits for, or the steps it is on, and how far it got. */
function StatusStrip({
  detail,
  names,
  open,
  onOpen,
}: {
  detail: RunDetail
  names: Map<string, string>
  open: Intervention[]
  onOpen: (node: string) => void
}) {
  const zone = useTimeZone()
  const { run, graph, steps } = detail
  const latest = [...latestSteps(steps).values()]
  const done = latest.filter((s) => s.status === 'done').length
  const going = latest.filter((s) => s.status === 'running' || s.status === 'waiting')
  const name = (id: string) => names.get(id) ?? id
  const live = isActiveRun(run.status)
  const first = open[0]
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-lg border border-border bg-card px-4 py-2.5">
      <RunStatusBadge status={run.status} waits={run.waits_for_slot !== null} />
      <span className="min-w-0 flex-1 text-body-sm">
        {first ? (
          <>
            Waiting for {ASKING[first.kind]}:{' '}
            <button type="button" className="hover:underline" onClick={() => onOpen(first.node)}>
              {name(first.node)}
            </button>{' '}
            · since {hm(first.created_at, zone)}
          </>
        ) : run.waits_for_slot ? (
          `${slotText(run.waits_for_slot)} · ${done} of ${graph.nodes.length} steps done`
        ) : going.length ? (
          `Now: ${going.map((s) => name(s.node)).join(', ')} · ${done} of ${graph.nodes.length} steps done`
        ) : (
          `${done} of ${graph.nodes.length} steps done`
        )}
      </span>
      <span className="text-label text-muted-foreground" title={stamp(run.updated_at, zone)}>
        Updated {relative(run.updated_at)}
      </span>
      {live ? (
        <span className="flex items-center gap-1.5 text-label text-muted-foreground">
          <span className="size-2 rounded-full bg-success" aria-hidden="true" />
          Live
        </span>
      ) : null}
    </div>
  )
}

/** Every attempt of every step, in order; a row opens its step. */
function StepsCard({ steps, onOpen }: { steps: StepRun[]; onOpen: (node: string) => void }) {
  const zone = useTimeZone()
  if (steps.length === 0) return null
  return (
    <Card>
      <CardHeader>
        <CardTitle>Steps</CardTitle>
        <CardDescription>
          Every attempt, in order. Select one to see what the agent did.
        </CardDescription>
      </CardHeader>
      <ol className="flex flex-col">
        {steps.map((s) => (
          <li key={s.id} className="border-t border-border first:border-t-0">
            <button
              type="button"
              onClick={() => onOpen(s.node)}
              className="flex w-full flex-wrap items-center gap-3 px-5 py-2.5 text-left text-body-sm hover:bg-secondary"
            >
              <span className="w-32 truncate font-mono text-code text-muted-foreground">
                {s.node} #{s.attempt}
              </span>
              <StepStatusBadge state={s.status} />
              <span className="min-w-0 flex-1 truncate font-mono text-code">{s.agent ?? ''}</span>
              <span className="text-muted-foreground">{elapsed(s.started_at, s.finished_at)}</span>
              <span
                className="w-12 text-right text-muted-foreground"
                title={stamp(s.started_at, zone)}
              >
                {hm(s.started_at, zone)}
              </span>
            </button>
          </li>
        ))}
      </ol>
    </Card>
  )
}

/** Where the monitor is: the chosen step and its drawer tab, as the URL holds them. */
export interface MonitorView {
  node?: string
  tab?: StepTab
}

function Monitor({
  detail,
  view,
  onView,
}: {
  detail: RunDetail
  view: MonitorView
  onView: (view: MonitorView) => void
}) {
  const { node, tab } = view
  const onNode = (next: string | undefined) => onView({ node: next })
  const { run, graph, steps, interventions } = detail
  const flow = useMemo(() => toFlow(graph, [], steps), [graph, steps])
  const latest = useMemo(() => latestSteps(steps), [steps])
  const names = new Map(graph.nodes.map((n) => [n.id, n.name]))
  const open = interventions.filter((i) => i.status === 'open')
  const chosen = node ? graph.nodes.find((n) => n.id === node) : undefined

  return (
    <div className="flex flex-col gap-4">
      <StatusStrip detail={detail} names={names} open={open} onOpen={onNode} />
      <div className="relative h-[calc(100dvh-22rem)] min-h-[24rem] overflow-hidden rounded-xl border border-border">
        <ReactFlowProvider>
          <WorkflowCanvas
            label={`Run ${run.id} of ${run.workflow_name}`}
            nodes={flow.nodes.map((n) => ({ ...n, selected: n.id === node }))}
            edges={styleEdges(flow.edges, null)}
            editable={false}
            onNodeClick={onNode}
            onPaneClick={() => onNode(undefined)}
          />
        </ReactFlowProvider>
      </div>
      <StepsCard steps={steps} onOpen={onNode} />
      {chosen ? (
        <StepDrawer
          key={chosen.id}
          runId={run.id}
          node={chosen}
          step={latest.get(chosen.id)}
          open={open.find((i) => i.node === chosen.id)}
          chain={steps.filter(
            (s) =>
              s.outcome?.handover && (s.node === chosen.id || s.outcome.handover.to === chosen.id),
          )}
          names={names}
          tab={tab}
          onTab={(next) => onView({ node: chosen.id, tab: next })}
          onOpen={onNode}
          onClose={() => onNode(undefined)}
        />
      ) : null}
    </div>
  )
}

/** One run of a workflow on its ticket, live while it runs. */
export function MonitorPage({
  ticket,
  id,
  view,
  onView,
}: {
  ticket: number
  id: number
  view: MonitorView
  onView: (view: MonitorView) => void
}) {
  const zone = useTimeZone()
  const detail = useQuery(runQuery(id))
  const cancel = useCancelRun(id)
  const crumbs = [
    { label: 'Tickets', to: '/' },
    { label: `Ticket ${ticket}`, to: `/tickets/${ticket}` },
    { label: `Run #${id}` },
  ]

  if (detail.isError) {
    const missing = detail.error instanceof ApiError && detail.error.status === 404
    return (
      <>
        <PageHeader title={`Run ${id}`} crumbs={crumbs} />
        {missing ? (
          <EmptyState icon={SearchX} title={`There is no run ${id}`} />
        ) : (
          <ErrorState error={detail.error} retry={() => void detail.refetch()} />
        )}
      </>
    )
  }
  if (!detail.data) return <Skeleton className="h-[32rem]" />
  const { run } = detail.data
  if (run.ticket_id !== ticket) {
    return (
      <>
        <PageHeader title={`Run ${id}`} crumbs={crumbs} />
        <EmptyState icon={SearchX} title={`Run ${id} is not a run of ticket ${ticket}`}>
          <Link to="/tickets/$id/runs/$runId" params={{ id: run.ticket_id, runId: run.id }}>
            Open it on ticket {run.ticket_id}
          </Link>
        </EmptyState>
      </>
    )
  }
  const [owner = '', name = ''] = run.repo.split('/')

  const stop = async () => {
    try {
      await cancel.mutateAsync()
      toast.success(`Cancelled run ${run.id}`, 'The ticket is cancelled with it.')
    } catch (error) {
      toast.error('Could not cancel the run', errorText(error))
    }
  }

  return (
    <>
      <PageHeader
        title={
          <>
            Run #{run.id} · <IssueTitle title={run.title || run.reference} />
          </>
        }
        documentTitle={`Run #${run.id} · ${plainTitle(run.title) || run.reference}`}
        crumbs={crumbs}
        description={
          <span className="flex flex-wrap items-center gap-x-1">
            <Link
              to="/projects/$owner/$name/workflows/$id"
              params={{ owner, name, id: run.workflow_id }}
              search={{ v: run.version }}
              className="hover:text-foreground hover:underline"
            >
              {run.workflow_name} v{run.version}
            </Link>
            <span title={stamp(run.started_at, zone)}>
              (pinned) · {run.reference} · started {hm(run.started_at, zone)} ·{' '}
              {elapsed(run.started_at, run.finished_at)}
            </span>
          </span>
        }
        actions={
          isActiveRun(run.status) ? (
            <Confirm
              trigger={
                <Button size="sm" variant="destructive" disabled={cancel.isPending}>
                  <Ban />
                  Cancel run
                </Button>
              }
              title={`Cancel run ${run.id}?`}
              description="The run stops and its ticket is cancelled with it."
              confirm="Cancel run"
              destructive
              onConfirm={() => void stop()}
            />
          ) : null
        }
      />
      {run.error ? <Markdown className="text-destructive">{run.error}</Markdown> : null}
      <Monitor detail={detail.data} view={view} onView={onView} />
    </>
  )
}
