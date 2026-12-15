import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { McpServersPage } from '@/features/agents/mcp-servers-page'

export const Route = createFileRoute('/agents/mcp/')({
  validateSearch: (search: Record<string, unknown>): { q?: string } =>
    typeof search.q === 'string' && search.q ? { q: search.q } : {},
  component: McpServersRoute,
})

function McpServersRoute() {
  const { q = '' } = Route.useSearch()
  const navigate = useNavigate({ from: '/agents/mcp/' })
  return (
    <McpServersPage
      query={q}
      onQuery={(next) => void navigate({ search: { q: next || undefined }, replace: true })}
    />
  )
}
