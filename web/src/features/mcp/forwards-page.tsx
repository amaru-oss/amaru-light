import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import {
  CircleAlert,
  CircleCheck,
  LoaderCircle,
  MoreHorizontal,
  Network,
  Pencil,
  Plug,
  Plus,
  RefreshCw,
  Trash2,
} from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import type { WanakuForward, WanakuInventory } from '@/lib/api/types'
import { useDeleteForward, useRefreshForward, wanakuQuery } from '@/lib/api/wanaku-queries'
import { cn } from '@/lib/utils'
import { offered } from '@/lib/wanaku'
import { ForwardDialog } from './forward-dialog'
import { SearchField } from '@/components/app/search-field'

function Actions({ forward: f, onEdit }: { forward: WanakuForward; onEdit: () => void }) {
  const [deleting, setDeleting] = useState(false)
  const refresh = useRefreshForward(f.name)
  const remove = useDeleteForward(f.name)
  const pending = refresh.isPending || remove.isPending
  const doRefresh = () =>
    refresh.mutate(undefined, {
      onSuccess: (now) =>
        now.available
          ? toast.success(`Refreshed ${f.name}`)
          : toast.error(`The server of ${f.name} does not answer`, now.status ?? undefined),
      onError: (e) => toast.error(`Could not refresh ${f.name}`, errorText(e)),
    })
  const doRemove = () =>
    remove.mutate(undefined, {
      onSuccess: () => toast.success(`Deleted ${f.name}`),
      onError: (e) => toast.error(`Could not delete ${f.name}`, errorText(e)),
    })
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={`Actions of ${f.name}`}
            disabled={pending}
          >
            {pending ? <LoaderCircle className="animate-spin" /> : <MoreHorizontal />}
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={doRefresh}>
            <RefreshCw />
            Refresh
          </DropdownMenuItem>
          {f.managed ? (
            <DropdownMenuItem asChild>
              <Link to="/mcp/servers/$id" params={{ id: f.name }}>
                <Plug />
                Open its MCP server
              </Link>
            </DropdownMenuItem>
          ) : (
            <>
              <DropdownMenuItem onSelect={onEdit}>
                <Pencil />
                Edit
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem destructive onSelect={() => setDeleting(true)}>
                <Trash2 />
                Delete
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
      <Confirm
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${f.name}?`}
        description="Agents lose its tools, resources and prompts at once."
        confirm="Delete"
        destructive
        onConfirm={doRemove}
      />
    </>
  )
}

function Row({
  forward: f,
  all,
  onEdit,
}: {
  forward: WanakuForward
  all: WanakuInventory
  onEdit: () => void
}) {
  return (
    <li className="flex items-center gap-3 border-b border-border px-4 py-3 last:border-b-0">
      <Network className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex flex-wrap items-center gap-2">
          <span className="text-control">{f.name}</span>
          {f.managed ? <Badge tone="primary">From MCP server</Badge> : null}
          {f.namespace === all.namespace ? null : (
            <Badge tone="muted">Not for agents: {f.namespace}</Badge>
          )}
        </span>
        <span className="truncate font-mono text-label font-normal text-muted-foreground">
          {f.address}
        </span>
        {f.status ? (
          <span
            className={cn(
              'text-label font-normal break-words',
              f.available ? 'text-warning' : 'text-destructive',
            )}
          >
            {f.status}
          </span>
        ) : null}
      </div>
      <span className="hidden text-label font-normal text-muted-foreground lg:block">
        {offered(all, f.name)}
      </span>
      {f.available ? (
        <Badge tone="success">
          <CircleCheck aria-hidden="true" />
          Available
        </Badge>
      ) : (
        <Badge tone="destructive">
          <CircleAlert aria-hidden="true" />
          Unavailable
        </Badge>
      )}
      <Actions forward={f} onEdit={onEdit} />
    </li>
  )
}

function Forwards({ all }: { all: WanakuInventory }) {
  const [query, setQuery] = useState('')
  const [dialog, setDialog] = useState<'add' | WanakuForward | null>(null)
  const needle = query.trim().toLowerCase()
  const shown = all.forwards.filter((f) =>
    [f.name, f.address, f.namespace].some((t) => t.toLowerCase().includes(needle)),
  )
  return (
    <>
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <SearchField label="Search forwards" value={query} onChange={setQuery} />
        <Button variant="primary" className="self-start" onClick={() => setDialog('add')}>
          <Plus />
          Add forward
        </Button>
      </div>
      {shown.length ? (
        <Card className="overflow-hidden p-0">
          <ul>
            {shown.map((f) => (
              <Row key={f.name} forward={f} all={all} onEdit={() => setDialog(f)} />
            ))}
          </ul>
        </Card>
      ) : (
        <Card>
          <EmptyState icon={Network} title={needle ? 'No forwards match' : 'No forwards yet'}>
            {needle ? (
              <Button size="sm" variant="outline" onClick={() => setQuery('')}>
                Clear search
              </Button>
            ) : (
              <p>Add an HTTP server on the Servers tab, or a forward by hand.</p>
            )}
          </EmptyState>
        </Card>
      )}
      <p className="text-label font-normal text-muted-foreground">
        Amaru makes a forward for each enabled HTTP server. Change or remove those on the Servers
        tab.
      </p>
      {dialog ? (
        <ForwardDialog
          all={all}
          forward={dialog === 'add' ? undefined : dialog}
          onClose={() => setDialog(null)}
        />
      ) : null}
    </>
  )
}

/** MCP → Forwards: the servers Wanaku passes calls on to. */
export function ForwardsPage() {
  const wanaku = useQuery(wanakuQuery)
  if (wanaku.isPending) return <Skeleton className="h-96" />
  if (!wanaku.data) {
    return <ErrorState error={wanaku.error} retry={() => void wanaku.refetch()} />
  }
  return (
    <>
      {wanaku.isRefetchError ? (
        <ErrorState error={wanaku.error} retry={() => void wanaku.refetch()} />
      ) : null}
      <Forwards all={wanaku.data} />
    </>
  )
}
