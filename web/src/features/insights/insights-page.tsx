import { useQueries, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ChartColumn } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { PeriodSelect, ProjectSelect, Tile } from '@/components/app/figures'
import { EmptyState, ErrorState, PageHeader } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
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
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { insightsQuery } from '@/lib/api/queries'
import type { Insights } from '@/lib/api/types'
import { plural, usd } from '@/lib/format'
import {
  agentLabel,
  costPerMerge,
  hourEnd,
  type InsightsTab,
  median,
  percent,
  span,
  spans,
  TABS,
} from '@/lib/insights'
import { useTimeZone } from '@/lib/time-zone'
import { Shares, WeekBars } from './bars'

type Period = '7' | '30' | '90'

const PERIODS: { value: Period; label: string }[] = [
  { value: '7', label: 'Last 7 days' },
  { value: '30', label: 'Last 30 days' },
  { value: '90', label: 'Last 90 days' },
]

const WEEKS = 8

const isTab = (value: string): value is InsightsTab => TABS.some((t) => t === value)

const share = (value: number | null) => (value === null ? '-' : `${value}%`)

export function InsightsPage({
  project,
  tab,
  onProject,
  onTab,
}: {
  /** `owner/name`, or every project without it. */
  project?: string
  tab: InsightsTab
  onProject: (project: string | undefined) => void
  onTab: (tab: InsightsTab) => void
}) {
  const [period, setPeriod] = useState<Period>('30')
  const [end] = useState(() => hourEnd(Date.now()))
  const [earlier, current] = spans(end, Number(period), 2)
  const query = useQuery(insightsQuery(current!.from, current!.to, project))
  const before = useQuery(insightsQuery(earlier!.from, earlier!.to, project)).data
  const data = query.data
  const idle = data && !data.merged && !data.blocked && !data.cost.sessions

  return (
    <>
      <PageHeader
        title="Insights"
        description="What got merged, how long it took, and how often it needed a person."
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <ProjectSelect value={project} onChange={onProject} />
            <PeriodSelect periods={PERIODS} value={period} onChange={setPeriod} />
          </div>
        }
        stackActions
      />
      {query.isPending ? (
        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          {Array.from({ length: 4 }, (_, i) => (
            <Skeleton key={i} className="h-24" />
          ))}
        </div>
      ) : !data ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : idle ? (
        <Card>
          <EmptyState icon={ChartColumn} title="Nothing happened in this period">
            Try a longer period{project ? ' or all projects' : ''}.
          </EmptyState>
        </Card>
      ) : (
        <Tabs value={tab} onValueChange={(next) => isTab(next) && onTab(next)}>
          <TabsList aria-label="Insights">
            <TabsTrigger value="overview">Overview</TabsTrigger>
            <TabsTrigger value="stops">
              Stops
              <Badge tone="muted" className="tabular-nums">
                {data.blocked}
              </Badge>
            </TabsTrigger>
            <TabsTrigger value="cost">Cost</TabsTrigger>
          </TabsList>
          <TabsContent value="overview">
            <Overview data={data} before={before} end={end} project={project} />
          </TabsContent>
          <TabsContent value="stops">
            <Stops data={data} before={before} />
          </TabsContent>
          <TabsContent value="cost">
            <Cost data={data} before={before} />
          </TabsContent>
        </Tabs>
      )}
    </>
  )
}

interface Compared {
  data: Insights
  /** The period of the same length before it. */
  before?: Insights
}

/** A number next to what it was in the period before. */
function Figure({
  label,
  data,
  before,
  read,
}: Compared & { label: string; read: (insights: Insights) => string }) {
  return (
    <Tile
      label={label}
      value={read(data)}
      note={before ? `${read(before)} the period before` : ''}
    />
  )
}

function Section({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-3">
      <h2 id={id} className="text-subheading">
        {title}
      </h2>
      <Card className="overflow-hidden">{children}</Card>
    </section>
  )
}

const unattended = (i: Insights) => share(percent(i.unattended, i.merged))

function Overview({ data, before, end, project }: Compared & { end: number; project?: string }) {
  return (
    <>
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Figure
          label="Pull requests merged"
          data={data}
          before={before}
          read={(i) => String(i.merged)}
        />
        <Figure label="Merged without help" data={data} before={before} read={unattended} />
        <Figure
          label="Start to merge, median"
          data={data}
          before={before}
          read={(i) => span(median(i.merged_secs))}
        />
        <Figure
          label="Cost per merge"
          data={data}
          before={before}
          read={(i) => usd(costPerMerge(i))}
        />
      </div>
      <Weeks end={end} project={project} />
      <TimeSpent data={data} />
      <Section id="more" title="More about the merged tickets">
        <Table>
          <TableBody>
            <Fact
              label="Start to first pull request, median"
              value={span(median(data.pull_request_secs))}
            />
            <Fact
              label="Checks passed at the first try"
              value={share(percent(data.checks_first_time.passed, data.checks_first_time.of))}
            />
            <Fact label="Tickets cancelled in the period" value={String(data.cancelled.length)} />
          </TableBody>
        </Table>
      </Section>
    </>
  )
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <TableRow>
      <TableCell>{label}</TableCell>
      <TableCell className="text-right whitespace-nowrap tabular-nums">{value}</TableCell>
    </TableRow>
  )
}

