import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ChevronRight, FolderGit2, Hand } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import { infoQuery, ticketCountsQuery } from '@/lib/api/queries'
import type { Project } from '@/lib/api/types'
import { countsToGroups } from '@/lib/tickets'
import { AccessProblem } from './access-status'

/** A link to a project's page. */
export function ProjectLink({ repo, className }: { repo: string; className?: string }) {
  const [owner = '', name = ''] = repo.split('/')
  return (
    <Link to="/projects/$owner/$name" params={{ owner, name }} className={className}>
      {repo}
    </Link>
  )
}

/** "3 in progress · 12 finished" and a badge for tickets that need you, from the daemon's counts. */
function ProjectStatus({ repo }: { repo: string }) {
  const { data: counts } = useQuery(ticketCountsQuery(repo))
  const { data: info } = useQuery(infoQuery)
  if (!counts) return <span className="text-label font-normal text-muted-foreground">…</span>
  const g = countsToGroups(counts.by_state, info?.states)
  const parts = [
    g.active ? `${g.active} in progress` : null,
    g.review ? `${g.review} awaiting review` : null,
    g.done ? `${g.done} finished` : null,
  ].filter(Boolean)
  return (
    <span className="flex flex-wrap items-center gap-2">
      <span className="text-label font-normal text-muted-foreground">
        {parts.length ? parts.join(' · ') : g.blocked ? null : 'No tickets yet'}
      </span>
      {g.blocked ? (
        <Badge tone="warning">
          <Hand aria-hidden="true" />
          {g.blocked} {g.blocked === 1 ? 'needs' : 'need'} you
        </Badge>
      ) : null}
    </span>
  )
}

function SignInWarning({ project: p }: { project: Project }) {
  if (!p.waiting_for_sign_in.length) return null
  return (
    <Badge tone="warning">
      <Hand aria-hidden="true" />
      {p.waiting_for_sign_in.join(', ')} not signed in
    </Badge>
  )
}

/** A project in the list: where its tickets come from and how they are doing. */
export function ProjectRow({ project: p }: { project: Project }) {
  const [owner = '', name = ''] = p.repo.split('/')
  const source = p.settings.jira
    ? `Jira ${p.settings.jira.project}`
    : p.settings.tickets_from
      ? `Issues of ${p.settings.tickets_from}`
      : null
  return (
    <li className="relative flex flex-col gap-3 border-b border-border px-5 py-4 last:border-b-0 md:flex-row md:items-center md:gap-6">
      <div className="flex min-w-0 flex-1 flex-col gap-1.5 pr-10 md:pr-0">
        <span className="flex min-w-0 flex-wrap items-center gap-2">
          <FolderGit2 className="size-4 shrink-0 text-primary" aria-hidden="true" />
          <ProjectLink repo={p.repo} className="truncate font-mono text-control hover:underline" />
          {source ? <Badge tone="info">{source}</Badge> : null}
        </span>
        <ProjectStatus repo={p.repo} />
        <SignInWarning project={p} />
        <AccessProblem report={p.access} />
      </div>
      <Link
        to="/projects/$owner/$name"
        params={{ owner, name }}
        aria-label={`Open ${p.repo}`}
        className="absolute top-4 right-3 flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-secondary md:static md:shrink-0"
      >
        <ChevronRight className="size-4" aria-hidden="true" />
      </Link>
    </li>
  )
}
