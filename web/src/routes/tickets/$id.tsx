import { createFileRoute, notFound } from '@tanstack/react-router'
import { TicketPage } from '@/features/tickets/ticket-page'

export const Route = createFileRoute('/tickets/$id')({
  params: {
    parse: ({ id }) => {
      const n = Number(id)
      if (!Number.isInteger(n) || n < 1) throw notFound()
      return { id: n }
    },
    stringify: ({ id }) => ({ id: String(id) }),
  },
  component: TicketRoute,
})

function TicketRoute() {
  const { id } = Route.useParams()
  // A new ticket starts with a fresh page: no draft or follow state carried over.
  return <TicketPage key={id} id={id} />
}
