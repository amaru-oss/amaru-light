import { createFileRoute } from '@tanstack/react-router'
import { McpServerPage } from '@/features/agents/mcp-server-page'

export const Route = createFileRoute('/mcp/servers/$id')({
  component: McpServerRoute,
})

function McpServerRoute() {
  const { id } = Route.useParams()
  return <McpServerPage key={id} id={id} />
}