/** The last weeks, whatever the period: each ends at the same time of the week. */
function Weeks({ end, project }: { end: number; project?: string }) {
  const zone = useTimeZone()
  const weeks = spans(end, 7, WEEKS)
  const answers = useQueries({
    queries: weeks.map(({ from, to }) => insightsQuery(from, to, project)),
  })
  const bars = (read: (i: Insights) => number | null, write: (value: number) => string) =>
    weeks.map(({ from }, i) => {
      const data = answers[i]?.data
      const value = data ? read(data) : null
      const day = { timeZone: zone, day: 'numeric', month: 'short' } as const
      return {
        key: from,
        label: new Date(from).toLocaleDateString(undefined, day),
        value,
        text: value === null ? '-' : write(value),
      }
    })
  return (
    <div className="grid gap-3 lg:grid-cols-2">
      <WeekBars title="Merged, by week" bars={bars((i) => i.merged, String)} />
      <WeekBars
        title="Merged without help, by week"
        bars={bars((i) => percent(i.unattended, i.merged), share)}
      />
    </div>
  )
}

function TimeSpent({ data }: { data: Insights }) {
  const { agent, checks, person, other } = data.time_secs
  const total = agent + checks + person + other
  if (!total) return null
  const row = (label: string, secs: number) => {
    const part = percent(secs, total) ?? 0
    return { label, share: part, text: `${part}%, ${span(secs / data.merged)} a ticket` }
  }
  return (
    <Section id="time" title="Where the time of the merged tickets went">
      <Shares
        rows={[
          row('Waiting for a person', person),
          row('Agent at work', agent),
          row('Checks', checks),
          row('Queue and other tickets', other),
        ]}
      />
    </Section>
  )
}

function Stops({ data, before }: Compared) {
  return (
    <>
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Figure
          label="Stops for a person"
          data={data}
          before={before}
          read={(i) => String(i.blocked)}
        />
        <Figure
          label="Wait for an answer, median"
          data={data}
          before={before}
          read={(i) => span(median(i.answers_secs))}
        />
      </div>
      {data.blocks.length ? (
        <Section id="reasons" title="Why tickets stopped">
          <Table>
            <TableHeader>
              <TableRow className="hover:bg-transparent">
                <TableHead>Reason</TableHead>
                <TableHead className="text-right">Stops</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.blocks.map(({ reason, count }) => (
                <TableRow key={reason ?? ''}>
                  <TableCell className={reason ? 'break-words' : 'text-muted-foreground'}>
                    {reason ?? 'Not recorded'}
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{count}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Section>
      ) : (
        <Card>
          <EmptyState icon={ChartColumn} title="No ticket stopped in this period" />
        </Card>
      )}
    </>
  )
}

function Cost({ data, before }: Compared) {
  const { sessions, unpriced } = data.cost
  return (
    <>
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Figure label="Total cost" data={data} before={before} read={(i) => usd(i.cost.usd)} />
        <Figure
          label="Cost per merge"
          data={data}
          before={before}
          read={(i) => usd(costPerMerge(i))}
        />
        <Figure
          label="Spent on cancelled tickets"
          data={data}
          before={before}
          read={(i) => usd(i.cost.cancelled_usd)}
        />
      </div>
      {unpriced ? (
        <p className="text-body-sm text-muted-foreground">
          {plural(unpriced, 'session', 'sessions')} of {sessions} did not report a cost, so the real
          cost is higher.
        </p>
      ) : null}
      <Section id="agents" title="By agent">
        <Table>
          <TableHeader>
            <TableRow className="hover:bg-transparent">
              <TableHead>Agent</TableHead>
              <TableHead className="text-right">Cost</TableHead>
              <TableHead className="text-right">Sessions</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {data.agents.map((agent, i) => (
              <TableRow key={i}>
                <TableCell>{agentLabel(agent)}</TableCell>
                <TableCell className="text-right tabular-nums">
                  {agent.sessions > agent.unpriced ? usd(agent.usd) : 'Not reported'}
                </TableCell>
                <TableCell className="text-right tabular-nums">{agent.sessions}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </Section>
      {data.costly.length ? (
        <Section id="costly" title="Tickets that cost most">
          <Table>
            <TableBody>
              {data.costly.map((t) => (
                <TableRow key={t.ticket_id} className="relative">
                  <TableCell>
                    <Link
                      to="/tickets/$id"
                      params={{ id: t.ticket_id }}
                      className="rounded-sm after:absolute after:inset-0 hover:text-primary focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                    >
                      {t.title}
                    </Link>
                    <span className="block text-label text-muted-foreground">{t.reference}</span>
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{usd(t.usd)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Section>
      ) : null}
    </>
  )
}
