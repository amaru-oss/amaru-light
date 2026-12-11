import { expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import type { TicketEvents } from './types'
import { eventsQuery, keys } from './queries'

vi.mock('./client', () => ({
  api: {
    get: vi.fn(),
  },
  ApiError: class extends Error {
    status: number
    constructor(s: number, m: string) {
      super(m)
      this.status = s
    }
  },
}))

// eslint-disable-next-line @typescript-eslint/consistent-type-imports
const { api } = await import('./client')
const get = vi.mocked(api.get)

function event(id: number) {
  return { id, at: `2026-12-01T00:00:0${id}Z`, kind: 'STATE', payload: {} }
}

it('empty poll preserves a concurrent cache update', async () => {
  const client = new QueryClient()
  const id = 42

  const prev: TicketEvents = { events: [event(5)], has_more: false }
  client.setQueryData(keys.events(id), prev)

  const withOlder: TicketEvents = {
    events: [event(1), event(2), event(5)],
    has_more: false,
  }

  get.mockImplementation(async () => {
    // Simulate loadOlderEvents updating the cache while the poll is in flight.
    client.setQueryData(keys.events(id), withOlder)
    return { events: [], has_more: false } as TicketEvents
  })

  const opts = eventsQuery(client, id)
  const result = await opts.queryFn!({} as never)

  expect(result).toEqual(withOlder)
})
