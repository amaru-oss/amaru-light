import {
  createColumnHelper,
  createSortedRowModel,
  flexRender,
  rowSortingFeature,
  sortFn_alphanumeric,
  sortFn_datetime,
  sortFn_text,
  tableFeatures,
  useTable,
  type SortingState,
} from '@tanstack/react-table'
import { Link } from '@tanstack/react-router'
import { ArrowDown, ArrowUp, ArrowUpDown, GitPullRequest } from 'lucide-react'
import { useState } from 'react'
import { StateBadge } from '@/components/app/state-badge'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import type { Ticket } from '@/lib/api/types'
import { firstLine, relative, stamp } from '@/lib/format'
import { cn } from '@/lib/utils'

const features = tableFeatures({
  rowSortingFeature,
  sortedRowModel: createSortedRowModel(),
  sortFns: { alphanumeric: sortFn_alphanumeric, text: sortFn_text, datetime: sortFn_datetime },
})

const column = createColumnHelper<typeof features, Ticket>()

const columns = column.columns([
  column.accessor('id', {
    header: '#',
    sortFn: 'alphanumeric',
    cell: (c) => <span className="font-mono text-label text-muted-foreground">{c.getValue()}</span>,
  }),
  column.accessor('title', {
    header: 'Issue',
    sortFn: 'text',
    cell: ({ row: { original: t } }) => (
      <div className="flex min-w-0 flex-col gap-0.5">
        <Link
          to="/tickets/$id"
          params={{ id: t.id }}
          className="truncate text-control text-foreground after:absolute after:inset-0 hover:text-primary focus-visible:outline-none"
        >
          {t.title || '(untitled)'}
        </Link>
        <span className="truncate font-mono text-caption text-muted-foreground">
          {t.reference}
          {t.agent ? ` · ${t.agent}` : ''}
          {t.goal === 'analyze' ? ' · analyze' : ''}
        </span>
        <StateBadge state={t.state} className="mt-1 w-fit sm:hidden" />
        {t.state === 'BLOCKED' && t.reason ? (
          <span className="line-clamp-1 text-label font-normal text-warning">
            {firstLine(t.reason)}
          </span>
        ) : null}
      </div>
    ),
  }),
  column.accessor('state', {
    header: 'State',
    sortFn: 'text',
    cell: (c) => <StateBadge state={c.getValue()} />,
  }),
  column.accessor('pr_number', {
    header: 'PR',
    sortFn: 'alphanumeric',
    sortUndefined: 'last',
    cell: ({ row: { original: t } }) =>
      t.pr_number && t.pr_url ? (
        <a
          href={t.pr_url}
          target="_blank"
          rel="noopener noreferrer"
          className="relative z-10 inline-flex items-center gap-1 font-mono text-label text-primary hover:underline"
        >
          <GitPullRequest className="size-3.5" aria-hidden="true" />#{t.pr_number}
        </a>
      ) : (
        <span className="text-muted-foreground">—</span>
      ),
  }),
  column.accessor('updated_at', {
    header: 'Updated',
    sortFn: 'datetime',
    cell: (c) => (
      <time
        dateTime={c.getValue()}
        title={stamp(c.getValue())}
        className="text-label font-normal whitespace-nowrap text-muted-foreground"
      >
        {relative(c.getValue())}
      </time>
    ),
  }),
])

const WIDTH: Record<string, string> = {
  id: 'w-14',
  title: 'max-w-0 w-full',
  state: 'w-40 hidden sm:table-cell',
  pr_number: 'w-20 hidden sm:table-cell',
  updated_at: 'w-28 text-right hidden md:table-cell',
}

export function TicketsTable({ tickets }: { tickets: Ticket[] }) {
  const [sorting, setSorting] = useState<SortingState>([])
  const table = useTable({
    features,
    columns,
    data: tickets,
    getRowId: (t) => String(t.id),
    state: { sorting },
    onSortingChange: setSorting,
  })

  return (
    <Table>
      <TableHeader>
        {table.getHeaderGroups().map((group) => (
          <TableRow key={group.id} className="hover:bg-transparent">
            {group.headers.map((header) => {
              const sorted = header.column.getIsSorted()
              const Icon = sorted === 'asc' ? ArrowUp : sorted === 'desc' ? ArrowDown : ArrowUpDown
              return (
                <TableHead
                  key={header.id}
                  className={WIDTH[header.column.id]}
                  aria-sort={
                    sorted === 'asc' ? 'ascending' : sorted === 'desc' ? 'descending' : undefined
                  }
                >
                  <button
                    type="button"
                    onClick={header.column.getToggleSortingHandler()}
                    className={cn(
                      'inline-flex items-center gap-1 rounded-sm hover:text-foreground',
                      sorted && 'text-foreground',
                    )}
                  >
                    {flexRender(header.column.columnDef.header, header.getContext())}
                    <Icon className={cn('size-3', !sorted && 'opacity-40')} aria-hidden="true" />
                  </button>
                </TableHead>
              )
            })}
          </TableRow>
        ))}
      </TableHeader>
      <TableBody>
        {table.getRowModel().rows.map((row) => (
          // The title link stretches over the row, so the whole row opens the ticket.
          <TableRow key={row.id} className="relative cursor-pointer">
            {row.getAllCells().map((cell) => (
              <TableCell key={cell.id} className={WIDTH[cell.column.id]}>
                {flexRender(cell.column.columnDef.cell, cell.getContext())}
              </TableCell>
            ))}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}
