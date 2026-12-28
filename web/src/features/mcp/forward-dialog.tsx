import { LoaderCircle } from 'lucide-react'
import { useId, useState, type FormEvent } from 'react'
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
import type { WanakuForward, WanakuInventory } from '@/lib/api/types'
import { useSaveForward } from '@/lib/api/wanaku-queries'
import { forwardProblem } from '@/lib/wanaku'

const hint = 'text-label font-normal text-muted-foreground'

/** Add a forward by hand, or change where `forward` leads. */
export function ForwardDialog({
  all,
  forward,
  onClose,
}: {
  all: WanakuInventory
  forward?: WanakuForward
  onClose: () => void
}) {
  const id = useId()
  const save = useSaveForward(Boolean(forward))
  const [spec, setSpec] = useState({
    name: forward?.name ?? '',
    address: forward?.address ?? '',
    namespace: forward?.namespace ?? all.namespace,
  })
  const set = (part: Partial<typeof spec>) => setSpec({ ...spec, ...part })
  const problem = forwardProblem(spec, !forward)
  const started = Boolean(spec.name && spec.address)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (problem || save.isPending) return
    save.mutate(spec, {
      onSuccess: (saved) => {
        if (saved.available) toast.success(`Saved ${saved.name}`)
        else {
          toast.error(
            `Saved ${saved.name}, but its server does not answer`,
            `${saved.status ?? 'No answer'}. Wanaku keeps trying.`,
          )
        }
        onClose()
      },
    })
  }
  return (
    <Dialog open onOpenChange={(open) => (open ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{forward ? `Edit ${forward.name}` : 'Add a forward'}</DialogTitle>
          <DialogDescription>
            Wanaku connects to the server and finds its tools, resources and prompts.
          </DialogDescription>
        </DialogHeader>
        <form className="flex flex-col gap-4" onSubmit={submit}>
          {forward ? null : (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor={`${id}-name`}>Name</Label>
              <Input
                id={`${id}-name`}
                value={spec.name}
                autoComplete="off"
                onChange={(e) => set({ name: e.target.value })}
              />
            </div>
          )}
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${id}-address`}>Address</Label>
            <Input
              id={`${id}-address`}
              className="font-mono"
              value={spec.address}
              placeholder="http://host:9000/mcp"
              autoComplete="off"
              aria-describedby={`${id}-address-hint`}
              onChange={(e) => set({ address: e.target.value })}
            />
            <p id={`${id}-address-hint`} className={hint}>
              An HTTP MCP server. If it needs a key, add it on the Servers tab instead, which keeps
              the key in Amaru.
            </p>
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${id}-namespace`}>Namespace</Label>
            <Select value={spec.namespace} onValueChange={(namespace) => set({ namespace })}>
              <SelectTrigger id={`${id}-namespace`} aria-describedby={`${id}-namespace-hint`}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {all.namespaces.map((n) => (
                  <SelectItem key={n} value={n}>
                    {n}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <p id={`${id}-namespace-hint`} className={hint}>
              Agents use the namespace {all.namespace}. They see nothing from the others.
            </p>
          </div>
          {save.error || (started && problem) ? (
            <p role="alert" className="text-label text-destructive">
              {save.error ? errorText(save.error) : problem}
            </p>
          ) : null}
          <DialogFooter>
            <Button onClick={onClose}>Cancel</Button>
            <Button type="submit" variant="primary" disabled={Boolean(problem) || save.isPending}>
              {save.isPending ? <LoaderCircle className="animate-spin" /> : null}
              {forward ? 'Save changes' : 'Add forward'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
