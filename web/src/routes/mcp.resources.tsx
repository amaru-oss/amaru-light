import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { EntriesPage } from '@/features/mcp/entries-page'
import { entryFilter } from '@/lib/wanaku'

export const Route = createFileRoute('/mcp/resources')({
  validateSearch: entryFilter,
  component: ResourcesRoute,
})

function ResourcesRoute() {
  const navigate = useNavigate({ from: '/mcp/resources' })
  return (
    <EntriesPage
      kind="resources"
      filter={Route.useSearch()}
      onFilter={(search) => void navigate({ search, replace: true })}
    />
  )
}
