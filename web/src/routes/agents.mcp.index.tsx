import { createFileRoute, redirect } from '@tanstack/react-router'

/** Where the MCP servers were before they had a page of their own. */
export const Route = createFileRoute('/agents/mcp/')({
  beforeLoad: () => {
    throw redirect({ to: '/mcp', replace: true })
  },
})
