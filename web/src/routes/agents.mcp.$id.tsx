import { createFileRoute, redirect } from '@tanstack/react-router'

/** Where an MCP server was before the MCP servers had a page of their own. */
export const Route = createFileRoute('/agents/mcp/$id')({
  beforeLoad: ({ params }) => {
    throw redirect({ to: '/mcp/servers/$id', params, replace: true })
  },
})
