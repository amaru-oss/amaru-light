import { useQuery } from '@tanstack/react-query'
import { LoaderCircle } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { toast } from '@/components/ui/toast'
import { useProject } from '@/features/projects/project-context'
import { mappingsQuery, useSetMappings, workflowsQuery } from '@/lib/api/workflow-queries'
import type { Item, Mapping } from '@/lib/api/workflow-types'
import { fromAssignment, toAssignment } from '@/lib/workflows'

/** The label of the row for the rest of an item type: no row with a label has it. */
const ANY = ''

const THINGS: Record<Item, string> = {
  issue: 'issues',
  pull_request: 'pull requests to review',
  backport: 'pull requests to backport',
  broken_build: 'broken builds',
}

/** Offers to run a workflow that was just published where the project runs another. */
function Offer({
  id,
  name,
  item,
  mappings,
  onClose,
}: {
  id: string
  name: string
  item: Item
  mappings: Mapping[]
  onClose: () => void
}) {
  const { project } = useProject()
  const flows = useQuery(workflowsQuery(project.repo))
  const save = useSetMappings(project.repo)
  const [chosen, setChosen] = useState<string[]>([])
  const [refused, setRefused] = useState<string | null>(null)
  const now = toAssignment(mappings)
  const rows = [
    ...now.rows.filter((r) => r.item === item),
    { item, label: ANY, workflow_id: now.any[item] },
  ]
  const things = THINGS[item]
  const nameOf = (flow: string) => flows.data?.find((f) => f.id === flow)?.name ?? flow

  const submit = async () => {
    const takes = (r: Mapping) => r.item === item && chosen.includes(r.label)
    const next = {
      rows: now.rows.map((r) => (takes(r) ? { ...r, workflow_id: id } : r)),
      any: chosen.includes(ANY) ? { ...now.any, [item]: id } : now.any,
    }
    try {
      await save.mutateAsync(fromAssignment(next))
      toast.success(`${name} is in use`, 'New tickets run it; running ones keep theirs.')
      onClose()
    } catch (error) {
      setRefused(errorText(error))
    }
  }

  return (
    <Dialog open onOpenChange={(open) => (open ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Use {name} now?</DialogTitle>
          <DialogDescription>
            It is published, and nothing runs it yet. Choose the {things} it takes over. The labels
            stay as they are, and the Workflows tab can change this later.
          </DialogDescription>
        </DialogHeader>
        <ul className="flex flex-col gap-3">
          {rows.map((r, i) => (
            <li key={r.label} className="flex items-start gap-2">
              <Checkbox
                id={`use-${i}`}
                className="mt-0.5"
                checked={chosen.includes(r.label)}
                onCheckedChange={(on) =>
                  setChosen((c) => (on ? [...c, r.label] : c.filter((l) => l !== r.label)))
                }
              />
              <Label htmlFor={`use-${i}`} className="flex flex-col items-start gap-0.5">
                <span>
                  {r.label === ANY
                    ? rows.length > 1
                      ? `All other ${things}`
                      : `All ${things}`
                    : item === 'broken_build'
                      ? `Those of ${r.label}`
                      : `Those labelled ${r.label}`}
                </span>
                <span className="text-label font-normal text-muted-foreground">
                  Now: {nameOf(r.workflow_id)}
                </span>
              </Label>
            </li>
          ))}
        </ul>
        {refused ? (
          <p role="alert" className="text-label text-destructive">
            {refused}
          </p>
        ) : null}
        <DialogFooter>
          <Button onClick={onClose}>Not now</Button>
          <Button
            variant="primary"
            disabled={chosen.length === 0 || save.isPending}
            onClick={() => void submit()}
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : null}
            Use it
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** The offer, unless the project already runs the workflow. */
export function UseWorkflowDialog(props: {
  id: string
  name: string
  item: Item
  onClose: () => void
}) {
  const { project } = useProject()
  const mappings = useQuery(mappingsQuery(project.repo))
  if (!mappings.data || mappings.data.some((m) => m.workflow_id === props.id)) return null
  return <Offer {...props} mappings={mappings.data} />
}
