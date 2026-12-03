import { useQuery } from '@tanstack/react-query'
import { Inbox, Plus, SearchX } from 'lucide-react'
import { useMemo } from 'react'
import { EmptyState, ErrorState, PageHeader } from '@/components/app/page'
import { useShell } from '@/components/app/shell-context'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { infoQuery, LIST_LIMIT, ticketsQuery } from '@/lib/api/queries'
import { countGroups, filterTickets, type TicketFilters } from '@/lib/tickets'
import { GroupCounters } from './group-counters'
import { PausedProjects } from './paused-projects'
import { TicketFilterBar } from './ticket-filters'
import { TicketsTable } from './tickets-table'

function TableSkeleton() {
  return (
    <div className="flex flex-col gap-4 p-5" aria-label="Loading tickets">
      {Array.from({ length: 6 }, (_, i) => (
        <div key={i} className="flex items-center gap-4">
          <Skeleton className="h-4 w-8" />
          <div className="flex flex-1 flex-col gap-2">
            <Skeleton className="h-4 w-2/3" />
            <Skeleton className="h-3 w-1/3" />
          </div>
          <Skeleton className="h-5 w-24" />
        </div>
      ))}
    </div>
  )
}

export function TicketsPage({
  filters,
  onFilters,
}: {
  filters: TicketFilters
  onFilters: (next: TicketFilters) => void
}) {
  const { openClaim } = useShell()
  const tickets = useQuery(ticketsQuery)
  const { data: info } = useQuery(infoQuery)
  const all = tickets.data
  const shown = useMemo(
    () => (all ? filterTickets(all, filters, info?.states) : []),
    [all, filters, info?.states],
  )
  const counts = all ? countGroups(all, info?.states) : null

  return (
    <>
      <PageHeader title="Tickets" description="Issues the daemon is working on, newest first." />
      <PausedProjects info={info} />
      <GroupCounters
        counts={counts}
        selected={filters.group}
        onSelect={(group) => onFilters({ ...filters, group })}
      />
      <Card className="overflow-hidden">
        <TicketFilterBar filters={filters} info={info} onChange={onFilters} />
        {tickets.isPending ? (
          <TableSkeleton />
        ) : tickets.isError && !all ? (
          <ErrorState error={tickets.error} retry={() => void tickets.refetch()} className="m-4" />
        ) : !all?.length ? (
          <EmptyState icon={Inbox} title="No tickets yet">
            Claim an issue, or label one for the daemon to pick up.
            <div className="mt-4">
              <Button variant="primary" onClick={openClaim}>
                <Plus />
                Claim issue
              </Button>
            </div>
          </EmptyState>
        ) : !shown.length ? (
          <EmptyState icon={SearchX} title="No tickets match">
            <Button variant="link" onClick={() => onFilters({})}>
              Clear the filters
            </Button>{' '}
            to see all {all.length}.
          </EmptyState>
        ) : (
          <TicketsTable tickets={shown} />
        )}
        {all && all.length >= LIST_LIMIT ? (
          <p className="border-t border-border px-5 py-3 text-label text-muted-foreground">
            Showing the newest {LIST_LIMIT} tickets; older ones are on the command line (
            <code className="text-code">amaru status</code>).
          </p>
        ) : all && shown.length ? (
          <p className="border-t border-border px-5 py-3 text-label text-muted-foreground">
            {shown.length === all.length
              ? `${all.length} ${all.length === 1 ? 'ticket' : 'tickets'}`
              : `${shown.length} of ${all.length} tickets`}
          </p>
        ) : null}
      </Card>
    </>
  )
}
