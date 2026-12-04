import { useInfiniteQuery, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import {
  Activity,
  Bot,
  ExternalLink,
  FolderGit2,
  FolderOpen,
  HardDrive,
  LoaderCircle,
  Settings2,
} from 'lucide-react'
import type { ReactNode } from 'react'
import { EmptyState, ErrorState, PageHeader } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { USAGE } from '@/features/disk/disk-page'
import { GroupCounters } from '@/features/tickets/group-counters'
import { PausedProjects } from '@/features/tickets/paused-projects'
import { TicketList } from '@/features/tickets/ticket-list'
import { Detail, DOT, TEXT } from '@/features/tickets/timeline'
import { infoQuery, projectEventsQuery, ticketCountsQuery, worktreesQuery } from '@/lib/api/queries'
import type { Info, Project, ProjectEvent } from '@/lib/api/types'
import { describe } from '@/lib/events'
import { relative, size, stamp } from '@/lib/format'
import { spanLabel } from '@/lib/settings'
import { countsToGroups, type TicketFilters } from '@/lib/tickets'
import { cn } from '@/lib/utils'
import { ProjectSettingsSections } from './project-card'

function Section({
  icon: Icon,
  title,
  description,
  children,
  className,
}: {
  icon: typeof Bot
  title: string
  description?: ReactNode
  children: ReactNode
  className?: string
}) {
  return (
    <Card className={className}>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Icon className="size-5 text-primary" aria-hidden="true" />
          {title}
        </CardTitle>
        {description ? <CardDescription>{description}</CardDescription> : null}
      </CardHeader>
      <CardContent>{children}</CardContent>
    </Card>
  )
}

/** Links out: the repository, the fork, the Jira project. */
function Links({ project: p }: { project: Project }) {
  const s = p.settings
  const links = [
    { href: `https://github.com/${s.repo}`, label: 'Repository' },
    s.fork ? { href: `https://github.com/${s.fork}`, label: 'Fork' } : null,
    s.tickets_from ? { href: `https://github.com/${s.tickets_from}`, label: 'Issues' } : null,
    s.jira
      ? { href: `${s.jira.url.replace(/\/$/, '')}/browse/${s.jira.project}`, label: 'Jira' }
      : null,
  ].filter((l) => l !== null)
  return (
    <div className="flex flex-wrap gap-2">
      {links.map((l) => (
        <Button key={l.label} size="sm" asChild>
          <a href={l.href} target="_blank" rel="noopener noreferrer">
            {l.label}
            <ExternalLink />
          </a>
        </Button>
      ))}
    </div>
  )
}

interface AgentUse {
  name: string
  roles: string[]
  open: number
}

/** The project's default agent, its reviewer, and the agents its tickets were switched to. */
function agentsInUse(p: Project, byAgent: Record<string, number>): AgentUse[] {
  const roles = new Map<string, string[]>()
  const add = (name: string, role: string) => roles.set(name, [...(roles.get(name) ?? []), role])
  add(p.agent, 'new tickets')
  const r = p.settings.review
  if (r.self === 'other_agent' && r.reviewer_agent) add(r.reviewer_agent, 'reviewer')
  for (const name of Object.keys(byAgent)) if (!roles.has(name)) add(name, 'switched tickets')
  return [...roles].map(([name, rs]) => ({ name, roles: rs, open: byAgent[name] ?? 0 }))
}

function AgentsInUse({
  project: p,
  info,
  byAgent,
}: {
  project: Project
  info: Info
  byAgent: Record<string, number> | undefined
}) {
  const [owner = '', name = ''] = p.repo.split('/')
  return (
    <Section
      icon={Bot}
      title="Agents in use"
      description="The agent new tickets get, the reviewer, and agents tickets were switched to, with their unfinished tickets."
    >
      <ul className="flex flex-col divide-y divide-border">
        {agentsInUse(p, byAgent ?? {}).map((a) => {
          const ready = info.agents[a.name]
          const config = info.daemon.agents[a.name]
          return (
            <li key={a.name} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 py-3">
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="flex flex-wrap items-center gap-2">
                  <span className="font-mono text-control">{a.name}</span>
                  {config ? <Badge tone="muted">{config.driver}</Badge> : null}
                  {ready ? (
                    <Badge tone={ready.ready ? 'success' : 'warning'} title={ready.detail}>
                      {ready.ready ? 'signed in' : 'not signed in'}
                    </Badge>
                  ) : null}
                </span>
                <span className="text-label text-muted-foreground">{a.roles.join(' · ')}</span>
              </div>
              <Link
                to="/projects/$owner/$name"
                params={{ owner, name }}
                search={{ agent: a.name }}
                className="text-label text-primary hover:underline"
              >
                {a.open} unfinished {a.open === 1 ? 'ticket' : 'tickets'}
              </Link>
            </li>
          )
        })}
      </ul>
    </Section>
  )
}

function ActivityRow({ event }: { event: ProjectEvent }) {
  const v = describe(event)
  return (
    <li className="relative border-l border-border py-2 pl-5">
      <span
        aria-hidden="true"
        className={cn('absolute top-3.5 -left-[5px] size-2.5 rounded-full ring-4', DOT[v.tone])}
      />
      <div className="flex flex-wrap items-baseline gap-x-2 text-label text-muted-foreground">
        <time dateTime={event.at} title={stamp(event.at)}>
          {relative(event.at)}
        </time>
        <Link
          to="/tickets/$id"
          params={{ id: event.ticket_id }}
          className="truncate font-mono text-primary hover:underline"
          title={event.title}
        >
          {event.reference}
        </Link>
        <span className="min-w-0 truncate">{event.title}</span>
      </div>
      <div className="min-w-0">
        {v.tone === 'quiet' || v.tone === 'tool' ? (
          <span className="mr-2 text-caption tracking-wide text-muted-foreground uppercase">
            {v.kind}
          </span>
        ) : null}
        {v.text ? (
          <span
            className={cn(
              'line-clamp-3 break-words',
              TEXT[v.tone],
              v.code && 'font-mono text-code',
            )}
          >
            {v.text}
          </span>
        ) : null}
        {v.detail ? <Detail text={v.detail} fold /> : null}
      </div>
    </li>
  )
}

function RecentActivity({ repo }: { repo: string }) {
  const query = useInfiniteQuery(projectEventsQuery(repo))
  const events = query.data?.pages.flatMap((p) => p.events) ?? []
  return (
    <Section
      icon={Activity}
      title="Recent activity"
      description="What the daemon and the agents did on this project's tickets, newest first."
    >
      {query.isPending ? (
        <Skeleton className="h-48" />
      ) : query.isError && !events.length ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : !events.length ? (
        <p className="text-body-sm text-muted-foreground">Nothing has happened yet.</p>
      ) : (
        <div className="flex flex-col gap-3">
          <ol className="ml-1.5 max-h-[32rem] overflow-y-auto pr-1">
            {events.map((e) => (
              <ActivityRow key={e.id} event={e} />
            ))}
          </ol>
          {query.hasNextPage ? (
            <Button
              size="sm"
              className="self-start"
              disabled={query.isFetchingNextPage}
              onClick={() => void query.fetchNextPage()}
            >
              {query.isFetchingNextPage ? <LoaderCircle className="animate-spin" /> : null}
              Load older events
            </Button>
          ) : null}
        </div>
      )}
    </Section>
  )
}

function ProjectWorktrees({ project: p }: { project: Project }) {
  const query = useQuery(worktreesQuery)
  const mine = (query.data?.worktrees ?? [])
    .filter((w) => w.repo.toLowerCase() === p.repo.toLowerCase())
    .toSorted((a, b) => b.bytes - a.bytes)
  const total = mine.reduce((n, w) => n + w.bytes, 0)
  const keep = p.settings.workspace.keep_blocked
  return (
    <Section
      icon={HardDrive}
      title="Worktrees"
      description={
        <>
          {keep === 'forever'
            ? 'Blocked tickets keep their worktree until they end.'
            : `Blocked tickets keep their worktree for ${spanLabel(keep)}.`}{' '}
          <Link to="/disk" className="text-primary hover:underline">
            Free space on the Disk page
          </Link>
          .
        </>
      }
    >
      {query.isPending ? (
        <Skeleton className="h-24" />
      ) : query.isError ? (
        <ErrorState error={query.error} retry={() => void query.refetch()} />
      ) : !mine.length ? (
        <EmptyState icon={FolderOpen} title="No worktrees on disk" />
      ) : (
        <>
          <p className="mb-2 text-label text-muted-foreground">
            {mine.length} {mine.length === 1 ? 'worktree' : 'worktrees'}, {size(total)}
          </p>
          <ul className="flex flex-col divide-y divide-border">
            {mine.map((w) => (
              <li key={w.path} className="flex items-center gap-3 py-2">
                <div className="flex min-w-0 flex-1 flex-col">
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
                  <span
                    className="truncate font-mono text-caption text-muted-foreground"
                    title={w.path}
                  >
                    {w.path}
                  </span>
                </div>
                <Badge tone={USAGE[w.usage].tone}>{USAGE[w.usage].label}</Badge>
                <span className="w-20 text-right tabular-nums">{size(w.bytes)}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </Section>
  )
}

/** One project: its tickets, agents, activity, worktrees and settings. */
export function ProjectPage({
  repo,
  filters,
  onFilters,
}: {
  repo: string
  filters: TicketFilters
  onFilters: (next: TicketFilters) => void
}) {
  const info = useQuery(infoQuery)
  const counts = useQuery(ticketCountsQuery(repo))
  const project = info.data?.projects.find((p) => p.repo.toLowerCase() === repo.toLowerCase())
  const crumbs = [{ label: 'Projects', to: '/projects' }, { label: repo }]

  if (!info.data) {
    return (
      <>
        <PageHeader title={repo} crumbs={crumbs} />
        {info.isError ? (
          <ErrorState error={info.error} retry={() => void info.refetch()} />
        ) : (
          <Skeleton className="h-64" />
        )}
      </>
    )
  }
  if (!project) {
    return (
      <>
        <PageHeader title={repo} crumbs={crumbs} />
        <Card>
          <EmptyState icon={FolderGit2} title={`${repo} is not a project of this daemon`}>
            <Link to="/projects" className="text-primary hover:underline">
              See the projects it has
            </Link>
          </EmptyState>
        </Card>
      </>
    )
  }

  return (
    <>
      <PageHeader
        title={<span className="font-mono">{project.repo}</span>}
        documentTitle={project.repo}
        crumbs={crumbs}
        description={
          project.settings.jira
            ? `Tickets from Jira ${project.settings.jira.project}; pull requests to ${project.fork ?? project.repo}.`
            : project.fork
              ? `Pushes to the fork ${project.fork}.`
              : 'Pushes to the repository.'
        }
        actions={<Links project={project} />}
        stackActions
      />
      <PausedProjects info={info.data} repo={project.repo} />
      <GroupCounters
        counts={counts.data ? countsToGroups(counts.data.by_state, info.data.states) : null}
        selected={filters.group}
        onSelect={(group) => onFilters({ ...filters, group, page: undefined })}
      />
      <section aria-labelledby="project-tickets" className="flex flex-col gap-3">
        <h2 id="project-tickets" className="text-subheading">
          Tickets
        </h2>
        <TicketList filters={filters} onFilters={onFilters} fixedRepo />
      </section>
      <div className="grid items-start gap-4 xl:grid-cols-2">
        <div className="flex flex-col gap-4">
          <AgentsInUse project={project} info={info.data} byAgent={counts.data?.by_agent} />
          <ProjectWorktrees project={project} />
        </div>
        <RecentActivity repo={project.repo} />
      </div>
      <Section
        icon={Settings2}
        title="Settings"
        description="Every setting of the project file, defaults included, with its key. Edit the file and restart the daemon to change them."
      >
        <ProjectSettingsSections project={project} names={info.data.agent_names} />
      </Section>
    </>
  )
}
