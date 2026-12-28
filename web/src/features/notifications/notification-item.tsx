import { Link } from '@tanstack/react-router'
import { CircleAlert, CircleCheck, CircleX, Info } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import type { Notification, Severity } from '@/lib/api/types'
import { relative, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { relatedProject, type NotificationTarget } from '@/lib/notifications'
import { cn } from '@/lib/utils'

const SEVERITY = {
  action_required: { icon: CircleAlert, label: 'Action required', tone: 'text-warning' },
  error: { icon: CircleX, label: 'Error', tone: 'text-destructive' },
  success: { icon: CircleCheck, label: 'Success', tone: 'text-success' },
  info: { icon: Info, label: 'Information', tone: 'text-info' },
} as const

/** A severity this page does not know is information. */
const look = (severity: string) => SEVERITY[severity as Severity] ?? SEVERITY.info

function Content({ n, unread }: { n: Notification; unread: boolean }) {
  const zone = useTimeZone()
  // A success is only news: that its ticket works again changes nothing in it.
  const resolved = n.resolved_at !== null && n.severity !== 'success'
  const { icon: Icon, label, tone } = look(n.severity)
  const project = relatedProject(n)
  return (
    <>
      <span title={label} className="mt-0.5 shrink-0">
        <Icon
          className={cn('size-4', resolved ? 'text-muted-foreground' : tone)}
          aria-hidden="true"
        />
        <span className="sr-only">{label}</span>
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-1">
        <span className={cn('text-body-sm break-words', unread && 'font-semibold')}>{n.title}</span>
        {n.description ? (
          <span className="line-clamp-2 text-body-sm break-words text-muted-foreground">
            {n.description}
          </span>
        ) : null}
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-label text-muted-foreground">
          {resolved ? <Badge tone="muted">Resolved</Badge> : null}
          <time dateTime={n.updated_at} title={stamp(n.updated_at, zone)}>
            {relative(n.updated_at)}
          </time>
          {n.count > 1 ? <span>{n.count} times</span> : null}
          {project ? <span className="font-mono break-all">{project}</span> : null}
        </span>
      </span>
      {unread ? (
        <span className="mt-1.5 shrink-0">
          <span className="block size-2 rounded-full bg-primary" aria-hidden="true" />
          <span className="sr-only">Unread</span>
        </span>
      ) : null}
    </>
  )
}

const rowClass = 'flex w-full items-start gap-3 px-4 py-3 text-left -outline-offset-2'
const activeClass = 'transition-colors duration-(--duration-fast) hover:bg-secondary'

/** One notification: a link to what it is about. When that is gone, a button
 *  that marks it as read, and then plain text. Its text comes from issues, so
 *  it is never rendered as markup. */
export function NotificationItem({
  n,
  unread,
  target,
  onOpen,
  onRead,
}: {
  n: Notification
  unread: boolean
  target: NotificationTarget | null
  onOpen: () => void
  onRead: () => void
}) {
  const content = <Content n={n} unread={unread} />
  if (target) {
    return (
      <Link {...target} onClick={onOpen} className={cn(rowClass, activeClass)}>
        {content}
      </Link>
    )
  }
  if (!unread) return <div className={rowClass}>{content}</div>
  return (
    <button
      type="button"
      title="Mark as read"
      onClick={onRead}
      className={cn(rowClass, activeClass)}
    >
      {content}
    </button>
  )
}
