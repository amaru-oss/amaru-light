import { useQuery } from '@tanstack/react-query'
import { Bot } from 'lucide-react'
import { EmptyState, ErrorState, PageHeader } from '@/components/app/page'
import { Skeleton } from '@/components/ui/skeleton'
import { agentsQuery } from '@/lib/api/queries'
import { AgentCard } from './agent-card'

export function AgentsPage() {
  const agents = useQuery(agentsQuery)
  return (
    <>
      <PageHeader
        title="Agents"
        description="The agent CLIs from the daemon's settings. Amaru does not ship them or their accounts: sign each one in with its own command, here or in a shell."
      />
      {agents.isPending ? (
        <div className="flex flex-col gap-4">
          <Skeleton className="h-40" />
          <Skeleton className="h-40" />
        </div>
      ) : !agents.data ? (
        <ErrorState error={agents.error} retry={() => void agents.refetch()} />
      ) : !agents.data.length ? (
        <EmptyState icon={Bot} title="No agents are set up" />
      ) : (
        <div className="flex flex-col gap-4">
          {agents.data.map((a) => (
            <AgentCard key={a.name} agent={a} />
          ))}
        </div>
      )}
    </>
  )
}
