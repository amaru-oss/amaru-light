import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { ProjectTasksTab } from '@/features/projects/project-tasks-tab'
import { searchOf, ticketSearch } from '@/lib/ticket-search'

export const Route = createFileRoute('/projects_/$owner/$name/tasks')({
  validateSearch: ticketSearch,
  component: TasksRoute,
})

function TasksRoute() {
  const { owner, name } = Route.useParams()
  const filters = Route.useSearch()
  const navigate = useNavigate({ from: '/projects/$owner/$name/tasks' })
  return (
    <ProjectTasksTab
      filters={{ ...filters, repo: `${owner}/${name}` }}
      onFilters={({ repo: _repo, ...next }) =>
        void navigate({
          search: searchOf(next),
          replace: next.page === filters.page,
          // The state menu stays open while states are chosen: keep it in view.
          resetScroll: next.state === filters.state,
        })
      }
    />
  )
}
