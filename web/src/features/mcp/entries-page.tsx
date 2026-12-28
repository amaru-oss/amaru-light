import { useQuery } from '@tanstack/react-query'
import { FileText, MessageSquareText, Network, Wrench } from 'lucide-react'
import { useState } from 'react'
import { EmptyState, ErrorState } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import type { WanakuEntry, WanakuKind } from '@/lib/api/types'
import { wanakuQuery } from '@/lib/api/wanaku-queries'
import { cn } from '@/lib/utils'
import { countOf, entryFilter, filterEntries, type EntryFilter } from '@/lib/wanaku'
import { EntryDrawer } from './entry-drawer'
import { EntrySwitch } from './entry-switch'
import { SearchField } from '@/components/app/search-field'

const ICONS = { tools: Wrench, resources: FileText, prompts: MessageSquareText } as const

function Row({
  kind,
  entry: e,
  agents,
  onOpen,
}: {
  kind: WanakuKind
  entry: WanakuEntry
  agents: string
  onOpen: () => void
}) {
  const Icon = ICONS[kind]
  return (
    <li className="flex items-center gap-3 border-b border-border px-4 py-3 transition-colors last:border-b-0 hover:bg-secondary/50">
      <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <button type="button" onClick={onOpen} className="flex min-w-0 flex-1 flex-col text-left">
        <span
          className={cn(
            'max-w-full truncate font-mono text-control',
            e.enabled || 'text-muted-foreground',
          )}
        >
          {e.name}
        </span>
        <span
          className={cn(
            'max-w-full truncate text-label font-normal text-muted-foreground',
            e.uri && 'font-mono',
          )}
        >
          {e.uri ?? (e.description || 'No description')}
        </span>
      </button>
      {e.mime_type ? <Badge className="hidden md:inline-flex">{e.mime_type}</Badge> : null}
      {e.arguments.length ? (
        <span className="hidden gap-1 lg:flex">
          {e.arguments.slice(0, 3).map((a) => (
            <Badge key={a.name} className="font-mono">
              {a.required ? a.name : `${a.name}?`}
            </Badge>
          ))}
          {e.arguments.length > 3 ? <Badge>+{e.arguments.length - 3}</Badge> : null}
        </span>
      ) : null}
      {e.namespace === agents ? null : (
        <Badge tone="muted" className="hidden md:inline-flex">
          Not for agents: {e.namespace}
        </Badge>
      )}
      {e.forward ? (
        <Badge tone="muted" className="hidden sm:inline-flex">
          <Network aria-hidden="true" />
          {e.forward}
        </Badge>
      ) : null}
      <EntrySwitch kind={kind} entry={e} />
    </li>
  )
}

/** In a filter's list, no filter. No forward can be asked for by this name. */
const ALL = '*'

function Filters({
  kind,
  filter,
  forwards,
  onFilter,
}: {
  kind: WanakuKind
  filter: EntryFilter
  forwards: string[]
  onFilter: (filter: EntryFilter) => void
}) {
  const set = (part: Record<string, unknown>) => onFilter(entryFilter({ ...filter, ...part }))
  return (
    <>
      <SearchField label={`Search ${kind}`} value={filter.q ?? ''} onChange={(q) => set({ q })} />
      <div className="flex gap-2">
        <Select
          value={filter.forward ?? ALL}
          onValueChange={(v) => set({ forward: v === ALL ? undefined : v })}
        >
          <SelectTrigger className="sm:w-44" aria-label="Forward">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL}>All forwards</SelectItem>
            {forwards.map((name) => (
              <SelectItem key={name} value={name}>
                {name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Select
          value={filter.state ?? ALL}
          onValueChange={(v) => set({ state: v === ALL ? undefined : v })}
        >
          <SelectTrigger className="sm:w-36" aria-label="State">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL}>On and off</SelectItem>
            <SelectItem value="on">Turned on</SelectItem>
            <SelectItem value="off">Turned off</SelectItem>
          </SelectContent>
        </Select>
      </div>
    </>
  )
}

function Nothing({ kind, onClear }: { kind: WanakuKind; onClear?: () => void }) {
  return (
    <Card>
      <EmptyState icon={ICONS[kind]} title={onClear ? `No ${kind} match` : `No ${kind} yet`}>
        {onClear ? (
          <Button size="sm" variant="outline" onClick={onClear}>
            Clear filters
          </Button>
        ) : (
          <p>They come from the forwards: none of them offers any.</p>
        )}
      </EmptyState>
    </Card>
  )
}

/** MCP → Tools, Resources or Prompts: what the forwards offer, each with a switch. */
export function EntriesPage({
  kind,
  filter,
  onFilter,
}: {
  kind: WanakuKind
  filter: EntryFilter
  onFilter: (filter: EntryFilter) => void
}) {
  const wanaku = useQuery(wanakuQuery)
  const [open, setOpen] = useState<Pick<WanakuEntry, 'name' | 'namespace'> | null>(null)
  if (wanaku.isPending) return <Skeleton className="h-96" />
  if (!wanaku.data) {
    return <ErrorState error={wanaku.error} retry={() => void wanaku.refetch()} />
  }
  const all = wanaku.data
  const entries = all[kind]
  const shown = filterEntries(entries, filter)
  const off = entries.filter((e) => !e.enabled).length
  const opened = entries.find((e) => e.name === open?.name && e.namespace === open.namespace)
  const forwards = [
    ...new Set([...all.forwards.map((f) => f.name), ...(filter.forward ? [filter.forward] : [])]),
  ]
  return (
    <>
      {wanaku.isRefetchError ? (
        <ErrorState error={wanaku.error} retry={() => void wanaku.refetch()} />
      ) : null}
      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-center">
        <Filters kind={kind} filter={filter} forwards={forwards} onFilter={onFilter} />
        <p className="text-label font-normal text-muted-foreground sm:ml-auto" aria-live="polite">
          {shown.length === entries.length ? '' : `${shown.length} of `}
          {countOf(entries.length, kind)}, {off} turned off
        </p>
      </div>
      {shown.length ? (
        <Card className="overflow-hidden p-0">
          <ul>
            {shown.map((e) => (
              <Row
                key={`${e.namespace}/${e.name}`}
                kind={kind}
                entry={e}
                agents={all.namespace}
                onOpen={() => setOpen(e)}
              />
            ))}
          </ul>
        </Card>
      ) : (
        <Nothing kind={kind} onClear={entries.length ? () => onFilter({}) : undefined} />
      )}
      <p className="text-label font-normal text-muted-foreground">
        These come from the forwards. No agent can see or use one that is turned off. It stays off
        when its forward is refreshed, but not when its server is disabled and enabled again.
      </p>
      {opened ? (
        <EntryDrawer
          kind={kind}
          entry={opened}
          agents={all.namespace}
          onClose={() => setOpen(null)}
        />
      ) : null}
    </>
  )
}
