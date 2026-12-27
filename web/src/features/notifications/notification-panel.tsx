import { useInfiniteQuery, useQuery } from '@tanstack/react-query'
import { Bell, CheckCheck, LoaderCircle, WifiOff } from 'lucide-react'
import { useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { Callout, EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { daemonUp } from '@/lib/api/client'
import {
  cronJobsQuery,
  infoQuery,
  newestNotificationsQuery,
  notificationsQuery,
} from '@/lib/api/queries'
import type { NotificationFilter } from '@/lib/api/types'
import { isUnread, NOTIFICATION_FILTERS, notificationTarget, type Read } from '@/lib/notifications'
import { NotificationItem } from './notification-item'

interface Props {
  /** The heading, which names the panel for its container. */
  title: ReactNode
  unread: number
  reads: Read[]
  onRead: (read: Read) => void
  onClose: () => void
}

export function NotificationPanel({ title, unread, reads, onRead, onClose }: Props) {
  const [filter, setFilter] = useState<NotificationFilter>('all')
  const root = useRef<HTMLDivElement>(null)
  const newest = useQuery(newestNotificationsQuery).data?.notifications[0]?.id

  // The control that was used goes away or is disabled: without a focused
  // element in the panel, the keyboard would no longer reach it.
  const mark = (read: Read) => {
    onRead(read)
    root.current?.focus()
  }
  return (
    <div ref={root} tabIndex={-1} className="flex min-h-0 flex-1 flex-col outline-none">
      <div className="flex flex-col gap-3 border-b border-border p-4">
        {/* The sheet has its close button in this corner. */}
        <div className="flex min-h-8 items-center justify-between gap-2 max-sm:pr-8">
          {title}
          <Button
            variant="ghost"
            size="sm"
            disabled={!unread || newest === undefined}
            onClick={() => newest !== undefined && mark({ upTo: newest })}
          >
            <CheckCheck />
            Mark all as read
          </Button>
        </div>
        <ToggleGroup
          type="single"
          aria-label="Show"
          value={filter}
          onValueChange={(value) => value && setFilter(value as NotificationFilter)}
          className="flex-wrap gap-1"
        >
          {NOTIFICATION_FILTERS.map(({ value, label }) => (
            <ToggleGroupItem key={value} value={value} size="sm">
              {label}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
      </div>
      {/* Each filter starts at its top. */}
      <div key={filter} className="min-h-0 flex-1 overflow-y-auto sm:max-h-96">
        <NotificationList filter={filter} reads={reads} onRead={mark} onClose={onClose} />
      </div>
    </div>
  )
}

function Loading() {
  return (
    <output className="flex flex-col gap-3 p-4">
      <span className="sr-only">Loading notifications</span>
      <Skeleton className="h-14" />
      <Skeleton className="h-14" />
      <Skeleton className="h-14" />
    </output>
  )
}

function NotificationList({
  filter,
  reads,
  onRead,
  onClose,
}: Pick<Props, 'reads' | 'onRead' | 'onClose'> & { filter: NotificationFilter }) {
  const query = useInfiniteQuery(notificationsQuery(filter))
  const offline = useSyncExternalStore(daemonUp.subscribe, daemonUp.get) === false
  const all = query.data?.pages.flatMap((p) => p.notifications) ?? []
  const repos = useQuery(infoQuery).data?.projects.map((p) => p.repo)
  const aboutCron = all.some((n) => n.cron_job_id !== null)
  const cronJobs = useQuery({ ...cronJobsQuery, enabled: aboutCron }).data?.map((j) => j.id)

  if (query.isPending) return <Loading />
  if (!query.data) {
    return <ErrorState className="m-4" error={query.error} retry={() => void query.refetch()} />
  }
  return (
    <>
      {offline ? (
        <Callout className="m-4" tone="warning" icon={WifiOff} title="The daemon is not reachable">
          These notifications may be out of date.
        </Callout>
      ) : query.isRefetchError ? (
        <ErrorState className="m-4" error={query.error} retry={() => void query.refetch()} />
      ) : null}
      {all.length ? (
        <ul className="divide-y divide-border">
          {all.map((n) => {
            const unread = isUnread(n, reads)
            return (
              <li key={n.id}>
                <NotificationItem
                  n={n}
                  unread={unread}
                  target={notificationTarget(n, { repos, cronJobs })}
                  onRead={() => onRead({ id: n.id })}
                  onOpen={() => {
                    if (unread) onRead({ id: n.id })
                    onClose()
                  }}
                />
              </li>
            )
          })}
        </ul>
      ) : (
        <EmptyState
          icon={Bell}
          title={NOTIFICATION_FILTERS.find((f) => f.value === filter)?.empty ?? ''}
        />
      )}
      {query.hasNextPage ? (
        <div className="flex flex-col items-start gap-2 border-t border-border p-4">
          {query.isFetchNextPageError ? (
            <p role="alert" className="text-body-sm text-destructive">
              {errorText(query.error)}
            </p>
          ) : null}
          <Button
            size="sm"
            disabled={query.isFetchingNextPage}
            onClick={() => void query.fetchNextPage()}
          >
            {query.isFetchingNextPage ? <LoaderCircle className="animate-spin" /> : null}
            Load older
          </Button>
        </div>
      ) : null}
    </>
  )
}
