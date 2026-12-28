import { Check, LoaderCircle, Plus, Puzzle, Search, ShieldCheck } from 'lucide-react'
import { useId, useState, type FormEvent } from 'react'
import { Callout, errorText } from '@/components/app/page'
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
import { toast } from '@/components/ui/toast'
import { useAddMarketplace, usePreviewMarketplace } from '@/lib/api/plugin-queries'
import type { MarketplacePreview } from '@/lib/api/plugin-types'

function Preview({ found }: { found: MarketplacePreview }) {
  const count = found.plugins.length
  return (
    <div className="flex flex-col gap-3 rounded-md border border-border p-3">
      <output className="flex items-center gap-2 text-body-sm text-success">
        <Check className="size-4" aria-hidden="true" />
        Found an index with {count} {count === 1 ? 'plugin' : 'plugins'}
      </output>
      <ul className="flex max-h-60 flex-col gap-2 overflow-y-auto" aria-label="Its plugins">
        {found.plugins.map(({ manifest: m }) => (
          <li key={m.id} className="flex items-center gap-2 text-body-sm">
            <Puzzle className="size-4 text-muted-foreground" aria-hidden="true" />
            {m.name}
            <span className="font-mono text-label font-normal text-muted-foreground">
              {m.version}
            </span>
          </li>
        ))}
        {found.problems.map((p) => (
          <li key={p} className="text-label font-normal text-warning">
            Left out: {p}
          </li>
        ))}
      </ul>
    </div>
  )
}

/** Look at the index of a repository, then add it. */
export function AddMarketplaceDialog({
  onAdded,
  onClose,
}: {
  onAdded: () => void
  onClose: () => void
}) {
  const id = useId()
  const [repo, setRepo] = useState('')
  const preview = usePreviewMarketplace()
  const add = useAddMarketplace()
  // What was found is about the text it was asked for.
  const found = preview.variables === repo ? preview.data : undefined
  const error = add.error ?? (preview.variables === repo ? preview.error : null)
  const pending = preview.isPending || add.isPending
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!repo.trim() || pending) return
    if (!found) return preview.mutate(repo)
    add.mutate(found.repo, {
      onSuccess: (m) => {
        toast.success(`Added ${m.repo}`)
        onAdded()
      },
    })
  }
  return (
    <Dialog open onOpenChange={(open) => (open ? null : onClose())}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>Add marketplace</DialogTitle>
          <DialogDescription>
            A GitHub repository with an Amaru plugin index. Amaru reads the index and lists its
            plugins. It installs nothing.
          </DialogDescription>
        </DialogHeader>
        <form className="flex flex-col gap-4" onSubmit={submit}>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={id}>GitHub repository</Label>
            <Input
              id={id}
              className="font-mono"
              placeholder="owner/name"
              autoComplete="off"
              value={repo}
              onChange={(e) => {
                setRepo(e.target.value)
                add.reset()
              }}
            />
          </div>
          {found ? <Preview found={found} /> : null}
          {error ? (
            <p role="alert" className="text-label text-destructive">
              {errorText(error)}
            </p>
          ) : null}
          <Callout tone="warning" icon={ShieldCheck}>
            Anyone who can push to this repository can offer you plugins. You still approve each
            one, and each update.
          </Callout>
          <DialogFooter>
            <Button variant="ghost" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={!repo.trim() || pending}>
              {pending ? <LoaderCircle className="animate-spin" /> : found ? <Plus /> : <Search />}
              {found ? 'Add marketplace' : 'Read its index'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
