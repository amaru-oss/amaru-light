import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { Card } from '@/components/ui/card'
import { infoQuery } from '@/lib/api/queries'
import type { Ticket } from '@/lib/api/types'
import { stamp } from '@/lib/format'
import { projectOf, roundsText, stateLabel } from '@/lib/tickets'

function Fact({ name, children }: { name: string; children: ReactNode }) {
  if (children === null || children === undefined || children === '' || children === false) {
    return null
  }
  return (
    <div className="grid grid-cols-[7.5rem_1fr] gap-3 py-2 text-body-sm">
      <dt className="text-label text-muted-foreground">{name}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  )
}

const code = (value: string | null) =>
  value ? <code className="font-mono text-code break-all">{value}</code> : null

const ORIGIN: Record<string, string> = {
  manual: 'Claimed by hand',
  milestone: 'From a milestone',
  autonomous: 'Picked up by label',
  signal: 'Triggered by a signal',
  backport: 'Backport of a merged PR',
}

export function TicketDetails({ ticket: t }: { ticket: Ticket }) {
  const { data: info } = useQuery(infoQuery)
  const project = projectOf(info?.projects, t.repo)
  return (
    <section aria-labelledby="details-title" className="flex flex-col gap-3">
      <h2 id="details-title" className="text-subheading">
        Details
      </h2>
      <Card className="px-5 py-2">
        <dl className="divide-y divide-border">
          <Fact name="Repository">{code(t.repo)}</Fact>
          <Fact name="Branch">{code(t.branch)}</Fact>
          <Fact name="Base">{code(t.base)}</Fact>
          <Fact name="Stacked on">{t.stacked_on ? `#${t.stacked_on}` : null}</Fact>
          <Fact name="Agent">{t.agent}</Fact>
          <Fact name="Goal">{t.goal === 'analyze' ? 'Analyze and comment' : 'Implement'}</Fact>
          <Fact name="Origin">{ORIGIN[t.origin] ?? t.origin}</Fact>
          <Fact name="Fix rounds">{roundsText(t.fix_rounds, project?.max_fix_rounds)}</Fact>
          <Fact name="Review rounds">
            {roundsText(t.review_rounds, project?.review.max_rounds)}
          </Fact>
          <Fact name="Blocked from">
            {t.state === 'BLOCKED' && t.blocked_from ? stateLabel(t.blocked_from) : null}
          </Fact>
          <Fact name="Self-reviewed">{t.self_reviewed ? 'Yes' : null}</Fact>
          <Fact name="Complete">
            {t.complete ? 'The agent says every requirement is met' : null}
          </Fact>
          <Fact name="Checks skipped">
            {t.checks_skipped_by ? `By the ${t.checks_skipped_by}` : null}
          </Fact>
          <Fact name="Labels">{t.labels.length ? t.labels.join(', ') : null}</Fact>
          <Fact name="Worktree">{code(t.worktree)}</Fact>
          <Fact name="Agent session">{code(t.session_id)}</Fact>
          <Fact name="Created">{stamp(t.created_at)}</Fact>
          <Fact name="Updated">{stamp(t.updated_at)}</Fact>
        </dl>
      </Card>
      {t.summary ? (
        <>
          <h2 className="mt-3 text-subheading">Agent summary</h2>
          <Card className="p-5 text-body-sm whitespace-pre-wrap">{t.summary}</Card>
        </>
      ) : null}
    </section>
  )
}
