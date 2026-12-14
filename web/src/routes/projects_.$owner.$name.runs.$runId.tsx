import { useQuery } from '@tanstack/react-query'
import { createFileRoute, Navigate } from '@tanstack/react-router'
import { ErrorState } from '@/components/app/page'
import { Skeleton } from '@/components/ui/skeleton'
import { runQuery } from '@/lib/api/workflow-queries'

/** The run's old address, under its project: a run now lives under its ticket. */
export const Route = createFileRoute('/projects_/$owner/$name/runs/$runId')({
  params: {
    parse: (p) => ({ runId: Number(p.runId) }),
    stringify: (p) => ({ runId: String(p.runId) }),
  },
  validateSearch: (search: Record<string, unknown>): { node?: string } =>
    typeof search.node === 'string' && search.node ? { node: search.node } : {},
  component: OldRunRoute,
})

function OldRunRoute() {
  const { runId } = Route.useParams()
  const search = Route.useSearch()
  const run = useQuery(runQuery(runId))
  if (run.isError) return <ErrorState error={run.error} retry={() => void run.refetch()} />
  if (!run.data) return <Skeleton className="h-[32rem]" />
  return (
    <Navigate
      to="/tickets/$id/runs/$runId"
      params={{ id: run.data.run.ticket_id, runId }}
      search={search}
      replace
    />
  )
}
