import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { useEffect, useRef } from 'react'
import { TicketsPage } from '@/features/tickets/tickets-page'
import { load, save } from '@/lib/storage'
import type { TicketFilters } from '@/lib/tickets'

const GROUPS = ['open', 'active', 'review', 'blocked', 'done', 'cancelled'] as const
const ORIGINS = ['manual', 'milestone', 'autonomous'] as const
const GOALS = ['implement', 'analyze'] as const
const FILTER_KEY = 'amaru-filter'

function pick<T extends string>(value: unknown, allowed: readonly T[]): T | undefined {
  return allowed.find((a) => a === value)
}

function text(value: unknown): string | undefined {
  return typeof value === 'string' && value ? value : undefined
}

export const Route = createFileRoute('/')({
  validateSearch: (search: Record<string, unknown>): TicketFilters => ({
    q: text(search.q),
    group: pick(search.group, GROUPS),
    repo: text(search.repo),
    agent: text(search.agent),
    origin: pick(search.origin, ORIGINS),
    goal: pick(search.goal, GOALS),
  }),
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
        void navigate({
          search: Object.fromEntries(Object.entries(next).filter(([, v]) => v)) as TicketFilters,
          replace: true,
        })
      }}
    />
  )
}
