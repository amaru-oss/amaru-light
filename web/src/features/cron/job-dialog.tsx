import { Bot, Check, LoaderCircle, Terminal } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input, Textarea } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { useCreateCronJob, useUpdateCronJob } from '@/lib/api/queries'
import type { CronJob, CronJobSpec } from '@/lib/api/types'
import { describeSchedule, SCHEDULE_HINT, validSchedule } from './schedule'

type JobType = CronJob['type']

const str = (v: unknown) => (typeof v === 'string' ? v : '')

function Hint({ id, children, error }: { id: string; children: string; error?: boolean }) {
  return (
    <p
      id={id}
      className={error ? 'text-caption text-destructive' : 'text-caption text-muted-foreground'}
    >
      {children}
    </p>
  )
}

function Form({ job, onDone }: { job?: CronJob; onDone: (saved: CronJob) => void }) {
  const create = useCreateCronJob()
  const update = useUpdateCronJob(job?.id ?? 0)
  const save = job ? update : create
  const [name, setName] = useState(job?.name ?? '')
  const [schedule, setSchedule] = useState(job?.schedule ?? '0 3 * * *')
  const [type, setType] = useState<JobType>(job?.type ?? 'shell')
  const [command, setCommand] = useState(str(job?.config.command))
  const [prompt, setPrompt] = useState(str(job?.config.prompt))
  const [repo, setRepo] = useState(str(job?.config.repo))
  const [worktree, setWorktree] = useState(job?.config.worktree === true)
  const [enabled, setEnabled] = useState(job?.enabled ?? true)
  const [minutes, setMinutes] = useState(
    String(typeof job?.config.timeout === 'number' ? Math.round(job.config.timeout / 60) : 30),
  )
  const scheduleOk = validSchedule(schedule)
  const work = type === 'shell' ? command : prompt
  const ready = name.trim() && scheduleOk && work.trim() && (type === 'shell' || repo.trim())

  const submit = () => {
    const config: Record<string, unknown> = { ...job?.config }
    delete config.command
    delete config.prompt
    delete config.repo
    delete config.worktree
    if (repo.trim()) config.repo = repo.trim()
    if (repo.trim() && worktree) config.worktree = true
    if (type === 'shell') config.command = command
    else config.prompt = prompt
    const timeout = Number(minutes)
    if (Number.isFinite(timeout) && timeout > 0) config.timeout = Math.round(timeout * 60)
    const spec: CronJobSpec = {
      name: name.trim(),
      schedule: schedule.trim(),
      type,
      config,
      enabled,
    }
    save.mutate(spec, {
      onSuccess: (saved) => {
        toast.success(job ? `Updated ${saved.name}` : `Created ${saved.name}`)
        onDone(saved)
      },
      onError: (e) =>
        toast.error(job ? 'Could not update the job' : 'Could not create the job', errorText(e)),
    })
  }

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        if (ready) submit()
      }}
    >
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="cron-name">Name</Label>
        <Input
          id="cron-name"
          value={name}
          onChange={(e) => setName(e.target.value)}
          aria-describedby="cron-name-hint"
        />
        <Hint id="cron-name-hint">Letters, digits and dashes.</Hint>
      </div>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="cron-schedule">Schedule</Label>
        <Input
          id="cron-schedule"
          value={schedule}
          onChange={(e) => setSchedule(e.target.value)}
          placeholder="0 3 * * *"
          className="font-mono"
          aria-invalid={!scheduleOk}
          aria-describedby="cron-schedule-hint"
        />
        <Hint id="cron-schedule-hint" error={!scheduleOk}>
          {scheduleOk ? describeSchedule(schedule) : SCHEDULE_HINT}
        </Hint>
      </div>
      <div className="flex flex-col gap-1.5">
        <Label id="cron-type">Runs</Label>
        <ToggleGroup
          type="single"
          aria-labelledby="cron-type"
          value={type}
          onValueChange={(v) => v && setType(v as JobType)}
          className="w-fit gap-1 rounded-md bg-muted p-0.5"
        >
          <ToggleGroupItem value="shell" className="data-[state=on]:bg-card">
            <Terminal />
            Shell command
          </ToggleGroupItem>
          <ToggleGroupItem value="session" className="data-[state=on]:bg-card">
            <Bot />
            Agent session
          </ToggleGroupItem>
        </ToggleGroup>
      </div>
      {type === 'shell' ? (
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="cron-command">Command</Label>
          <Input
            id="cron-command"
            value={command}
            onChange={(e) => setCommand(e.target.value)}
            placeholder="amaru clean"
            className="font-mono"
            aria-describedby="cron-command-hint"
          />
          <Hint id="cron-command-hint">
            Runs with sh -c in the project mirror, or the daemon's state folder without a project.
          </Hint>
        </div>
      ) : (
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="cron-prompt">Prompt</Label>
          <Textarea
            id="cron-prompt"
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder="Review all open issues and suggest priorities"
            rows={3}
          />
        </div>
      )}
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="cron-repo">{type === 'shell' ? 'Project (optional)' : 'Project'}</Label>
        <Input
          id="cron-repo"
          value={repo}
          onChange={(e) => setRepo(e.target.value)}
          placeholder="owner/repo"
          className="font-mono"
        />
      </div>
      <div className="flex items-start gap-2.5">
        <Switch
          id="cron-worktree"
          checked={worktree}
          onCheckedChange={setWorktree}
          disabled={!repo.trim()}
        />
        <div className="flex flex-col gap-0.5">
          <Label
            htmlFor="cron-worktree"
            className={repo.trim() ? undefined : 'text-muted-foreground'}
          >
            Own worktree
          </Label>
          <Hint id="cron-worktree-hint">
            A fresh branch cron/&lt;name&gt; from the default branch. Only with a project.
          </Hint>
        </div>
      </div>
      <div className="flex items-start gap-2.5">
        <Switch id="cron-enabled" checked={enabled} onCheckedChange={setEnabled} />
        <div className="flex flex-col gap-0.5">
          <Label htmlFor="cron-enabled">Enabled</Label>
          <Hint id="cron-enabled-hint">
            A paused job keeps its logs and can still be run by hand.
          </Hint>
        </div>
      </div>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="cron-timeout">Timeout (minutes)</Label>
        <Input
          id="cron-timeout"
          type="number"
          min={1}
          value={minutes}
          onChange={(e) => setMinutes(e.target.value)}
          className="w-32"
        />
      </div>
      <DialogFooter>
        <Button type="submit" variant="primary" disabled={!ready || save.isPending}>
          {save.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
          {job ? 'Save' : 'Create'}
        </Button>
      </DialogFooter>
    </form>
  )
}

/** Create a cron job, or edit one. */
export function CronJobDialog({
  job,
  open,
  onOpenChange,
  onSaved,
}: {
  job?: CronJob
  open: boolean
  onOpenChange: (open: boolean) => void
  onSaved?: (job: CronJob) => void
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90dvh] max-w-lg overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{job ? `Edit ${job.name}` : 'New cron job'}</DialogTitle>
          <DialogDescription>
            Runs a shell command or an agent session on a schedule, in UTC.
          </DialogDescription>
        </DialogHeader>
        {open ? (
          <Form
            job={job}
            onDone={(saved) => {
              onOpenChange(false)
              onSaved?.(saved)
            }}
          />
        ) : null}
      </DialogContent>
    </Dialog>
  )
}
