import { Bot, CircleCheck, CircleX, LoaderCircle, Terminal } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import type { CronJob, CronLog, CronLogSummary } from '@/lib/api/types'

/** A job's state: paused, never run, or how its last run went. */
export function JobStatusBadge({ job }: { job: CronJob }) {
  if (!job.enabled) return <Badge tone="muted">Disabled</Badge>
  if (!job.last_run) return <Badge tone="info">Pending</Badge>
  return <RunBadge run={job.last_run} ok="OK" />
}

/** How one run went: its exit code, or that it is still going. */
export function RunBadge({ run, ok }: { run: CronLog | CronLogSummary; ok?: string }) {
  if (run.exit_code === null)
    return (
      <Badge tone="warning">
        <LoaderCircle className="animate-spin" />
        Running
      </Badge>
    )
  if (run.exit_code === 0)
    return (
      <Badge tone="success">
        <CircleCheck />
        {ok ?? 'Exit 0'}
      </Badge>
    )
  return (
    <Badge tone="destructive">
      <CircleX />
      {ok ? `Failed (${run.exit_code})` : `Exit ${run.exit_code}`}
    </Badge>
  )
}

export function JobTypeIcon({ type }: { type: CronJob['type'] }) {
  const Icon = type === 'session' ? Bot : Terminal
  return <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
}

export const JOB_TYPE: Record<CronJob['type'], string> = {
  shell: 'Shell command',
  session: 'Agent session',
}

/** When a job runs next, short: "in 4 min", "in 17h", "Mon 09:00". */
export function nextRunText(iso: string | null, zone: string, now = Date.now()): string {
  if (!iso) return '—'
  const at = new Date(iso)
  const mins = Math.round((at.getTime() - now) / 60_000)
  if (mins < 1) return 'now'
  if (mins < 60) return `in ${mins} min`
  if (mins < 24 * 60) return `in ${Math.round(mins / 60)}h`
  const day = at.toLocaleDateString(undefined, { timeZone: zone, weekday: 'short' })
  const time = at.toLocaleTimeString(undefined, {
    timeZone: zone,
    hour: '2-digit',
    minute: '2-digit',
  })
  return `${day} ${time}`
}
