import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { EmptyState, ErrorState, PageHeader } from '@/components/app/page'
import { costsOverviewQuery } from '@/lib/api/queries'
import { duration, tokens, usd } from '@/lib/format'
import { DollarSign } from 'lucide-react'

type Period = 'day' | 'week' | 'month' | 'all'

const PERIODS: { value: Period; label: string }[] = [
  { value: 'day', label: 'Last 24 hours' },
  { value: 'week', label: 'Last 7 days' },
  { value: 'month', label: 'Last 30 days' },
  { value: 'all', label: 'All time' },
]

function Tile({ value, label }: { value: string; label: string }) {
  return (
    <Card className="flex flex-col gap-1 p-4">
      <span className="text-heading tabular-nums">{value}</span>
      <span className="text-label text-muted-foreground">{label}</span>
    </Card>
  )
}

function PeriodSelect({ value, onChange }: { value: Period; onChange: (p: Period) => void }) {
  return (
    <div className="flex gap-1 rounded-lg border border-border bg-muted p-0.5">
      {PERIODS.map((p) => (
        <button
          key={p.value}
          onClick={() => onChange(p.value)}
          className={`rounded-md px-3 py-1 text-label transition-colors ${
            value === p.value
              ? 'bg-background text-foreground shadow-sm'
              : 'text-muted-foreground hover:text-foreground'
          }`}
        >
          {p.label}
        </button>
      ))}
    </div>
  )
}

export function CostsPage() {
  const [period, setPeriod] = useState<Period>('month')
  const query = useQuery(costsOverviewQuery(period === 'all' ? undefined : period))
  const data = query.data

  return (
    <>
      <PageHeader
        title="Costs"
        description="Agent session costs across all projects."
        actions={<PeriodSelect value={period} onChange={setPeriod} />}
        stackActions
      />

      {query.isPending ? (
        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          {Array.from({ length: 4 }, (_, i) => (
            <Skeleton key={i} className="h-20" />
          ))}
        </div>
      ) : !data ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : data.summary.session_count === 0 ? (
        <Card>
          <EmptyState icon={DollarSign} title="No session costs recorded yet">
            Costs are recorded as agent sessions run.
          </EmptyState>
        </Card>
      ) : (
        <>
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <Tile value={usd(data.summary.total_cost_usd)} label="Total cost" />
            <Tile value={String(data.summary.session_count)} label="Sessions" />
            <Tile
              value={tokens(data.summary.total_input_tokens + data.summary.total_output_tokens)}
              label="Total tokens"
            />
            <Tile value={duration(data.summary.total_duration_secs)} label="Total duration" />
          </div>

          <section aria-labelledby="by-project" className="flex flex-col gap-3">
            <h2 id="by-project" className="text-subheading">
              By project
            </h2>
            <Card className="overflow-hidden">
              <Table>
                <TableHeader>
                  <TableRow className="hover:bg-transparent">
                    <TableHead>Project</TableHead>
                    <TableHead className="text-right">Cost</TableHead>
                    <TableHead className="text-right">Sessions</TableHead>
                    <TableHead className="hidden text-right md:table-cell">Input tokens</TableHead>
                    <TableHead className="hidden text-right md:table-cell">Output tokens</TableHead>
                    <TableHead className="hidden text-right lg:table-cell">Duration</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {data.by_project.map((row) => (
                    <TableRow key={row.key}>
                      <TableCell className="font-mono text-code">{row.key}</TableCell>
                      <TableCell className="text-right tabular-nums">
                        {usd(row.total_cost_usd)}
                      </TableCell>
                      <TableCell className="text-right tabular-nums">{row.session_count}</TableCell>
                      <TableCell className="hidden text-right tabular-nums md:table-cell">
                        {tokens(row.total_input_tokens)}
                      </TableCell>
                      <TableCell className="hidden text-right tabular-nums md:table-cell">
                        {tokens(row.total_output_tokens)}
                      </TableCell>
                      <TableCell className="hidden text-right tabular-nums lg:table-cell">
                        {duration(row.total_duration_secs)}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </Card>
          </section>
        </>
      )}
    </>
  )
}
