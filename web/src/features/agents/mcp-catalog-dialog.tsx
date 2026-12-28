import { useQuery } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { ArrowLeft, Check, ExternalLink, Globe, LoaderCircle, Plus, Terminal } from 'lucide-react'
import { useState } from 'react'
import { ErrorState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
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
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { infoQuery, mcpCatalogQuery, rolesQuery, useAddCatalogServer } from '@/lib/api/queries'
import type { McpCatalogEntry } from '@/lib/api/types'
import { MCP_CATALOG_URL } from '@/lib/mcp'
import { Field } from './field'
import { RoleChecks } from './mcp-server-dialog'

/** A catalog entry; `wanaku`: Wanaku is on, and a stdio entry would reach no agent. */
function EntryCard({
  entry,
  wanaku,
  onAdd,
}: {
  entry: McpCatalogEntry
  wanaku: boolean
  onAdd: () => void
}) {
  const Icon = entry.transport === 'http' ? Globe : Terminal
  return (
    <li className="flex items-start gap-3 rounded-md border border-border p-3">
      <Icon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-control">{entry.name}</span>
          <Badge tone="muted">{entry.transport === 'http' ? 'HTTP' : 'stdio'}</Badge>
          {wanaku && entry.transport === 'stdio' ? (
            <Badge tone="warning" title="Wanaku forwards only HTTP servers">
              Not through Wanaku
            </Badge>
          ) : null}
          {entry.secrets.map((s) => (
            <Badge key={s.name} tone={s.set ? 'success' : s.required ? 'warning' : 'muted'}>
              {s.name}
              {s.required ? '' : ' (optional)'}
            </Badge>
          ))}
        </div>
        <p className="text-body-sm text-muted-foreground">{entry.description}</p>
        <p className="truncate font-mono text-label font-normal text-muted-foreground">
          {entry.address}
        </p>
      </div>
      <div className="flex shrink-0 flex-col items-end gap-1">
        {entry.added ? (
          <Badge tone="success">
            <Check />
            Added
          </Badge>
        ) : (
          <Button size="sm" variant="outline" onClick={onAdd} aria-label={`Add ${entry.name}`}>
            <Plus />
            Add
          </Button>
        )}
        <a
          href={entry.docs_url}
          target="_blank"
          rel="noreferrer"
          className="text-label font-normal text-muted-foreground underline"
        >
          Docs
        </a>
      </div>
    </li>
  )
}

/** The setup step: the secrets the entry reads, and the roles that use it. */
function Setup({
  entry,
  onBack,
  onDone,
  role,
}: {
  entry: McpCatalogEntry
  onBack: () => void
  onDone: (id: string) => void
  role?: string
}) {
  const roles = useQuery(rolesQuery).data ?? []
  const add = useAddCatalogServer()
  const [values, setValues] = useState<Record<string, string>>({})
  const [linked, setLinked] = useState<string[]>(role ? [role] : [])
  const missing = entry.secrets.filter((s) => s.required && !s.set && !values[s.name]?.trim())
  const submit = () =>
    add.mutate(
      {
        key: entry.key,
        secrets: Object.fromEntries(Object.entries(values).filter(([, v]) => v.trim())),
        roles: linked,
      },
      {
        onSuccess: (s) => {
          toast.success(`Added ${s.name}`, 'Test it from its page to see its tools.')
          onDone(s.id)
        },
      },
    )
  return (
    <form
      className="flex flex-col gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        submit()
      }}
    >
      {entry.secrets.length ? (
        <section className="flex flex-col gap-3">
          {entry.secrets.map((s) => (
            <Field
              key={s.name}
              id={`catalog-${s.name}`}
              label={`${s.name}${s.required ? '' : ' (optional)'}`}
              hint={s.set ? `Already set: leave empty to keep it. ${s.help}` : s.help}
            >
              <Input
                id={`catalog-${s.name}`}
                type="password"
                autoComplete="off"
                className="font-mono"
                value={values[s.name] ?? ''}
                onChange={(e) => setValues((v) => ({ ...v, [s.name]: e.target.value }))}
              />
            </Field>
          ))}
          <p className="text-label font-normal text-muted-foreground">
            Saved as secrets. The server names them, and events and logs never show the values.
            Every agent's environment has them.
          </p>
        </section>
      ) : (
        <p className="text-body-sm text-muted-foreground">It needs no secret.</p>
      )}
      {roles.length ? <RoleChecks roles={roles} checked={linked} onChange={setLinked} /> : null}
      {add.error ? (
        <p role="alert" className="text-label text-destructive">
          {errorText(add.error)}
        </p>
      ) : null}
      <DialogFooter>
        <Button variant="ghost" onClick={onBack}>
          <ArrowLeft />
          Back
        </Button>
        <Button type="submit" variant="primary" disabled={missing.length > 0 || add.isPending}>
          {add.isPending ? <LoaderCircle className="animate-spin" /> : <Plus />}
          Add {entry.name}
        </Button>
      </DialogFooter>
    </form>
  )
}

/** Built-in servers, set up in one step; mcpcatalog.dev for the rest. */
export function McpCatalogDialog({
  open,
  onOpenChange,
  onCustom,
  role,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Open the custom server form instead. */
  onCustom: () => void
  role?: string
}) {
  const catalog = useQuery(mcpCatalogQuery)
  const wanaku = Boolean(useQuery(infoQuery).data?.wanaku)
  const navigate = useNavigate()
  const [picked, setPicked] = useState<McpCatalogEntry | null>(null)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] max-w-2xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{picked ? `Set up ${picked.name}` : 'Add from catalog'}</DialogTitle>
          <DialogDescription>
            {picked
              ? picked.description
              : 'Servers Amaru knows how to set up. For others, browse mcpcatalog.dev and paste the install line into a custom server.'}
          </DialogDescription>
        </DialogHeader>
        {picked ? (
          <Setup
            entry={picked}
            role={role}
            onBack={() => setPicked(null)}
            onDone={(id) => {
              onOpenChange(false)
              if (!role) void navigate({ to: '/mcp/servers/$id', params: { id } })
            }}
          />
        ) : (
          <>
            {catalog.isPending ? (
              <Skeleton className="h-64" />
            ) : !catalog.data ? (
              <ErrorState error={catalog.error} retry={() => void catalog.refetch()} />
            ) : (
              <ul className="flex flex-col gap-2" aria-label="Catalog">
                {catalog.data.map((e) => (
                  <EntryCard key={e.key} entry={e} wanaku={wanaku} onAdd={() => setPicked(e)} />
                ))}
              </ul>
            )}
            <DialogFooter className="sm:justify-between">
              <Button variant="ghost" asChild>
                <a href={MCP_CATALOG_URL} target="_blank" rel="noreferrer">
                  <ExternalLink />
                  Browse mcpcatalog.dev
                </a>
              </Button>
              <Button variant="outline" onClick={onCustom}>
                <Plus />
                Add custom server
              </Button>
            </DialogFooter>
          </>
        )}
      </DialogContent>
    </Dialog>
  )
}
