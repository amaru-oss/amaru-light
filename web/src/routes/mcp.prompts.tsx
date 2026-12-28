import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { EntriesPage } from '@/features/mcp/entries-page'
import { entryFilter } from '@/lib/wanaku'

export const Route = createFileRoute('/mcp/prompts')({
  validateSearch: entryFilter,
  component: PromptsRoute,
})

function PromptsRoute() {
  const navigate = useNavigate({ from: '/mcp/prompts' })
  return (
    <EntriesPage
      kind="prompts"
      filter={Route.useSearch()}
      onFilter={(search) => void navigate({ search, replace: true })}
    />
  )
}
