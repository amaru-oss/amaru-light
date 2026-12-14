import { createFileRoute, notFound, useNavigate } from '@tanstack/react-router'
import { MonitorPage, type MonitorView } from '@/features/workflows/monitor-page'
import { STEP_TABS } from '@/features/workflows/step-drawer'

const whole = (value: string) => {
  const n = Number(value)
  if (!Number.isInteger(n) || n < 1) throw notFound()
  return n
}

/** One workflow run of a ticket: a run is the execution of its task. */
export const Route = createFileRoute('/tickets/$id_/runs/$runId')({
  params: {
    parse: (p) => ({ id: whole(p.id), runId: whole(p.runId) }),
    stringify: (p) => ({ id: String(p.id), runId: String(p.runId) }),
  },
  validateSearch: (search: Record<string, unknown>): MonitorView => {
    if (typeof search.node !== 'string' || !search.node) return {}
    const tab = STEP_TABS.find((t) => t === search.tab)
    return tab && tab !== 'outcome' ? { node: search.node, tab } : { node: search.node }
  },
  component: MonitorRoute,
})

function MonitorRoute() {
  const { id, runId } = Route.useParams()
  const view = Route.useSearch()
  const navigate = useNavigate({ from: '/tickets/$id/runs/$runId' })
  return (
    <MonitorPage
      key={runId}
      ticket={id}
      id={runId}
      view={view}
      onView={(next) =>
        void navigate({
          search: next.node
            ? { node: next.node, tab: next.tab === 'outcome' ? undefined : next.tab }
            : {},
          replace: true,
        })
      }
    />
  )
}
