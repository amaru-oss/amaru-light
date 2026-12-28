import { createFileRoute } from '@tanstack/react-router'
import { ForwardsPage } from '@/features/mcp/forwards-page'

export const Route = createFileRoute('/mcp/forwards')({
  component: ForwardsPage,
})
