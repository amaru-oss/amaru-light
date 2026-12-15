import { useQuery } from '@tanstack/react-query'
import { Check, LoaderCircle } from 'lucide-react'
import { useState } from 'react'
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
import { toast } from '@/components/ui/toast'
import { infoQuery, useAccountProjects } from '@/lib/api/queries'
import { goneRepos } from '@/lib/agents'
import type { Account } from '@/lib/api/types'
import { ProjectScopePicker, scopeReady } from './project-scope-picker'

/**
 * Where profiles signed in with an account may run. The daemon refuses a
 * change that takes the account from a project whose fallback or reviewer
 * agent signs in with it, and says which. A project removed since stays in
 * the list, marked, until it is unticked.
 */
export function AccountProjectsDialog({
  account: a,
  onOpenChange,
}: {
  account: Account
  onOpenChange: (open: boolean) => void
}) {
  const repos = (useQuery(infoQuery).data?.projects ?? []).map((p) => p.repo)
  const [scope, setScope] = useState<string[] | null>(a.projects?.length ? a.projects : null)
  // Projects removed since keep their row, so they can be unticked.
  const gone = goneRepos(a.projects, repos)
  const save = useAccountProjects(a.id)
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90dvh] max-w-lg overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Projects for {a.name}</DialogTitle>
          <DialogDescription>Where profiles signed in with this account may run.</DialogDescription>
        </DialogHeader>
        <ProjectScopePicker
          repos={repos}
          gone={gone}
          value={scope}
          disabled={save.isPending}
          onChange={(next) => {
            save.reset()
            setScope(next)
          }}
        />
        {save.error ? (
          <Callout tone="warning" title="Not saved">
            {errorText(save.error)}
          </Callout>
        ) : null}
        <DialogFooter className="sm:justify-between">
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            variant="primary"
            disabled={save.isPending || !scopeReady(scope)}
            onClick={() =>
              save.mutate(scope ?? [], {
                onSuccess: () => {
                  toast.success(`Saved where ${a.name} may run`)
                  onOpenChange(false)
                },
              })
            }
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
