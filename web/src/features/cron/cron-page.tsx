import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Calendar,
  Clock,
  LoaderCircle,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Terminal,
  Trash2,
  Bot,
} from 'lucide-react'
import { useState } from 'react'
import { EmptyState, ErrorState, errorText, PageHeader } from '@/components/app/page'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import {
  cronJobsQuery,
  cronLogsQuery,
  useCreateCronJob,
  useDeleteCronJob,
  useTriggerCronJob,
  useUpdateCronJob,
} from '@/lib/api/queries'
import type { CronJob, CronJobSpec, CronLog } from '@/lib/api/types'

type JobType = 'shell' | 'session'

function ago(iso: string): string {
  const ms = Date.now() - new Date(iso).getTime()
  const mins = Math.floor(ms / 60_000)
  if (mins < 1) return 'just now'
  if (mins < 60) return `${mins}m ago`
  const hours = Math.floor(mins / 60)
  if (hours < 24) return `${hours}h ago`
  return `${Math.floor(hours / 24)}d ago`
}

function StatusBadge({ job }: { job: CronJob }) {
  if (!job.enabled) return <Badge tone="muted">Disabled</Badge>
  if (!job.last_run) return <Badge tone="info">Pending</Badge>
  if (job.last_run.exit_code === 0) return <Badge tone="info">OK</Badge>
  if (job.last_run.exit_code === null) return <Badge tone="warning">Running</Badge>
  return <Badge tone="warning">Failed ({job.last_run.exit_code})</Badge>
}

function TypeIcon({ type }: { type: JobType }) {
  switch (type) {
    case 'shell':
      return <Terminal className="h-4 w-4 shrink-0 text-muted-foreground" />
    case 'session':
      return <Bot className="h-4 w-4 shrink-0 text-muted-foreground" />
  }
}

function JobFormDialog({
  initial,
  trigger,
  onSave,
  saving,
}: {
  initial?: CronJob
  trigger: React.ReactNode
  onSave: (spec: CronJobSpec) => void
  saving: boolean
}) {
  const [open, setOpen] = useState(false)
  const [name, setName] = useState(initial?.name ?? '')
  const [schedule, setSchedule] = useState(initial?.schedule ?? '0 3 * * *')
  const [jobType, setJobType] = useState<JobType>(initial?.type ?? 'shell')
  const [command, setCommand] = useState((initial?.config.command as string) ?? '')
  const [prompt, setPrompt] = useState((initial?.config.prompt as string) ?? '')
  const [repo, setRepo] = useState((initial?.config.repo as string) ?? '')
  const [worktree, setWorktree] = useState((initial?.config.worktree as boolean) ?? false)
  const [enabled, setEnabled] = useState(initial?.enabled ?? true)

  const submit = () => {
    let config: Record<string, unknown> = {}
    if (repo.trim()) {
      config.repo = repo.trim()
      if (worktree) config.worktree = true
    }
    if (jobType === 'shell') {
      config.command = command
    } else {
      config.prompt = prompt
    }
    onSave({ name: name.trim(), schedule: schedule.trim(), type: jobType, config, enabled })
    setOpen(false)
  }

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>{trigger}</DialogTrigger>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{initial ? 'Edit Job' : 'New Cron Job'}</DialogTitle>
        </DialogHeader>
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cron-name">Name</Label>
            <Input id="cron-name" value={name} onChange={(e) => setName(e.target.value)} />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cron-schedule">Schedule (cron expression)</Label>
            <Input
              id="cron-schedule"
              value={schedule}
              onChange={(e) => setSchedule(e.target.value)}
              placeholder="0 3 * * *"
              className="font-mono"
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cron-type">Type</Label>
            <Select value={jobType} onValueChange={(v) => setJobType(v as JobType)}>
              <SelectTrigger id="cron-type">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="shell">Shell command</SelectItem>
                <SelectItem value="session">Agent session</SelectItem>
              </SelectContent>
            </Select>
          </div>
          {jobType === 'shell' ? (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="cron-command">Command</Label>
              <Input
                id="cron-command"
                value={command}
                onChange={(e) => setCommand(e.target.value)}
                placeholder="amaru clean"
                className="font-mono"
              />
            </div>
          ) : (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="cron-prompt">Prompt</Label>
              <Input
                id="cron-prompt"
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                placeholder="Review all open issues and suggest priorities"
              />
            </div>
          )}
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cron-repo">Project (optional)</Label>
            <Input
              id="cron-repo"
              value={repo}
              onChange={(e) => setRepo(e.target.value)}
              placeholder="owner/repo"
            />
          </div>
          <div className="flex items-center gap-4">
            <div className="flex items-center gap-2">
              <Switch
                id="cron-worktree"
                checked={worktree}
                onCheckedChange={setWorktree}
                disabled={!repo.trim()}
              />
              <Label
                htmlFor="cron-worktree"
                className={repo.trim() ? undefined : 'text-muted-foreground'}
              >
                Worktree
              </Label>
            </div>
            <div className="flex items-center gap-2">
              <Switch id="cron-enabled" checked={enabled} onCheckedChange={setEnabled} />
              <Label htmlFor="cron-enabled">Enabled</Label>
            </div>
          </div>
          <Button onClick={submit} disabled={saving} className="self-end">
            {saving ? <LoaderCircle className="animate-spin" /> : null}
            {initial ? 'Save' : 'Create'}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  )
}

