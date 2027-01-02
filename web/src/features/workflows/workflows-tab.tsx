import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import {
  Archive,
  Copy,
  Ellipsis,
  Lock,
  Pencil,
  PencilLine,
  Play,
  Plus,
  Tag,
  Workflow as WorkflowIcon,
} from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { useProject } from '@/features/projects/project-context'
import {
  activeRunsQuery,
  mappingsQuery,
  useArchiveWorkflow,
  workflowsQuery,
} from '@/lib/api/workflow-queries'
import type { Workflow } from '@/lib/api/workflow-types'
import { relative, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { assignedTo } from '@/lib/workflows'
import { AssignmentCard } from './assignment-card'
import { DispatchRulesCard } from './dispatch-rules-card'
import { NewWorkflowDialog } from './new-workflow-dialog'
import { RenameWorkflowDialog } from './rename-workflow-dialog'
import { StartRunDialog } from './start-run-dialog'

type RowAction = 'duplicate' | 'rename' | 'archive'

function WorkflowRow({
  flow,
  assigned,
  running,
  onAction,
}: {
  flow: Workflow
  assigned: ReturnType<typeof assignedTo>
  running: number
  onAction: (action: RowAction) => void
}) {
  const zone = useTimeZone()
  const { owner, name } = useProject()
  const Icon = flow.builtin ? Lock : WorkflowIcon
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-border px-4 py-3 first:border-t-0 sm:flex-nowrap">
      <Icon
        className="size-[18px] shrink-0 text-primary"
        aria-label={flow.builtin ? 'Built in: copy it to change it' : undefined}
        aria-hidden={flow.builtin ? undefined : true}
      />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <Link
          to="/projects/$owner/$name/workflows/$id"
          params={{ owner, name, id: flow.id }}
          className="truncate text-control font-semibold text-foreground hover:underline"
        >
          {flow.name}
        </Link>
        {flow.description ? (
          <p className="truncate text-label text-muted-foreground">{flow.description}</p>
        ) : null}
      </div>
      <div className="flex shrink-0 flex-wrap gap-1.5">
        {flow.published ? (
          <Badge tone="primary">v{flow.published} published</Badge>
        ) : (
          <Badge tone="muted">Not published</Badge>
        )}
        {flow.draft ? (
          <Badge tone="warning">
            <Pencil aria-hidden="true" />
            draft v{flow.draft}
          </Badge>
        ) : null}
      </div>
      <div className="flex w-56 shrink-0 flex-wrap gap-1.5">
        {assigned.map((a) => (
          <Badge key={a.text} tone={a.any ? 'primary' : 'neutral'}>
            <Tag aria-hidden="true" />
            {a.text}
          </Badge>
        ))}
      </div>
      <Link
        to="/projects/$owner/$name/workflows/$id/runs"
        params={{ owner, name, id: flow.id }}
        className="w-20 shrink-0 text-label text-muted-foreground hover:text-foreground hover:underline"
      >
        {running} running
      </Link>
      <span
        className="w-16 shrink-0 text-label text-muted-foreground"
        title={flow.builtin ? undefined : stamp(flow.updated_at, zone)}
      >
        {flow.builtin ? '—' : relative(flow.updated_at)}
      </span>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button size="icon-sm" variant="ghost" aria-label={`More for ${flow.name}`}>
            <Ellipsis />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={() => onAction('duplicate')}>
            <Copy />
            Duplicate
          </DropdownMenuItem>
          {flow.builtin ? null : (
            <>
              <DropdownMenuItem onSelect={() => onAction('rename')}>
                <PencilLine />
                Rename
              </DropdownMenuItem>
              <DropdownMenuItem destructive onSelect={() => onAction('archive')}>
                <Archive />
                Archive
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </li>
  )
}

function WorkflowsCard() {
  const { project } = useProject()
  const flows = useQuery(workflowsQuery(project.repo))
  const mappings = useQuery(mappingsQuery(project.repo))
  const active = useQuery(activeRunsQuery(project.repo))
  const archive = useArchiveWorkflow()
  const [creating, setCreating] = useState(false)
  const [starting, setStarting] = useState(false)
  const [acting, setActing] = useState<{ action: RowAction; flow: Workflow } | null>(null)
  const list = (flows.data ?? []).filter((f) => !f.archived)
  const running = (id: string) => active.data?.runs.filter((r) => r.workflow_id === id).length ?? 0

  const archiveIt = async (flow: Workflow) => {
    try {
      await archive.mutateAsync(flow.id)
      toast.success(`Archived ${flow.name}`)
    } catch (error) {
      toast.error(`Could not archive ${flow.name}`, errorText(error))
    }
  }

  return (
    <Card>
      <CardHeader className="flex-row flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-64 flex-1 flex-col gap-1">
          <CardTitle>Workflows</CardTitle>
          <CardDescription>
            Built in, shared, and this project&apos;s own. Editing makes a draft; publishing freezes
            a version.
          </CardDescription>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={() => setStarting(true)}>
            <Play />
            Run on an issue
          </Button>
          <Button size="sm" variant="primary" onClick={() => setCreating(true)}>
            <Plus />
            New workflow
          </Button>
        </div>
      </CardHeader>
      {flows.isError ? (
        <ErrorState error={flows.error} retry={() => void flows.refetch()} />
      ) : !flows.data ? (
        <Skeleton className="m-5 h-32" />
      ) : list.length === 0 ? (
        <EmptyState icon={WorkflowIcon} title="No workflows yet">
          Create one to give this project its own steps.
        </EmptyState>
      ) : (
        <ul aria-label="Workflows" className="flex flex-col border-t border-border">
          {list.map((f) => (
            <WorkflowRow
              key={f.id}
              flow={f}
              assigned={assignedTo(f.id, mappings.data ?? [])}
              running={running(f.id)}
              onAction={(action) => setActing({ action, flow: f })}
            />
          ))}
        </ul>
      )}
      <NewWorkflowDialog open={creating} onOpenChange={setCreating} workflows={list} />
      {acting?.action === 'duplicate' ? (
        <NewWorkflowDialog
          key={acting.flow.id}
          open
          onOpenChange={(open) => (open ? null : setActing(null))}
          workflows={list}
          from={acting.flow.id}
        />
      ) : null}
      {acting?.action === 'rename' ? (
        <RenameWorkflowDialog
          key={acting.flow.id}
          workflow={acting.flow}
          onOpenChange={(open) => (open ? null : setActing(null))}
        />
      ) : null}
      <Confirm
        open={acting?.action === 'archive'}
        onOpenChange={(open) => (open ? null : setActing(null))}
        title={`Archive ${acting?.flow.name ?? ''}?`}
        description="It leaves the list and no new run can start on it. Runs going on it finish on their version. A workflow in the assignment cannot be archived."
        confirm="Archive"
        destructive
        onConfirm={() => {
          if (acting) void archiveIt(acting.flow)
        }}
      />
      {starting ? <StartRunDialog onOpenChange={setStarting} /> : null}
    </Card>
  )
}

/** What the project runs on what comes in, or why that cannot show. */
function Assigned() {
  const { project } = useProject()
  const flows = useQuery(workflowsQuery(project.repo))
  const mappings = useQuery(mappingsQuery(project.repo))
  if (mappings.isError) {
    return (
      <Card>
        <ErrorState error={mappings.error} retry={() => void mappings.refetch()} />
      </Card>
    )
  }
  // The list below says what is wrong with the workflows.
  if (flows.isError) return null
  if (!flows.data || !mappings.data) return <Skeleton className="h-48" />
  return (
    <AssignmentCard
      key={project.repo}
      workflows={flows.data.filter((f) => !f.archived)}
      mappings={mappings.data}
    />
  )
}

/**
 * Which workflow runs what, which pull requests the project adopts, and the
 * project's workflows. Runs belong to their tickets.
 */
export function WorkflowsTab() {
  return (
    <div className="flex flex-col gap-6">
      <Assigned />
      <DispatchRulesCard />
      <WorkflowsCard />
    </div>
  )
}
