import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ArrowUp, ChevronRight, History, LoaderCircle, RotateCcw } from 'lucide-react'
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Markdown } from '@/components/app/markdown'
import { EmptyState, ErrorState } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Label } from '@/components/ui/label'
import { Skeleton } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import { eventsQuery, keys, loadOlderEvents } from '@/lib/api/queries'
import type { TicketEvent, TicketEvents } from '@/lib/api/types'
import { describe, type EventTone, type EventView } from '@/lib/events'
import { clock, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { cn } from '@/lib/utils'

export const DOT: Record<EventTone, string> = {
  state: 'bg-primary ring-primary/20',
  operator: 'bg-accent-foreground ring-accent',
  agent: 'bg-info ring-info/20',
  tool: 'bg-muted-foreground/60 ring-muted',
  bad: 'bg-destructive ring-destructive/20',
  guard: 'bg-warning ring-warning/20',
  quiet: 'bg-border ring-transparent',
}

export const TEXT: Record<EventTone, string> = {
  state: 'text-control text-foreground',
  operator: 'text-control text-accent-foreground',
  agent: 'text-body-sm whitespace-pre-wrap text-foreground',
  tool: 'text-code text-muted-foreground',
  bad: 'text-control text-destructive',
  guard: 'text-control text-warning',
  quiet: 'text-body-sm text-muted-foreground',
}

export function Detail({
  text,
  fold,
  markdown,
}: {
  text: string
  fold?: boolean
  markdown?: boolean
}) {
  const content = markdown ? (
    <div className="mt-1.5 max-h-72 overflow-auto rounded-md border border-border bg-canvas p-2.5 text-body-sm text-foreground">
      <Markdown>{text}</Markdown>
    </div>
  ) : (
    <pre className="mt-1.5 max-h-72 overflow-auto rounded-md border border-border bg-canvas p-2.5 text-code break-words whitespace-pre-wrap text-foreground">
      {text}
    </pre>
  )
  if (!fold) return content
  return (
    <Collapsible className="group/detail inline">
      <CollapsibleTrigger className="inline-flex items-center align-middle text-muted-foreground/60 hover:text-muted-foreground">
        <ChevronRight className="size-3.5 transition-transform group-data-[state=open]/detail:rotate-90" />
      </CollapsibleTrigger>
      <CollapsibleContent>{content}</CollapsibleContent>
    </Collapsible>
  )
}

export function EventRow({
  event,
  view,
  ticket,
}: {
  event: TicketEvent
  view: EventView
  /** The ticket's id: with it, a run's start links to the run. */
  ticket?: number
}) {
  const zone = useTimeZone()
  const v = view
  return (
    <li className="relative grid grid-cols-[4.5rem_1fr] gap-3 py-2 pr-4 sm:grid-cols-[5rem_1fr]">
      <time
        dateTime={event.at}
        title={stamp(event.at, zone)}
        className="pt-0.5 text-right font-mono text-caption text-muted-foreground tabular-nums"
      >
        {clock(event.at, zone)}
      </time>
      <div className="relative min-w-0 border-l border-border pl-5">
        <span
          aria-hidden="true"
          className={cn('absolute top-1.5 -left-[5px] size-2.5 rounded-full ring-4', DOT[v.tone])}
        />
        {v.tone === 'quiet' || v.tone === 'tool' ? (
          <span className="mr-2 text-caption tracking-wide text-muted-foreground uppercase">
            {v.kind}
          </span>
        ) : null}
        {v.text ? (
          v.markdown ? (
            <Markdown className={cn('break-words', TEXT[v.tone])}>{v.text}</Markdown>
          ) : (
            <span className={cn('break-words', TEXT[v.tone], v.code && 'font-mono text-code')}>
              {v.text}
            </span>
          )
        ) : null}
        {ticket && event.kind === 'RUN_STARTED' && event.run_id ? (
          <Link
            to="/tickets/$id/runs/$runId"
            params={{ id: ticket, runId: event.run_id }}
            className="ml-2 text-label text-primary hover:underline"
          >
            Open run {event.run_id}
          </Link>
        ) : null}
        {v.detail ? <Detail text={v.detail} fold={v.fold} markdown={v.markdownDetail} /> : null}
      </div>
    </li>
  )
}

/** The ticket's event log, newest first, with older pages loaded on scroll. */
export function Timeline({ id }: { id: number }) {
  const zone = useTimeZone()
  const client = useQueryClient()
  const events = useQuery(eventsQuery(client, id))
  const [showTools, setShowTools] = useState(false)
  const [hasNew, setHasNew] = useState(false)
  const [loadingOlder, setLoadingOlder] = useState(false)
  const loadingOlderRef = useRef(false)
  const [olderError, setOlderError] = useState(false)
  const [liveText, setLiveText] = useState('')
  const topRef = useRef<HTMLLIElement>(null)
  const topVisible = useRef(false)
  const seen = useRef<number | null>(null)
  const listRef = useRef<HTMLOListElement>(null)
  const scrollSnap = useRef({ height: 0, newest: null as number | null })
  const newestId = events.data?.events.at(-1)?.id ?? null
  const count = events.data?.events.length ?? 0
  const hasMore = events.data?.has_more ?? false

  const topObserverRef = useCallback((node: HTMLLIElement | null) => {
    if (!node) return
    const obs = new IntersectionObserver(
      ([entry]) => {
        topVisible.current = !!entry?.isIntersecting
        if (entry?.isIntersecting) setHasNew(false)
      },
      { threshold: 0.1 },
    )
    obs.observe(node)
    return () => obs.disconnect()
  }, [])

  const topSentinelRef = useCallback(
    (node: HTMLLIElement | null) => {
      ;(topRef as React.MutableRefObject<HTMLLIElement | null>).current = node
      return topObserverRef(node)
    },
    [topObserverRef],
  )

  const olderSentinelRef = useCallback(
    (node: HTMLLIElement | null) => {
      if (!node || !hasMore || olderError) return
      const obs = new IntersectionObserver(
        ([entry]) => {
          if (entry?.isIntersecting && !loadingOlderRef.current) {
            loadingOlderRef.current = true
            setLoadingOlder(true)
            const prevLen = client.getQueryData<TicketEvents>(keys.events(id))?.events.length ?? 0
            loadOlderEvents(client, id)
              .then(() => {
                const newLen =
                  client.getQueryData<TicketEvents>(keys.events(id))?.events.length ?? 0
                const loaded = newLen - prevLen
                if (loaded > 0) {
                  setLiveText(
                    loaded === 1 ? 'Loaded 1 older event' : `Loaded ${loaded} older events`,
                  )
                }
              })
              .catch(() => setOlderError(true))
              .finally(() => {
                loadingOlderRef.current = false
                setLoadingOlder(false)
              })
          }
        },
        { threshold: 0.1, rootMargin: '0px 0px 600px 0px' },
      )
      obs.observe(node)
      return () => obs.disconnect()
    },
    [client, id, hasMore, olderError],
  )

  const retryOlder = () => setOlderError(false)

  useEffect(() => {
    if (newestId === null || seen.current === null) {
      seen.current = newestId
      return
    }
    if (newestId !== seen.current && !topVisible.current) {
      setHasNew(true)
      setLiveText('New events')
    }
    seen.current = newestId
  }, [newestId])

  // Keep the visible content in place when new events are inserted at the top.
  useLayoutEffect(() => {
    const ol = listRef.current
    if (!ol) return
    const prev = scrollSnap.current
    if (
      prev.newest !== null &&
      newestId !== null &&
      newestId !== prev.newest &&
      !topVisible.current
    ) {
      const delta = ol.scrollHeight - prev.height
      if (delta > 0) window.scrollBy(0, delta)
    }
    scrollSnap.current = { height: ol.scrollHeight, newest: newestId }
  })

  const scrollToTop = () => {
    topRef.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
    setHasNew(false)
  }

  const all = (events.data?.events ?? []).map((e) => ({ event: e, view: describe(e, zone) }))
  const visible = showTools
    ? all
    : all.filter(({ view }) => view.tone !== 'tool' && view.tone !== 'quiet')
  const reversed = [...visible].reverse()

  return (
    <section aria-labelledby="timeline-title" className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-3">
        <h2 id="timeline-title" className="text-subheading">
          Timeline
        </h2>
        <div className="flex items-center gap-4">
          <Label className="text-label font-normal text-muted-foreground">
            <Switch checked={showTools} onCheckedChange={setShowTools} aria-label="Verbose" />
            Verbose
          </Label>
        </div>
      </div>
      <Card className="relative py-3">
        {events.isPending ? (
          <div className="flex flex-col gap-3 px-5 py-2">
            {Array.from({ length: 5 }, (_, i) => (
              <Skeleton key={i} className="h-4" />
            ))}
          </div>
        ) : events.isError && !events.data ? (
          <ErrorState error={events.error} retry={() => void events.refetch()} className="mx-4" />
        ) : !count ? (
          <EmptyState icon={History} title="No events yet" />
        ) : (
          <>
            {hasNew ? (
              <div className="sticky top-16 z-10 flex justify-center py-2">
                <Button
                  size="sm"
                  variant="secondary"
                  className="gap-1.5 opacity-80 shadow-md hover:opacity-100"
                  onClick={scrollToTop}
                >
                  <ArrowUp className="size-3.5" />
                  New events
                </Button>
              </div>
            ) : null}
            <output className="sr-only">{liveText}</output>
            <ol ref={listRef}>
              <li ref={topSentinelRef} aria-hidden="true" />
              {reversed.map(({ event, view }) => (
                <EventRow key={event.id} event={event} view={view} ticket={id} />
              ))}
              {hasMore ? (
                olderError ? (
                  <li className="flex justify-center py-2">
                    <Button size="sm" variant="ghost" onClick={retryOlder}>
                      <RotateCcw className="size-3.5" />
                      Load older events
                    </Button>
                  </li>
                ) : (
                  <li
                    ref={olderSentinelRef}
                    className="flex justify-center py-2"
                    aria-hidden="true"
                  >
                    {loadingOlder ? (
                      <LoaderCircle className="size-4 animate-spin text-muted-foreground" />
                    ) : null}
                  </li>
                )
              ) : null}
            </ol>
          </>
        )}
      </Card>
    </section>
  )
}
