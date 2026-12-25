import { LoaderCircle, Plus, Trash2 } from 'lucide-react'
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
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { useProject } from '@/features/projects/project-context'
import { useSetMappings } from '@/lib/api/workflow-queries'
import type { Mapping, Workflow } from '@/lib/api/workflow-types'
import { DEFAULT_WORKFLOW, fallbackOf } from '@/lib/workflows'

function WorkflowSelect({
  value,
  onChange,
  workflows,
  label,
  id,
  className,
}: {
  value: string
  onChange: (value: string) => void
  workflows: Workflow[]
  label: string
  id?: string
  className?: string
}) {
  return (
    <Select value={value} onValueChange={onChange}>
      <SelectTrigger id={id} aria-label={label} className={className}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {workflows.map((w) => (
          <SelectItem
            key={w.id}
            value={w.id}
            disabled={!w.published}
            description={w.published ? `v${w.published}` : 'Not published yet'}
          >
            {w.name}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}

/** Which workflow runs the project's tickets, by label. */
export function MappingDialog({
  open,
  onOpenChange,
  workflows,
  mappings,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  workflows: Workflow[]
  mappings: Mapping[]
}) {
  const { project } = useProject()
  const save = useSetMappings(project.repo)
  const [fallback, setFallback] = useState(fallbackOf(mappings))
  const [rows, setRows] = useState(mappings.filter((m) => m.label))
  const [refused, setRefused] = useState<string | null>(null)
  const update = (i: number, next: Partial<Mapping>) =>
    setRows((list) => list.map((r, j) => (j === i ? { ...r, ...next } : r)))

  const submit = async () => {
    const labelled = rows.map((r) => ({ ...r, label: r.label.trim() })).filter((r) => r.label)
    const all =
      fallback === DEFAULT_WORKFLOW ? labelled : [{ label: '', workflow_id: fallback }, ...labelled]
    try {
      await save.mutateAsync(all)
      toast.success('Saved the labels', 'New tickets pick their workflow by them.')
      onOpenChange(false)
    } catch (error) {
      setRefused(errorText(error))
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>Workflows by label</DialogTitle>
          <DialogDescription>
            A new ticket runs the workflow of its first mapped label, or the default. The labels of
            a pull request to review pick only a workflow that reviews, and those of an issue any
            other. Runs keep the version they started with.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="map-default">Default</Label>
            <WorkflowSelect
              id="map-default"
              value={fallback}
              onChange={setFallback}
              workflows={workflows}
              label="Default workflow"
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label>By label</Label>
            <datalist id="map-labels">
              {project.labels.map((l) => (
                <option key={l} value={l}>
                  {l}
                </option>
              ))}
            </datalist>
            {rows.map((r, i) => (
              <div key={i} className="flex items-center gap-2">
                <Input
                  aria-label={`Label ${i + 1}`}
                  list="map-labels"
                  placeholder="label"
                  className="w-40 font-mono"
                  value={r.label}
                  onChange={(e) => update(i, { label: e.target.value })}
                />
                <WorkflowSelect
                  value={r.workflow_id}
                  onChange={(workflow_id) => update(i, { workflow_id })}
                  workflows={workflows}
                  className="min-w-0 flex-1"
                  label={`Workflow for label ${r.label || i + 1}`}
                />
                <Button
                  size="icon-sm"
                  variant="ghost"
                  aria-label={`Remove label ${r.label || i + 1}`}
                  onClick={() => setRows((list) => list.filter((_, j) => j !== i))}
                >
                  <Trash2 />
                </Button>
              </div>
            ))}
            <Button
              size="sm"
              variant="ghost"
              className="self-start"
              onClick={() =>
                setRows((list) => [...list, { label: '', workflow_id: DEFAULT_WORKFLOW }])
              }
            >
              <Plus />
              Add a label
            </Button>
          </div>
          {refused ? (
            <p role="alert" className="text-label text-destructive">
              {refused}
            </p>
          ) : null}
        </div>
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" disabled={save.isPending} onClick={() => void submit()}>
            {save.isPending ? <LoaderCircle className="animate-spin" /> : null}
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
