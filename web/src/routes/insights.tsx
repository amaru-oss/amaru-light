import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { InsightsPage } from '@/features/insights/insights-page'
import { insightsSearch } from '@/lib/insights'

export const Route = createFileRoute('/insights')({
  validateSearch: insightsSearch,
  component: InsightsRoute,
})

function InsightsRoute() {
  const { project, tab } = Route.useSearch()
  const navigate = useNavigate({ from: '/insights' })
  return (
    <InsightsPage
      project={project}
      tab={tab ?? 'overview'}
      onProject={(next) => void navigate({ search: (s) => ({ ...s, project: next }) })}
      onTab={(next) =>
        void navigate({ search: (s) => ({ ...s, tab: next === 'overview' ? undefined : next }) })
      }
    />
  )
}
