import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { ProjectPage } from '@/features/projects/project-page'
import { searchOf, ticketSearch } from '@/lib/ticket-search'

export const Route = createFileRoute('/projects_/$owner/$name')({
  validateSearch: ticketSearch,
  component: ProjectRoute,
})

function ProjectRoute() {
  const { owner, name } = Route.useParams()
  const filters = Route.useSearch()
  const navigate = useNavigate({ from: '/projects/$owner/$name' })
  const repo = `${owner}/${name}`
  return (
    <ProjectPage
      key={repo.toLowerCase()}
      repo={repo}
      filters={{ ...filters, repo }}
      onFilters={({ repo: _repo, ...next }) =>
        void navigate({ search: searchOf(next), replace: next.page === filters.page })
      }
    />
  )
}
