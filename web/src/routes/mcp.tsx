import { createFileRoute } from '@tanstack/react-router'
import { McpLayout } from '@/features/mcp/mcp-layout'

export const Route = createFileRoute('/mcp')({
  component: McpLayout,
})
