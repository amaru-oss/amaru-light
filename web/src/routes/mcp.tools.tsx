import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { EntriesPage } from '@/features/mcp/entries-page'
import { entryFilter } from '@/lib/wanaku'

export const Route = createFileRoute('/mcp/tools')({
  validateSearch: entryFilter,
  component: ToolsRoute,
})

function ToolsRoute() {
  const navigate = useNavigate({ from: '/mcp/tools' })
  return (
    <EntriesPage
      kind="tools"
      filter={Route.useSearch()}
      onFilter={(search) => void navigate({ search, replace: true })}
    />
  )
}
