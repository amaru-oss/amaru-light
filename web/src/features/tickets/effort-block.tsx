import { useQuery } from '@tanstack/react-query'
import { ChevronRight } from 'lucide-react'
import { Markdown } from '@/components/app/markdown'
import { errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { Tooltip } from '@/components/ui/tooltip'
import { infoQuery, planQuery, useSetEffort } from '@/lib/api/queries'
import type { EffortLevel, Ticket } from '@/lib/api/types'
import { effortSourceLabel, levelLabel, planApplies, planState } from '@/lib/effort'
import { LEVELS } from '@/lib/project-settings'
import { canSetEffort, projectOf, stateLabel } from '@/lib/tickets'

const LEVEL_TONE = { lite: 'muted', balanced: 'info', max: 'warning' } as const

function LevelBadge({ level }: { level: EffortLevel }) {
  return <Badge tone={LEVEL_TONE[level]}>{levelLabel(level)}</Badge>
}

function Reasons({ reasons }: { reasons: string[] }) {
  if (!reasons.length) return null
  return (
    <ul className="flex list-disc flex-col gap-0.5 pl-4 text-body-sm text-muted-foreground">
      {reasons.map((r, i) => (
        <li key={i}>{r}</li>
      ))}
    </ul>
  )
}

/** The plan the plan phase wrote, as Markdown, folded away while the worktree holds it. */
function PlanText({ id }: { id: number }) {
  const { data, isError, error } = useQuery(planQuery(id))
  if (isError)
    return (
      <p role="alert" className="text-label text-destructive">
        Could not read the plan: {errorText(error)}
      </p>
    )
  const plan = data?.plan?.trim()
  if (!plan) return null
  return (
    <Collapsible className="group/plan flex flex-col gap-1">
      <CollapsibleTrigger className="flex items-center gap-1 text-label text-muted-foreground hover:text-foreground">
        <ChevronRight className="size-3.5 transition-transform group-data-[state=open]/plan:rotate-90" />
        Plan
      </CollapsibleTrigger>
      <CollapsibleContent>
        {/* `break-words` so headings, nested lists and long inline paths wrap in
            the narrow column; code blocks scroll inside their own box. */}
        <div className="max-h-96 overflow-auto rounded-md border border-border bg-secondary/40 p-3">
          <Markdown className="break-words">{plan}</Markdown>
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** The level and plan selectors, disabled with a tooltip once implementation starts. */
function EffortEdit({ ticket: t }: { ticket: Ticket }) {
  const { data: info } = useQuery(infoQuery)
  const project = projectOf(info?.projects, t.repo)
  const setEffort = useSetEffort(t.id)
  const editable = canSetEffort(t.state)
  // No value until a level is actually set, so the trigger shows the project
  // default as a placeholder and picking that level still fires `onValueChange`
  // (Radix skips it when the value does not change).
  const level = t.effort?.level ?? ''
  const defaultLevel = project?.effort?.default ?? 'balanced'
  const plan = t.effort?.plan_needed == null ? 'auto' : t.effort.plan_needed ? 'yes' : 'no'
  const save = (body: { level?: EffortLevel; plan?: boolean | null }) =>
    setEffort.mutate(body, {
      onSuccess: () => toast.success('Effort updated; it applies before implementation starts'),
      onError: (e) => toast.error('Could not change the effort', errorText(e)),
    })
  const disabled = !editable || setEffort.isPending
  // The plan phase only runs for a ticket that plans (`planApplies`), and a
  // project set to always plan (`on`) ignores the choice. Offer the plan
  // selector only when it would actually change what the daemon does.
  const planEditable = planApplies(t) && project?.plan !== 'on'
  const selects = (
    <div className={planEditable ? 'grid grid-cols-2 gap-3' : 'grid gap-3'}>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="effort-level">Level</Label>
        <Select
          value={level}
          disabled={disabled}
          onValueChange={(v) => save({ level: v as EffortLevel })}
        >
          <SelectTrigger id="effort-level" aria-label="Effort level">
            <SelectValue placeholder={`Project default (${levelLabel(defaultLevel)})`} />
          </SelectTrigger>
          <SelectContent>
            {LEVELS.map((l) => (
              <SelectItem key={l} value={l}>
                {levelLabel(l)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {planEditable ? (
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="effort-plan">Plan phase</Label>
          <Select
            value={plan}
            disabled={disabled}
            onValueChange={(v) => save({ plan: v === 'auto' ? null : v === 'yes' })}
          >
            <SelectTrigger id="effort-plan" aria-label="Plan phase">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="auto">Auto</SelectItem>
              <SelectItem value="yes">Plan first</SelectItem>
              <SelectItem value="no">Skip the plan</SelectItem>
            </SelectContent>
          </Select>
          {t.effort?.source !== 'user' ? (
            <p className="text-label text-muted-foreground">
              Also fixes the level to {levelLabel(t.effort?.level ?? defaultLevel)}.
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  )
  if (editable) return selects
  return (
    <Tooltip content={`The ticket is ${stateLabel(t.state)}: its effort can no longer change.`}>
      <div>{selects}</div>
    </Tooltip>
  )
}

/** The ticket's effort: its level, where it came from, the reasons, any escalation, and the plan. */
export function EffortBlock({ ticket: t }: { ticket: Ticket }) {
  const { data: info } = useQuery(infoQuery)
  const e = t.effort
  // Analyze tickets never implement: show the effort only if it was set on them,
  // and never the editor. Others also show while effort can still be set.
  const analyze = t.goal === 'analyze'
  if (!e && (analyze || !canSetEffort(t.state))) return null
  const review = e?.review
  // Show the plan only for a ticket that plans, and in the state the daemon
  // reads it (`read_plan`), so the badge and the plan text never contradict a
  // run: a plan that never runs, or one the implement turn still follows, is
  // not labelled "no plan".
  const plans = planApplies(t)
  const plan = planState(projectOf(info?.projects, t.repo)?.plan, e)
  return (
    <section aria-labelledby="effort-title" className="flex flex-col gap-3">
      <h2 id="effort-title" className="text-subheading">
        Effort
      </h2>
      <Card className="flex flex-col gap-3 p-5 text-body-sm">
        {e ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <LevelBadge level={e.level} />
              <span className="text-muted-foreground">set by {effortSourceLabel(e.source)}</span>
              {plans && plan !== 'auto' ? (
                <Badge tone="muted">{plan === 'planned' ? 'planned' : 'no plan'}</Badge>
              ) : null}
            </div>
            <Reasons reasons={e.reasons ?? []} />
            {e.escalations?.length ? (
              <p className="text-body-sm text-muted-foreground">
                Raised through {[...e.escalations, e.level].map(levelLabel).join(' → ')}
              </p>
            ) : null}
            {review ? (
              <div className="flex flex-col gap-1 border-t border-border pt-3">
                <span className="flex flex-wrap items-center gap-2">
                  <span className="text-label text-muted-foreground">Self review</span>
                  {review.skipped ? (
                    <Badge tone="muted">skipped as trivial</Badge>
                  ) : (
                    <LevelBadge level={review.level} />
                  )}
                </span>
                <Reasons reasons={review.reasons ?? []} />
              </div>
            ) : null}
            {plans && plan !== 'skipped' ? <PlanText id={t.id} /> : null}
          </>
        ) : (
          <p className="text-muted-foreground">
            Not assessed yet; it runs at the project default until triage or a person sets it.
          </p>
        )}
        {analyze ? null : (
          <div className="border-t border-border pt-3">
            <EffortEdit ticket={t} />
          </div>
        )}
      </Card>
    </section>
  )
}
