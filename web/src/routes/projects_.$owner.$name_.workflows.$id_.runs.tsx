import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { EditorLayout } from '@/features/workflows/editor-layout'
import { WorkflowRunsPage } from '@/features/workflows/workflow-runs-page'
import type { RunFilter } from '@/lib/api/workflow-queries'

interface RunsSearch {
  runs?: RunFilter
  page?: number
}

const FILTERS: RunFilter[] = ['active', 'waiting', 'finished', 'all']

export const Route = createFileRoute('/projects_/$owner/$name_/workflows/$id_/runs')({
  staticData: { fullScreen: true },
  validateSearch: (search: Record<string, unknown>): RunsSearch => {
    const page = Number(search.page)
    const runs = FILTERS.find((f) => f === search.runs)
    return {
      ...(runs && runs !== 'active' ? { runs } : {}),
      ...(Number.isInteger(page) && page > 1 ? { page } : {}),
    }
  },
  component: RunsRoute,
})

function RunsRoute() {
  const { owner, name, id } = Route.useParams()
  const search = Route.useSearch()
  const navigate = useNavigate({ from: '/projects/$owner/$name/workflows/$id/runs' })
  return (
    <EditorLayout owner={owner} name={name} id={id} tab="runs">
      <WorkflowRunsPage
        id={id}
        filter={search.runs ?? 'active'}
        page={search.page ?? 1}
        onSearch={(next) => void navigate({ search: next, replace: true })}
      />
    </EditorLayout>
  )
}
