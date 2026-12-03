import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { FolderGit2, GitFork, Hand } from 'lucide-react'
import type { ReactNode } from 'react'
import { EmptyState, ErrorState, errorText, PageHeader } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { infoQuery, useDefaultAgent } from '@/lib/api/queries'
import type { Project } from '@/lib/api/types'
import { selfReviewLabel } from '@/lib/tickets'
import { AgentSelect } from '../agent-select'

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="grid gap-1 py-2.5 sm:grid-cols-[9rem_1fr] sm:gap-3">
      <dt className="text-label text-muted-foreground">{name}</dt>
      <dd className="min-w-0 text-body-sm break-words">{children}</dd>
    </div>
  )
}

function Tags({ values }: { values: string[] }) {
  if (!values.length) return <span className="text-muted-foreground">—</span>
  return (
    <span className="flex flex-wrap gap-1">
      {values.map((v) => (
        <Badge key={v} className="font-mono">
          {v}
        </Badge>
      ))}
    </span>
  )
}

/** The agent new tickets of a project get; tickets that started keep theirs. */
function DefaultAgent({ project: p, names }: { project: Project; names: string[] }) {
  const choose = useDefaultAgent()
  const configured = p.configured_agent || p.agent
  const note =
    p.agent === configured
      ? 'From the project file. New tickets get it; each ticket can switch on its page.'
      : `Chosen here; the project file says ${configured}. New tickets get it; tickets that started keep theirs.`
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center gap-2">
        {names.length < 2 ? (
          <span>{p.agent}</span>
        ) : (
          <div className="w-44">
            <AgentSelect
              names={names}
              value={p.agent}
              label={`Agent for new tickets of ${p.repo}`}
              disabled={choose.isPending}
              onChange={(agent) =>
                choose.mutate(
                  { repo: p.repo, agent },
                  {
                    onSuccess: (r) => toast.success(`New tickets of ${p.repo} get ${r.agent}`),
                    onError: (e) => toast.error('Could not change the agent', errorText(e)),
                  },
                )
              }
            />
          </div>
        )}
        {p.waiting_for_sign_in.length ? (
          <Badge tone="warning">
            <Hand aria-hidden="true" />
            {p.waiting_for_sign_in.join(', ')} not signed in
          </Badge>
        ) : null}
      </div>
      <p className="text-label font-normal text-muted-foreground">{note}</p>
    </div>
  )
}

function ticketsFrom(p: Project): string {
  if (p.jira) return `Jira ${p.jira}`
  if (p.tickets_from)
    return `Issues and pull requests of ${p.tickets_from}; writes their tests here`
  return 'GitHub issues'
}

function ProjectCard({ project: p, names }: { project: Project; names: string[] }) {
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2 font-mono text-body-lg">
          <FolderGit2 className="size-5 text-primary" aria-hidden="true" />
          <Link to="/" search={{ repo: p.repo }} className="hover:underline">
            {p.repo}
          </Link>
        </CardTitle>
        <CardDescription className="flex items-center gap-1.5">
          {p.fork ? <GitFork className="size-3.5" aria-hidden="true" /> : null}
          {p.fork ? `Pushes to the fork ${p.fork}` : 'Pushes to the repository'}
        </CardDescription>
      </CardHeader>
      <CardContent className="pt-3">
        <dl className="divide-y divide-border">
          <Fact name="Agent">
            <DefaultAgent project={p} names={names} />
          </Fact>
          <Fact name="Base branch">
            <code className="font-mono text-code">{p.base_branch}</code>
          </Fact>
          <Fact name="Tickets from">{ticketsFrom(p)}</Fact>
          <Fact name="Picks up labels">
            <Tags values={p.labels} />
          </Fact>
          <Fact name="Analyzes label">
            <Tags values={p.analyze_label ? [p.analyze_label] : []} />
          </Fact>
          <Fact name="Picks up assignee">{p.assignee || '—'}</Fact>
          <Fact name="Checks">
            <Tags values={p.checks} />
          </Fact>
          <Fact name="Self-review">{selfReviewLabel(p.self_review)}</Fact>
          <Fact name="Reviewers">{p.reviewers.length ? p.reviewers.join(', ') : '—'}</Fact>
        </dl>
      </CardContent>
    </Card>
  )
}

export function ProjectsPage() {
  const info = useQuery(infoQuery)
  return (
    <>
      <PageHeader
        title="Projects"
        description="From the daemon's settings files. Pick the agent for new tickets here; edit the files and restart the daemon to change the rest."
      />
      {info.isPending ? (
        <div className="grid gap-4 xl:grid-cols-2">
          <Skeleton className="h-96" />
          <Skeleton className="h-96" />
        </div>
      ) : !info.data ? (
        <ErrorState error={info.error} retry={() => void info.refetch()} />
      ) : !info.data.projects.length ? (
        <EmptyState icon={FolderGit2} title="No projects are set up">
          Add a project file to the daemon's settings and restart it.
        </EmptyState>
      ) : (
        <div className="grid items-start gap-4 xl:grid-cols-2">
          {info.data.projects.map((p) => (
            <ProjectCard key={p.repo} project={p} names={info.data.agent_names} />
          ))}
        </div>
      )}
    </>
  )
}
