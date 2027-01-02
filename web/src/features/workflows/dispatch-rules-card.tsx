import {
  ArrowDown,
  ArrowUp,
  GitPullRequestArrow,
  Info,
  Pencil,
  Plus,
  Tag,
  Trash2,
} from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { Callout, EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { useProject } from '@/features/projects/project-context'
import { useDispatchRules, useSaveDispatchRules } from '@/lib/api/workflow-queries'
import type { DispatchAction, DispatchRule } from '@/lib/api/workflow-types'
import { ACTIONS, EVENTS, describeRule, moveRule } from '@/lib/dispatch-rules'
import { cn } from '@/lib/utils'
import { DispatchRuleDialog } from './dispatch-rule-dialog'

const ACTION_TONE: Record<DispatchAction, 'primary' | 'info' | 'muted'> = {
  takeover: 'primary',
  babysit: 'info',
  ignore: 'muted',
}

const eventLabel = (rule: DispatchRule) => EVENTS.find((e) => e.value === rule.event)?.label ?? ''
const actionLabel = (rule: DispatchRule) =>
  ACTIONS.find((a) => a.value === rule.action)?.label ?? ''

function RuleRow({
  rule,
  place,
  last,
  busy,
  onToggle,
  onMove,
  onEdit,
  onRemove,
}: {
  rule: DispatchRule
  /** Its place in the list, from 1. */
  place: number
  last: boolean
  busy: boolean
  onToggle: (enabled: boolean) => void
  onMove: (by: -1 | 1) => void
  onEdit: () => void
  onRemove: () => void
}) {
  const name = `rule ${place}`
  const labeled = rule.event === 'labeled'
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-border px-4 py-3 first:border-t-0 sm:flex-nowrap">
      <span className="w-5 shrink-0 text-label text-muted-foreground tabular-nums">{place}</span>
      <div
        className={cn(
          'flex min-w-0 flex-1 flex-col gap-1.5',
          !rule.enabled && 'text-muted-foreground opacity-60',
        )}
      >
        <p
          className="truncate text-control font-semibold text-foreground"
          title={describeRule(rule)}
        >
          {eventLabel(rule)}
          {labeled && rule.label ? <span className="font-mono"> {rule.label}</span> : null}
        </p>
        <div className="flex flex-wrap gap-1.5">
          {!labeled && rule.label ? (
            <Badge tone="neutral">
              <Tag aria-hidden="true" />
              {rule.label}
            </Badge>
          ) : null}
          <Badge tone="neutral">
            {rule.authors.length ? `by ${rule.authors.join(', ')}` : 'anyone'}
          </Badge>
          {rule.base ? <Badge tone="neutral">into {rule.base}</Badge> : null}
          {rule.include_drafts ? <Badge tone="neutral">drafts too</Badge> : null}
        </div>
      </div>
      <Badge tone={ACTION_TONE[rule.action]} className="shrink-0">
        {actionLabel(rule)}
      </Badge>
      <Switch
        aria-label={`Enable ${name}`}
        checked={rule.enabled}
        disabled={busy}
        onCheckedChange={onToggle}
      />
      <div className="flex shrink-0">
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Move ${name} up`}
          disabled={busy || place === 1}
          onClick={() => onMove(-1)}
        >
          <ArrowUp />
        </Button>
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Move ${name} down`}
          disabled={busy || last}
          onClick={() => onMove(1)}
        >
          <ArrowDown />
        </Button>
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Edit ${name}`}
          disabled={busy}
          onClick={onEdit}
        >
          <Pencil />
        </Button>
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Remove ${name}`}
          disabled={busy}
          onClick={onRemove}
        >
          <Trash2 />
        </Button>
      </div>
    </li>
  )
}

