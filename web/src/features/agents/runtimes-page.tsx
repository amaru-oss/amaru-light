import { useQuery } from '@tanstack/react-query'
import { Check, LoaderCircle, Pencil, Plus, RefreshCw, Terminal, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { runtimesQuery } from '@/lib/api/queries'
import { useDeleteRuntime, useRenameRuntime, useSaveRuntime } from '@/lib/api/config-queries'
import type { AvailableRuntime, Runtime } from '@/lib/api/types'
import { isRuntimeName, UNATTENDED } from '@/lib/setup'
import { AccountWizard } from './account-wizard'
import { Field } from './field'
import { RuntimeCard } from './runtime-card'
import { RuntimeWizard } from './runtime-wizard'

function Available({ runtime: r }: { runtime: AvailableRuntime }) {
  const add = useSaveRuntime()
  return (
    <RuntimeCard runtime={r}>
      <p className="text-label font-normal text-muted-foreground">
        Not a runtime yet. Add it to run agents on it at once.
      </p>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="primary"
          disabled={add.isPending}
          onClick={() =>
            add.mutate(
              { name: r.name, driver: r.driver, args: UNATTENDED[r.driver] },
              {
                onSuccess: () => toast.success(`Added ${r.name}`),
                onError: (e) => toast.error(`Could not add ${r.name}`, errorText(e)),
              },
            )
          }
        >
          <Plus />
          Add runtime
        </Button>
      </div>
    </RuntimeCard>
  )
}

function usedBy(r: Runtime): string[] {
  return [...r.used_by.projects, ...r.used_by.profiles.map((p) => `profile ${p}`)]
}

/** Rename a runtime: projects, profiles, accounts and tickets follow. */
function Rename({ runtime: r }: { runtime: Runtime }) {
  const rename = useRenameRuntime(r.name)
  const [open, setOpen] = useState(false)
  const [name, setName] = useState(r.name)
  const [error, setError] = useState<string | null>(null)
  const next = name.trim()
  const submit = () => {
    if (!isRuntimeName(next)) {
      return setError('A name is lowercase letters, digits, - and _, starting with a letter.')
    }
    rename.mutate(next, {
      onSuccess: () => {
        toast.success(`Renamed ${r.name} to ${next}`)
        setOpen(false)
      },
      onError: (e) => setError(errorText(e)),
    })
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        setOpen(o)
        setName(r.name)
        setError(null)
      }}
    >
      <DialogTrigger asChild>
        <Button size="sm" variant="ghost">
          <Pencil />
          Rename
        </Button>
      </DialogTrigger>
      <DialogContent>
        <form
          className="contents"
          onSubmit={(e) => {
            e.preventDefault()
            submit()
          }}
        >
          <DialogHeader>
            <DialogTitle>Rename {r.name}</DialogTitle>
            <DialogDescription>
              Its accounts, and the projects, profiles and tickets that use it, follow. Refused
              while a ticket works on it.
            </DialogDescription>
          </DialogHeader>
          <Field id={`rename-${r.name}`} label="Name">
            <Input
              id={`rename-${r.name}`}
              value={name}
              autoComplete="off"
              onChange={(e) => {
                setError(null)
                setName(e.target.value)
              }}
            />
          </Field>
          {error ? (
            <p role="alert" className="text-label text-destructive">
              {error}
            </p>
          ) : null}
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              type="submit"
              variant="primary"
              disabled={!next || next === r.name || rename.isPending}
            >
              {rename.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
              Rename
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Rename and delete a runtime. */
function Manage({ runtime: r }: { runtime: Runtime }) {
  const remove = useDeleteRuntime(r.name)
  const users = usedBy(r)
  return (
    <span className="flex items-center justify-end gap-2">
      <Rename runtime={r} />
      <Confirm
        title={`Delete ${r.name}?`}
        description={
          users.length
            ? `It is used by ${users.join(', ')}; the daemon refuses until they use another.`
            : 'Projects and profiles can no longer choose it. The CLI stays installed.'
        }
        confirm="Delete"
        destructive
        onConfirm={() =>
          remove.mutate(undefined, {
            onSuccess: () => toast.success(`Deleted ${r.name}`),
            onError: (e) => toast.error(`Could not delete ${r.name}`, errorText(e)),
          })
        }
        trigger={
          <Button size="sm" variant="ghost" disabled={remove.isPending}>
            <Trash2 />
            Delete runtime
          </Button>
        }
      />
    </span>
  )
}

export function RuntimesPage() {
  const runtimes = useQuery(runtimesQuery)
  const [adding, setAdding] = useState(false)
  const [account, setAccount] = useState<string | null>(null)
  if (runtimes.isPending) {
    return (
      <div className="flex flex-col gap-4">
        <Skeleton className="h-36" />
        <Skeleton className="h-36" />
      </div>
    )
  }
  if (!runtimes.data) {
    return <ErrorState error={runtimes.error} retry={() => void runtimes.refetch()} />
  }
  const { configured, available } = runtimes.data
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap justify-end gap-2">
        <Button variant="primary" onClick={() => setAdding(true)}>
          <Plus />
          Add runtime
        </Button>
        {adding ? (
          <RuntimeWizard
            open
            onOpenChange={setAdding}
            onAddAccount={(name) => {
              setAdding(false)
              setAccount(name)
            }}
          />
        ) : null}
        {account ? (
          <AccountWizard
            open
            onOpenChange={(o) => setAccount(o ? account : null)}
            runtimes={configured}
            runtime={account}
          />
        ) : null}
        <Button
          variant="outline"
          disabled={runtimes.isFetching}
          onClick={() =>
            void runtimes
              .refetch()
              .then((r) => (r.error ? toast.error('Could not check', errorText(r.error)) : null))
          }
        >
          <RefreshCw className={runtimes.isFetching ? 'animate-spin' : undefined} />
          Check again
        </Button>
      </div>
      {configured.length ? (
        configured.map((r) => (
          <div key={r.name} className="flex flex-col gap-1">
            <Manage runtime={r} />
            <RuntimeCard runtime={r} />
          </div>
        ))
      ) : (
        <Card>
          <EmptyState icon={Terminal} title="No runtime yet" />
        </Card>
      )}
      {available.length ? (
        <section className="flex flex-col gap-3" aria-labelledby="available-runtimes">
          <h2 id="available-runtimes" className="text-control text-muted-foreground">
            Known CLIs
          </h2>
          {available.map((r) => (
            <Available key={r.name} runtime={r} />
          ))}
        </section>
      ) : null}
    </div>
  )
}
