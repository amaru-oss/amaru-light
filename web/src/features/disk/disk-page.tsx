import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { Clock, FolderOpen, LoaderCircle, RefreshCw, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { Callout, EmptyState, ErrorState, errorText, PageHeader } from '@/components/app/page'
import { Pagination } from '@/components/app/pagination'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Label } from '@/components/ui/label'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { infoQuery, useClean, worktreesQuery } from '@/lib/api/queries'
import { pageCount } from '@/lib/pagination'
import { spanLabel } from '@/lib/settings'
import type { Worktree, WorktreeUsage } from '@/lib/api/types'
import { plural, size } from '@/lib/format'
import { stateLabel } from '@/lib/tickets'

export const USAGE: Record<WorktreeUsage, { label: string; tone: 'info' | 'warning' | 'muted' }> = {
  active: { label: 'In use', tone: 'info' },
  blocked: { label: 'Blocked', tone: 'warning' },
  leftover: { label: 'Left over', tone: 'muted' },
}

function Tile({ value, label }: { value: string; label: string }) {
  return (
    <Card className="flex flex-col gap-1 p-4">
      <span className="text-heading tabular-nums">{value}</span>
      <span className="text-label text-muted-foreground">{label}</span>
    </Card>
  )
}

const sum = (ws: Worktree[]) => ws.reduce((n, w) => n + w.bytes, 0)

function CleanCard({ leftover, blocked }: { leftover: Worktree[]; blocked: Worktree[] }) {
  const [withBlocked, setWithBlocked] = useState(false)
  const clean = useClean()
  const chosen = withBlocked ? [...leftover, ...blocked] : leftover
  const what = withBlocked
    ? 'left-over worktrees and those of blocked tickets'
    : 'left-over worktrees'

  return (
    <Card className="flex flex-col gap-4 p-5 sm:flex-row sm:items-center sm:justify-between">
      <Label className="items-start text-body-sm font-normal">
        <Checkbox
          checked={withBlocked}
          disabled={!blocked.length}
          onCheckedChange={(v) => setWithBlocked(v === true)}
          className="mt-0.5"
        />
        <span>
          Also delete the worktrees of blocked tickets.{' '}
          <span className="text-muted-foreground">
            Their branches stay, and unblocking recreates them.
          </span>
        </span>
      </Label>
      <AlertDialog>
        <AlertDialogTrigger asChild>
          <Button
            variant="destructive"
            disabled={!chosen.length || clean.isPending}
            className="shrink-0"
          >
            {clean.isPending ? <LoaderCircle className="animate-spin" /> : <Trash2 />}
            {clean.isPending
              ? 'Deleting…'
              : `Delete ${plural(chosen.length, 'worktree', 'worktrees')} (${size(sum(chosen))})`}
          </Button>
        </AlertDialogTrigger>
        <AlertDialogContent className="max-w-lg">
          <div className="flex flex-col gap-2">
            <AlertDialogTitle>Delete the {what}?</AlertDialogTitle>
            <AlertDialogDescription>
              Build output included; branches stay. This frees {size(sum(chosen))}.
            </AlertDialogDescription>
          </div>
          <ul className="max-h-56 overflow-auto rounded-md border border-border bg-canvas text-label">
            {chosen.map((w) => (
              <li
                key={w.path}
                className="flex items-center justify-between gap-3 border-b border-border px-3 py-2 last:border-0"
              >
                <span className="min-w-0 truncate font-mono" title={w.path}>
                  {w.reference ?? w.path.split('/').pop()}
                </span>
                <span className="shrink-0 text-muted-foreground tabular-nums">{size(w.bytes)}</span>
              </li>
            ))}
          </ul>
          <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
            <AlertDialogCancel>Keep them</AlertDialogCancel>
            <AlertDialogAction
              destructive
              onClick={() =>
                clean.mutate(withBlocked, {
                  onSuccess: (r) => {
                    toast.success(
                      `Deleted ${plural(r.deleted.length, 'worktree', 'worktrees')}`,
                      `Freed ${size(r.freed_bytes)}.`,
                    )
                    for (const f of r.failed) {
                      toast.error(`Could not delete ${f.path}`, f.error ?? undefined)
                    }
                    setWithBlocked(false)
                  },
                  onError: (e) => toast.error('Could not delete the worktrees', errorText(e)),
                })
              }
            >
              Delete
            </AlertDialogAction>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  )
}

const WORKTREE_PAGE_SIZES = [25, 50, 100] as const