function LogsDialog({ job }: { job: CronJob }) {
  const [open, setOpen] = useState(false)
  const { data: logs } = useQuery({ ...cronLogsQuery(job.id), enabled: open })
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button variant="ghost" size="sm">
          <Clock className="h-4 w-4" />
          Logs
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[80vh] max-w-2xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Logs: {job.name}</DialogTitle>
        </DialogHeader>
        {!logs?.length ? (
          <p className="text-body-sm text-muted-foreground">No logs yet.</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Started</TableHead>
                <TableHead>Exit</TableHead>
                <TableHead>Output</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {logs.map((log: CronLog) => (
                <TableRow key={log.id}>
                  <TableCell className="whitespace-nowrap">{ago(log.started_at)}</TableCell>
                  <TableCell>
                    {log.exit_code === null ? (
                      <LoaderCircle className="h-4 w-4 animate-spin" />
                    ) : log.exit_code === 0 ? (
                      <Badge tone="info">0</Badge>
                    ) : (
                      <Badge tone="warning">{log.exit_code}</Badge>
                    )}
                  </TableCell>
                  <TableCell className="max-w-xs">
                    {log.stdout ? (
                      <pre className="max-h-24 overflow-auto font-mono text-caption whitespace-pre-wrap">
                        {log.stdout}
                      </pre>
                    ) : null}
                    {log.stderr ? (
                      <pre className="max-h-24 overflow-auto font-mono text-caption whitespace-pre-wrap text-destructive">
                        {log.stderr}
                      </pre>
                    ) : null}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </DialogContent>
    </Dialog>
  )
}

function JobRow({ job }: { job: CronJob }) {
  const trigger = useTriggerCronJob(job.id)
  const remove = useDeleteCronJob(job.id)
  const update = useUpdateCronJob(job.id)

  return (
    <TableRow className={job.enabled ? undefined : 'opacity-60'}>
      <TableCell>
        <div className="flex items-center gap-2">
          <TypeIcon type={job.type} />
          <span className="font-medium">{job.name}</span>
        </div>
      </TableCell>
      <TableCell>
        <code className="font-mono text-caption">{job.schedule}</code>
      </TableCell>
      <TableCell>
        <StatusBadge job={job} />
      </TableCell>
      <TableCell className="text-muted-foreground">
        {job.last_run ? ago(job.last_run.started_at) : 'Never'}
      </TableCell>
      <TableCell className="text-right">
        <div className="flex items-center justify-end gap-1">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              const spec = {
                name: job.name,
                schedule: job.schedule,
                type: job.type,
                config: job.config,
                enabled: !job.enabled,
              }
              update.mutate(spec, {
                onSuccess: () =>
                  toast.success(job.enabled ? `Paused ${job.name}` : `Resumed ${job.name}`),
                onError: (e) => toast.error('Could not update the job', errorText(e)),
              })
            }}
            disabled={update.isPending}
            title={job.enabled ? 'Pause' : 'Resume'}
          >
            {job.enabled ? <Pause className="h-4 w-4" /> : <Play className="h-4 w-4" />}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onClick={() =>
              trigger.mutate(undefined, {
                onSuccess: () => toast.success(`Triggered ${job.name}`),
                onError: (e) => toast.error('Could not trigger the job', errorText(e)),
              })
            }
            disabled={trigger.isPending || !job.enabled}
            title="Run now"
          >
            <RefreshCw className="h-4 w-4" />
          </Button>
          <LogsDialog job={job} />
          <JobFormDialog
            initial={job}
            trigger={
              <Button variant="ghost" size="sm">
                Edit
              </Button>
            }
            onSave={(spec) =>
              update.mutate(spec, {
                onSuccess: () => toast.success(`Updated ${spec.name}`),
                onError: (e) => toast.error('Could not update the job', errorText(e)),
              })
            }
            saving={update.isPending}
          />
          <AlertDialog>
            <AlertDialogTrigger asChild>
              <Button variant="ghost" size="sm" title="Delete">
                <Trash2 className="h-4 w-4" />
              </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
              <AlertDialogTitle>Delete {job.name}?</AlertDialogTitle>
              <AlertDialogDescription>
                The job and all its logs will be permanently deleted.
              </AlertDialogDescription>
              <div className="flex justify-end gap-2">
                <AlertDialogCancel>Cancel</AlertDialogCancel>
                <AlertDialogAction
                  destructive
                  onClick={() =>
                    remove.mutate(undefined, {
                      onSuccess: () => toast.success(`Deleted ${job.name}`),
                      onError: (e) => toast.error('Could not delete the job', errorText(e)),
                    })
                  }
                >
                  Delete
                </AlertDialogAction>
              </div>
            </AlertDialogContent>
          </AlertDialog>
        </div>
      </TableCell>
    </TableRow>
  )
}

export function CronPage() {
  const query = useQuery(cronJobsQuery)
  const create = useCreateCronJob()
  const client = useQueryClient()
  const jobs = query.data ?? []

  return (
    <>
      <PageHeader
        title="Cron Jobs"
        description="Periodic tasks: shell commands, agent sessions and workflow runs on a schedule."
        actions={
          <div className="flex gap-2">
            <Button
              variant="outline"
              onClick={() => void client.invalidateQueries({ queryKey: ['cron-jobs'] })}
              disabled={query.isFetching}
            >
              <RefreshCw className={query.isFetching ? 'animate-spin' : undefined} />
              Refresh
            </Button>
            <JobFormDialog
              trigger={
                <Button>
                  <Plus />
                  New Job
                </Button>
              }
              onSave={(spec) =>
                create.mutate(spec, {
                  onSuccess: () => toast.success(`Created ${spec.name}`),
                  onError: (e) => toast.error('Could not create the job', errorText(e)),
                })
              }
              saving={create.isPending}
            />
          </div>
        }
      />
      {query.isPending ? (
        <p className="text-body-sm text-muted-foreground">Loading cron jobs…</p>
      ) : !query.data ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : jobs.length === 0 ? (
        <Card>
          <EmptyState icon={Calendar} title="No cron jobs">
            Create a job to run shell commands, agent sessions or workflows on a schedule.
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
                <TableHead className="text-right">Actions</TableHead>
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
