import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate } from '@tanstack/react-router'
import { Calendar, ChevronRight, Pause, Play, Plus, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { EmptyState, ErrorState, errorText, PageHeader } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { cronJobsQuery, useTriggerCronJob, useUpdateCronJob } from '@/lib/api/queries'
import type { CronJob } from '@/lib/api/types'
import { relative } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { cn } from '@/lib/utils'
import { CronJobDialog } from './job-dialog'
import { JobStatusBadge, JobTypeIcon, nextRunText } from './job-status'

/** Pause or resume a job: the same spec with `enabled` flipped. */
export function usePauseJob(job: CronJob) {
  const update = useUpdateCronJob(job.id)
  const toggle = () =>
    update.mutate(
      {
        name: job.name,
        schedule: job.schedule,
        type: job.type,
        config: job.config,
        enabled: !job.enabled,
      },
      {
        onSuccess: () => toast.success(job.enabled ? `Paused ${job.name}` : `Resumed ${job.name}`),
        onError: (e) => toast.error('Could not update the job', errorText(e)),
      },
    )
  return { toggle, busy: update.isPending }
}

/** Start a job now, outside its schedule. */
export function useRunNow(job: CronJob) {
  const trigger = useTriggerCronJob(job.id)
  const run = () =>
    trigger.mutate(undefined, {
      onSuccess: () => toast.success(`Triggered ${job.name}`),
      onError: (e) => toast.error('Could not trigger the job', errorText(e)),
    })
  return { run, busy: trigger.isPending }
}

function JobRow({ job }: { job: CronJob }) {
  const zone = useTimeZone()
  const pause = usePauseJob(job)
  const now = useRunNow(job)
  const params = { id: job.id }
  return (
    <TableRow className={cn('relative', !job.enabled && 'opacity-60')}>
      <TableCell>
        <Link
          to="/cron/$id"
          params={params}
          className="flex items-center gap-2 font-medium after:absolute after:inset-0 hover:underline"
        >
          <JobTypeIcon type={job.type} />
          {job.name}
        </Link>
      </TableCell>
      <TableCell>
        <code className="font-mono text-caption">{job.schedule}</code>
      </TableCell>
      <TableCell>
        <JobStatusBadge job={job} />
      </TableCell>
      <TableCell className="text-muted-foreground">
        {job.last_run ? relative(job.last_run.started_at) : 'Never'}
      </TableCell>
      <TableCell className="text-muted-foreground">{nextRunText(job.next_run, zone)}</TableCell>
      <TableCell>
        <div className="relative z-10 flex items-center justify-end gap-1">
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={pause.toggle}
            disabled={pause.busy}
            aria-label={job.enabled ? `Pause ${job.name}` : `Resume ${job.name}`}
          >
            {job.enabled ? <Pause /> : <Play />}
          </Button>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={now.run}
            disabled={now.busy}
            aria-label={`Run ${job.name} now`}
          >
            <RefreshCw />
          </Button>
          <ChevronRight className="size-4 text-muted-foreground" aria-hidden="true" />
        </div>
      </TableCell>
    </TableRow>
  )
}

export function CronPage() {
  const query = useQuery(cronJobsQuery)
  const client = useQueryClient()
  const navigate = useNavigate()
  const [creating, setCreating] = useState(false)
  const jobs = query.data ?? []

  return (
    <>
      <PageHeader
        title="Cron Jobs"
        description="Periodic tasks: shell commands and agent sessions on a schedule."
        actions={
          <div className="flex gap-2">
            <Button
              variant="outline"
              onClick={() => void client.invalidateQueries({ queryKey: cronJobsQuery.queryKey })}
              disabled={query.isFetching}
            >
              <RefreshCw className={query.isFetching ? 'animate-spin' : undefined} />
              Refresh
            </Button>
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus />
              New Job
            </Button>
          </div>
        }
      />
      <CronJobDialog
        open={creating}
        onOpenChange={setCreating}
        onSaved={(job) => void navigate({ to: '/cron/$id', params: { id: job.id } })}
      />
      {query.isPending ? (
        <p className="text-body-sm text-muted-foreground">Loading cron jobs…</p>
      ) : !query.data ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : jobs.length === 0 ? (
        <Card>
          <EmptyState icon={Calendar} title="No cron jobs">
            Create a job to run shell commands or agent sessions on a schedule.
          </EmptyState>
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <Table>
            <TableHeader>
              <TableRow className="hover:bg-transparent">
                <TableHead>Name</TableHead>
                <TableHead>Schedule</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Last Run</TableHead>
                <TableHead>Next Run</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {jobs.map((job) => (
                <JobRow key={job.id} job={job} />
              ))}
            </TableBody>
          </Table>
        </Card>
      )}
    </>
  )
}