function WorktreeTable({ worktrees }: { worktrees: Worktree[] }) {
  const [perPage, setPerPage] = useState<number>(WORKTREE_PAGE_SIZES[0])
  const [wanted, setPage] = useState(1)
  // The list can shrink under the page shown, as worktrees are deleted.
  const page = Math.min(wanted, pageCount(worktrees.length, perPage))
  const shown = worktrees.slice((page - 1) * perPage, page * perPage)
  return (
    <Card className="overflow-hidden">
      <Table>
        <TableHeader>
          <TableRow className="hover:bg-transparent">
            <TableHead>Ticket</TableHead>
            <TableHead className="hidden md:table-cell">Worktree</TableHead>
            <TableHead>Use</TableHead>
            <TableHead className="text-right">Size</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {shown.map((w) => {
            const folder = w.path.split('/').pop() ?? w.path
            const usage = USAGE[w.usage]
            return (
              <TableRow key={w.path}>
                <TableCell className="max-w-0 md:w-1/3">
                  <div className="flex min-w-0 flex-col gap-0.5">
                    {w.ticket ? (
                      <Link
                        to="/tickets/$id"
                        params={{ id: w.ticket }}
                        className="truncate font-mono text-control text-primary hover:underline"
                      >
                        {w.reference}
                      </Link>
                    ) : (
                      <span className="text-control">No ticket</span>
                    )}
                    <span className="truncate text-caption text-muted-foreground" title={w.path}>
                      {w.state ? `${stateLabel(w.state)} · ${folder}` : folder}
                    </span>
                  </div>
                </TableCell>
                <TableCell className="hidden max-w-0 md:table-cell">
                  <span
                    className="block truncate font-mono text-caption text-muted-foreground"
                    title={w.path}
                  >
                    {w.path}
                  </span>
                </TableCell>
                <TableCell className="w-28">
                  <Badge tone={usage.tone}>{usage.label}</Badge>
                </TableCell>
                <TableCell className="w-24 text-right tabular-nums">{size(w.bytes)}</TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
      <Pagination
        page={page}
        perPage={perPage}
        total={worktrees.length}
        sizes={WORKTREE_PAGE_SIZES}
        noun="worktrees"
        onPage={setPage}
        onPerPage={(n) => {
          setPerPage(n)
          setPage(1)
        }}
      />
    </Card>
  )
}

/** How long each project keeps the worktrees of blocked tickets. */
function Retention() {
  const { data: info } = useQuery(infoQuery)
  if (!info?.projects.length) return null
  return (
    <Callout tone="info" icon={Clock} title="Blocked tickets keep their worktree">
      <ul className="flex flex-col gap-0.5">
        {info.projects.map((p) => {
          const keep = p.settings.workspace.keep_blocked
          return (
            <li key={p.repo}>
              <code className="font-mono text-code">{p.repo}</code>:{' '}
              {keep === 'forever' ? 'until the ticket ends' : `for ${spanLabel(keep)}`}
            </li>
          )
        })}
      </ul>
      <p className="mt-1 text-label text-muted-foreground">
        Set by <code className="font-mono">workspace.keep_blocked</code> in each project file; then
        the daemon deletes them, as Delete does now.
      </p>
    </Callout>
  )
}

export function DiskPage() {
  const query = useQuery(worktreesQuery)
  const data = query.data
  const all = data ? data.worktrees.toSorted((a, b) => b.bytes - a.bytes) : []
  const leftover = all.filter((w) => w.usage === 'leftover')
  const blocked = all.filter((w) => w.usage === 'blocked')

  return (
    <>
      <PageHeader
        title="Disk"
        description="One worktree per ticket, with its build output. The daemon deletes the left-over ones on every poll; delete them here at once."
        actions={
          <Button onClick={() => void query.refetch()} disabled={query.isFetching}>
            <RefreshCw className={query.isFetching ? 'animate-spin' : undefined} />
            Refresh
          </Button>
        }
      />
      {query.isPending ? (
        <>
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            {Array.from({ length: 4 }, (_, i) => (
              <Skeleton key={i} className="h-20" />
            ))}
          </div>
          <p className="text-body-sm text-muted-foreground">Measuring the worktrees…</p>
        </>
      ) : !data ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : (
        <>
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <Tile
              value={data.disk ? size(data.disk.free_bytes) : '—'}
              label={data.disk ? `free of ${size(data.disk.size_bytes)}` : 'free space unknown'}
            />
            <Tile
              value={size(data.total_bytes)}
              label={`in ${plural(all.length, 'worktree', 'worktrees')}`}
            />
            <Tile value={size(sum(leftover))} label={`left over (${leftover.length})`} />
            <Tile value={size(sum(blocked))} label={`blocked tickets (${blocked.length})`} />
          </div>
          {data.disk ? (
            // The tiles above say the same in words.
            <div className="h-2 overflow-hidden rounded-full bg-muted" aria-hidden="true">
              <DiskBar used={1 - data.disk.free_bytes / Math.max(1, data.disk.size_bytes)} />
            </div>
          ) : null}
          <CleanCard leftover={leftover} blocked={blocked} />
          <Retention />
          {all.length ? (
            <WorktreeTable worktrees={all} />
          ) : (
            <Card>
              <EmptyState icon={FolderOpen} title="No worktrees on disk" />
            </Card>
          )}
        </>
      )}
    </>
  )
}

/** The used share of the disk. The width goes in through the CSSOM, which the CSP allows. */
function DiskBar({ used }: { used: number }) {
  const pct = Math.min(100, Math.max(0, used * 100))
  return (
    <div
      className={
        pct > 90 ? 'h-full bg-destructive' : pct > 75 ? 'h-full bg-warning' : 'h-full bg-primary'
      }
      ref={(el) => {
        if (el) el.style.width = `${pct}%`
      }}
    />
  )
}
