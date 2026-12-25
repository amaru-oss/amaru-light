import { LoaderCircle } from 'lucide-react'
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
import { toast } from '@/components/ui/toast'
import { useRenameWorkflow } from '@/lib/api/workflow-queries'
import type { Workflow } from '@/lib/api/workflow-types'

/** Rename a workflow and change its description; its versions stay as they are. */
export function RenameWorkflowDialog({
  workflow,
  onOpenChange,
}: {
  workflow: Workflow
  onOpenChange: (open: boolean) => void
}) {
  const rename = useRenameWorkflow(workflow.id)
  const [name, setName] = useState(workflow.name)
  const [description, setDescription] = useState(workflow.description)
  const [refused, setRefused] = useState<string | null>(null)

  const save = async () => {
    setRefused(null)
    try {
      await rename.mutateAsync({ name: name.trim(), description: description.trim() })
      toast.success(`Renamed to ${name.trim()}`)
      onOpenChange(false)
    } catch (error) {
      setRefused(errorText(error))
    }
  }

  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Rename {workflow.name}</DialogTitle>
          <DialogDescription>
            Runs and the assignment keep using it under the new name.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-5"
          onSubmit={(e) => {
            e.preventDefault()
            if (name.trim()) void save()
          }}
        >
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="rename-name">Name</Label>
            <Input
              id="rename-name"
              autoComplete="off"
              value={name}
              onChange={(e) => setName(e.target.value)}
              aria-invalid={!name.trim() || refused !== null}
              aria-describedby="rename-error"
            />
            <p id="rename-error" role="alert" className="text-label text-destructive">
              {!name.trim() ? 'Name it.' : (refused ?? '')}
            </p>
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="rename-description">Description</Label>
            <Textarea
              id="rename-description"
              rows={2}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
          </div>
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={!name.trim() || rename.isPending}>
              {rename.isPending ? <LoaderCircle className="animate-spin" /> : null}
              Rename
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
