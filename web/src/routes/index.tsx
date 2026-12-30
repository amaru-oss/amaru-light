import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { useEffect, useRef } from 'react'
import { TicketsPage } from '@/features/tickets/tickets-page'
import { load, save } from '@/lib/storage'
import { GROUPS, pick, searchOf, ticketSearch } from '@/lib/ticket-search'

const FILTER_KEY = 'amaru-filter'

export const Route = createFileRoute('/')({
  validateSearch: ticketSearch,
  component: TicketsRoute,
})

function TicketsRoute() {
  const filters = Route.useSearch()
  const navigate = useNavigate({ from: '/' })
  const empty = !Object.values(filters).some(Boolean)

  // The group filter is remembered between visits, as on the old page:
  // restored once, on arrival without filters in the address.
  const arrived = useRef(false)
  useEffect(() => {
    if (arrived.current) return
    arrived.current = true
    const group = empty ? pick(load(FILTER_KEY), GROUPS) : undefined
    if (group) void navigate({ search: { group }, replace: true })
  }, [empty, navigate])

  return (
    <TicketsPage
      filters={filters}
      onFilters={(next) => {
        save(FILTER_KEY, next.group ?? null)
        // A new page is a step back can undo; a changed filter replaces the entry.
        void navigate({
          search: searchOf(next),
          replace: next.page === filters.page,
          // The state menu stays open while states are chosen: keep it in view.
          resetScroll: next.state === filters.state,
        })
      }}
    />
  )
}