/** Which of the project's open pull requests Amaru adopts when they show an event. */
export function DispatchRulesCard() {
  const { project } = useProject()
  const rules = useDispatchRules(project.repo)
  const save = useSaveDispatchRules(project.repo)
  /**
   * The rule the dialog edits, by its id, or 'new' to add one. By id, not by
   * place: the list can load again while a dialog is open, after a change made
   * in another tab.
   */
  const [editing, setEditing] = useState<number | 'new' | null>(null)
  /** The id of the rule to remove. */
  const [removing, setRemoving] = useState<number | null>(null)
  const list = rules.data ?? []
  const placeOf = (id: number | null) => list.findIndex((r) => r.id === id)
  const elsewhere = project.jira
    ? 'Its issues come from Jira'
    : project.tickets_from
      ? `Its issues come from ${project.tickets_from}`
      : null

  /** Save the whole list; a toast says what the daemon refused. */
  const store = async (next: DispatchRule[], done: string) => {
    try {
      await save.mutateAsync(next)
      toast.success(done)
    } catch (error) {
      toast.error('Could not save the dispatch rules', errorText(error))
    }
  }

  const editedRule = typeof editing === 'number' ? list[placeOf(editing)] : undefined
  const removed = removing === null ? undefined : list[placeOf(removing)]
  return (
    <Card>
      <CardHeader className="flex-row flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-64 flex-1 flex-col gap-1">
          <CardTitle>Dispatch rules</CardTitle>
          <CardDescription>
            Adopt the project&apos;s open pull requests when one shows an event and matches. The
            first enabled rule that matches one of the events seen at a check decides. An ignore
            rule covers only those events: a label added later can match another rule. Amaru never
            adopts its own pull requests.
          </CardDescription>
        </div>
        {/* Only once the list is known: a save sends the whole list. */}
        <Button
          size="sm"
          variant="primary"
          disabled={!rules.data}
          onClick={() => setEditing('new')}
        >
          <Plus />
          Add a rule
        </Button>
      </CardHeader>
      {elsewhere ? (
        <Callout tone="warning" icon={Info} className="mx-5 mt-4">
          {elsewhere}: this project cannot adopt pull requests, so its rules do nothing.
        </Callout>
      ) : null}
      {rules.isError ? (
        <ErrorState className="m-5" error={rules.error} retry={() => void rules.refetch()} />
      ) : !rules.data ? (
        <Skeleton className="m-5 h-24" />
      ) : list.length === 0 ? (
        <EmptyState icon={GitPullRequestArrow} title="No dispatch rules">
          Amaru adopts a pull request only when you ask it to.
        </EmptyState>
      ) : (
        <ol aria-label="Dispatch rules" className="flex flex-col border-t border-border">
          {list.map((rule, index) => (
            <RuleRow
              key={rule.id ?? `new-${index}`}
              rule={rule}
              place={index + 1}
              last={index === list.length - 1}
              busy={save.isPending}
              onToggle={(enabled) =>
                void store(
                  list.map((r, i) => (i === index ? { ...r, enabled } : r)),
                  enabled ? `Enabled rule ${index + 1}` : `Disabled rule ${index + 1}`,
                )
              }
              onMove={(by) => void store(moveRule(list, index, by), 'Saved the order')}
              onEdit={() => setEditing(rule.id ?? null)}
              onRemove={() => setRemoving(rule.id ?? null)}
            />
          ))}
        </ol>
      )}
      {editing !== null ? (
        <DispatchRuleDialog
          key={editing}
          rule={editedRule}
          labels={project.labels}
          onOpenChange={(open) => (open ? null : setEditing(null))}
          onSave={async (rule) => {
            const place = editing === 'new' ? -1 : placeOf(editing)
            if (editing !== 'new' && place < 0) {
              throw new Error('This rule was removed meanwhile.')
            }
            const next =
              editing === 'new' ? [...list, rule] : list.map((r, i) => (i === place ? rule : r))
            // The dialog shows what the daemon refuses and stays open.
            await save.mutateAsync(next)
            toast.success(editing === 'new' ? 'Added the rule' : 'Saved the rule')
          }}
        />
      ) : null}
      <Confirm
        open={removing !== null}
        onOpenChange={(open) => (open ? null : setRemoving(null))}
        title={`Remove rule ${placeOf(removing) + 1}?`}
        description={removed ? `${describeRule(removed)}. It adopts no more pull requests.` : ''}
        confirm="Remove"
        destructive
        onConfirm={() => {
          const place = placeOf(removing)
          if (place < 0) {
            toast.error('Could not remove the rule', 'It was removed meanwhile.')
            return
          }
          void store(
            list.filter((_, i) => i !== place),
            `Removed rule ${place + 1}`,
          )
        }}
      />
    </Card>
  )
}
