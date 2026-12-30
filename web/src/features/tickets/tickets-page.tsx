import { useQuery } from '@tanstack/react-query'
import { PageHeader } from '@/components/app/page'
import { infoQuery, ticketCountsQuery } from '@/lib/api/queries'
import { countsToGroups, type TicketFilters } from '@/lib/tickets'
import { GroupCounters } from './group-counters'
import { PausedProjects } from './paused-projects'
import { UsageLimits } from './usage-limits'
import { TicketList } from './ticket-list'

export function TicketsPage({
  filters,
  onFilters,
}: {
  filters: TicketFilters
  onFilters: (next: TicketFilters) => void
}) {
  const { data: info } = useQuery(infoQuery)
  const { data: counts } = useQuery(ticketCountsQuery())

  return (
    <>
      <PageHeader title="Tickets" description="Issues the daemon is working on, newest first." />
      <PausedProjects info={info} />
      <UsageLimits limits={info?.usage_limits} />
      <GroupCounters
        counts={counts ? countsToGroups(counts.by_state, info?.states) : null}
        selected={filters.group}
        onSelect={(group) => onFilters({ ...filters, group, state: undefined, page: undefined })}
      />
      <TicketList filters={filters} onFilters={onFilters} />
    </>
  )
}
