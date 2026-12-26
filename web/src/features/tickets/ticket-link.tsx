import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { useEffect, useRef, useState, type FocusEvent, type ReactNode } from 'react'
import { errorText } from '@/components/app/page'
import {
  HOVER_CARD_DELAY,
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from '@/components/ui/hover-card'
import { Skeleton } from '@/components/ui/skeleton'
import { ticketQuery } from '@/lib/api/queries'
import { Description } from './description'

/** The description, read from the daemon once the card is open. */
function LoadedDescription({ id }: { id: number }) {
  const ticket = useQuery({ ...ticketQuery(id), refetchInterval: false, staleTime: 60_000 })
  if (ticket.data) return <Description body={ticket.data.body} />
  if (ticket.isPending) return <Skeleton className="h-20" />
  return (
    <p className="text-body-sm text-destructive">
      Could not load the description: {errorText(ticket.error)}
    </p>
  )
}

/** The card's state while its link has the keyboard focus: it opens after the same delay as on hover. */
function useFocusCard() {
  const [open, setOpen] = useState(false)
  const timer = useRef<number>(undefined)
  const card = useRef<HTMLDivElement>(null)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  const onFocus = (e: FocusEvent<HTMLElement>) => {
    // Not for a click, which goes to the ticket.
    if (!e.currentTarget.matches(':focus-visible')) return
    timer.current = window.setTimeout(() => setOpen(true), HOVER_CARD_DELAY)
  }
  const onBlur = () => {
    window.clearTimeout(timer.current)
    // A click in the card, such as to select text, takes the focus: it stays
    // open until the pointer leaves it.
    if (!card.current?.matches(':hover')) setOpen(false)
  }
  return { open, setOpen, card, onFocus, onBlur }
}

/**
 * A link to a ticket, with the description of its issue on hover and on
 * keyboard focus. Only the link's text opens the card: in a table the link may
 * cover the whole row.
 */
export function TicketLink({
  id,
  body,
  className,
  children,
}: {
  id: number
  /** The description, where the page has it already. */
  body?: string
  className?: string
  children: ReactNode
}) {
  const { open, setOpen, card, onFocus, onBlur } = useFocusCard()
  return (
    <HoverCard open={open} onOpenChange={setOpen}>
      <Link
        to="/tickets/$id"
        params={{ id }}
        className={className}
        onFocus={onFocus}
        onBlur={onBlur}
      >
        <HoverCardTrigger asChild>
          <span className="relative z-10">{children}</span>
        </HoverCardTrigger>
      </Link>
      <HoverCardContent ref={card} className="max-h-80 overflow-y-auto">
        {body === undefined ? <LoadedDescription id={id} /> : <Description body={body} />}
      </HoverCardContent>
    </HoverCard>
  )
}
