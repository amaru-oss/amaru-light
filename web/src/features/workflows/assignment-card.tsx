import { ArrowDown, ArrowUp, LoaderCircle, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { useProject } from '@/features/projects/project-context'
import { useSetMappings } from '@/lib/api/workflow-queries'
import type { Item, Mapping, Workflow } from '@/lib/api/workflow-types'
import type { Project } from '@/lib/api/types'
import { noBackport } from '@/lib/project-settings'
import { ITEMS, type Assignment, fromAssignment, moveRow, toAssignment } from '@/lib/workflows'
import { WorkflowSelect } from './workflow-select'

const TITLE: Record<Item, string> = {
  issue: 'Issues',
  pull_request: 'Pull requests to review',
  backport: 'Pull requests to backport',
  broken_build: 'Broken builds',
}

const LABEL = {
  name: 'label',
  hint: 'label',
  add: 'Add a label',
  rest: 'Any other label, or none',
}

/** What a row of an item type goes by, and what its last row takes. */
const BY: Record<Item, { name: string; hint: string; add: string; rest: string }> = {
  issue: LABEL,
  pull_request: LABEL,
  backport: LABEL,
  broken_build: {
    name: 'GitHub Actions workflow',
    hint: 'name',
    add: 'Add a GitHub Actions workflow',
    rest: 'Any other',
  },
}

/** What the intake takes by itself, which the assignment does not change. */
function intakeOf(project: Project, item: Item): string {
  if (item === 'issue') return 'The intake settings say which ones come in.'
  if (item === 'backport') {
    const { enabled, label_prefix } = project.settings.backport ?? noBackport
    return enabled
      ? `The project settings take the merged ones labelled ${label_prefix}<branch>.`
      : 'Automatic backports are off: only those you ask Amaru for.'
  }
  if (item === 'broken_build')
    return project.settings.intake.broken_builds
      ? 'Those of the base branch, by the name of their GitHub Actions workflow.'
      : 'The intake settings do not watch the builds of the base branch.'
  const review = project.settings.pr_review
  if (!review?.enabled) return 'Automatic review is off: only those you ask Amaru to review.'
  const by = [
    review.labels.length ? `labelled ${review.labels.join(' or ')}` : '',
    review.requested_from.length
      ? `with a review requested from ${review.requested_from.join(' or ')}`
      : '',
  ].filter(Boolean)
  return by.length
    ? `The project settings take those ${by.join(' and ')}.`
    : 'The project settings take every one that people open.'
}

/** A row while it is edited: `key` stays when its label or place changes. */
type KeyedRow = Mapping & { key: string }

interface Draft extends Assignment {
  rows: KeyedRow[]
}

const savedKey = (item: Item, label: string) => `${item}:${label.trim().toLowerCase()}`

function toDraft(mappings: Mapping[]): Draft {
  const { rows, any } = toAssignment(mappings)
  return { rows: rows.map((r) => ({ ...r, key: savedKey(r.item, r.label) })), any }
}

interface RowProps {
  row: Mapping
  /** Its place among the rows of its item type, from 1. */
  place: number
  last: boolean
  /** The label is the one the project settings take for analysis. */
  fixed: boolean
  workflows: Workflow[]
  onChange: (next: Partial<Mapping>) => void
  onMove: (by: -1 | 1) => void
  onRemove: () => void
}

function LabelRow({ row, place, last, fixed, workflows, onChange, onMove, onRemove }: RowProps) {
  const name = row.label || `row ${place}`
  return (
    <li className="flex flex-wrap items-center gap-2 sm:flex-nowrap">
      <Input
        aria-label={`${TITLE[row.item]}: ${BY[row.item].name} ${place}`}
        list="assignment-labels"
        placeholder={BY[row.item].hint}
        className="w-full font-mono sm:w-52"
        value={row.label}
        disabled={fixed}
        title={fixed ? 'The analyze label of the project settings' : undefined}
        onChange={(e) => onChange({ label: e.target.value })}
      />
      <WorkflowSelect
        item={row.item}
        value={row.workflow_id}
        onChange={(workflow_id) => onChange({ workflow_id })}
        workflows={workflows}
        className="min-w-0 flex-1"
        label={`Workflow for ${name}`}
      />
      <div className="flex shrink-0">
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Move ${name} up`}
          disabled={place === 1}
          onClick={() => onMove(-1)}
        >
          <ArrowUp />
        </Button>
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Move ${name} down`}
          disabled={last}
          onClick={() => onMove(1)}
        >
          <ArrowDown />
        </Button>
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={`Remove ${name}`}
          disabled={fixed}
          onClick={onRemove}
        >
          <Trash2 />
        </Button>
      </div>
    </li>
  )
}

function ItemSection({
  item,
  draft,
  onChange,
  workflows,
}: {
  item: Item
  draft: Draft
  onChange: (next: Draft) => void
  workflows: Workflow[]
}) {
  const { project } = useProject()
  const setRows = (rows: KeyedRow[]) => onChange({ ...draft, rows })
  const mine = draft.rows.flatMap((row, index) => (row.item === item ? [{ row, index }] : []))
  // The row as it was saved: one that is being typed is not the setting's yet.
  const analyze = item === 'issue' ? savedKey(item, project.analyze_label ?? '') : undefined
  return (
    <section aria-label={TITLE[item]} className="flex min-w-0 flex-1 flex-col gap-3">
      <div className="flex flex-col gap-0.5">
        <h3 className="text-control font-semibold text-foreground">{TITLE[item]}</h3>
        <p className="text-label text-muted-foreground">{intakeOf(project, item)}</p>
      </div>
      <ol className="flex flex-col gap-2">
        {mine.map(({ row, index }, i) => (
          <LabelRow
            key={row.key}
            row={row}
            place={i + 1}
            last={i === mine.length - 1}
            fixed={row.key === analyze}
            workflows={workflows}
            onChange={(next) =>
              setRows(draft.rows.map((r, j) => (j === index ? { ...r, ...next } : r)))
            }
            onMove={(by) => setRows(moveRow(draft.rows, index, by))}
            onRemove={() => setRows(draft.rows.filter((_, j) => j !== index))}
          />
        ))}
        <li className="flex flex-wrap items-center gap-2 sm:flex-nowrap">
          <span className="w-full shrink-0 text-control text-muted-foreground sm:w-52">
            {mine.length ? BY[item].rest : 'All of them'}
          </span>
          <WorkflowSelect
            item={item}
            value={draft.any[item]}
            onChange={(id) => onChange({ ...draft, any: { ...draft.any, [item]: id } })}
            workflows={workflows}
            className="min-w-0 flex-1"
            label={`Workflow for any other: ${TITLE[item]}`}
          />
        </li>
      </ol>
      <Button
        size="sm"
        variant="ghost"
        className="self-start"
        onClick={() =>
          setRows([
            ...draft.rows,
            { item, label: '', workflow_id: draft.any[item], key: `new:${Date.now()}` },
          ])
        }
      >
        <Plus />
        {BY[item].add}
      </Button>
    </section>
  )
}

/** Which workflow runs the project's issues, pull requests to review or backport, and broken builds. */
export function AssignmentCard({
  workflows,
  mappings,
}: {
  workflows: Workflow[]
  mappings: Mapping[]
}) {
  const { project } = useProject()
  const save = useSetMappings(project.repo)
  /** What was changed and not saved; none shows what the project has. */
  const [draft, setDraft] = useState<Draft | null>(null)
  const [refused, setRefused] = useState<string | null>(null)
  const shown = draft ?? toDraft(mappings)
  const unnamed = shown.rows.some((r) => !r.label.trim())

  const change = (next: Draft | null) => {
    setDraft(next)
    setRefused(null)
  }
  const submit = async () => {
    try {
      await save.mutateAsync(fromAssignment(shown))
      toast.success('Saved the assignment', 'New tickets use it; running ones keep theirs.')
      change(null)
    } catch (error) {
      setRefused(errorText(error))
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Assignment</CardTitle>
        <CardDescription>
          Which workflow runs what comes in. The first row that names an item decides.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-6 lg:grid-cols-2 lg:gap-8">
        <datalist id="assignment-labels">
          {[...new Set([...project.labels, ...(project.settings.pr_review?.labels ?? [])])].map(
            (l) => (
              <option key={l} value={l}>
                {l}
              </option>
            ),
          )}
        </datalist>
        {ITEMS.map((item) => (
          <ItemSection
            key={item}
            item={item}
            draft={shown}
            onChange={change}
            workflows={workflows}
          />
        ))}
      </CardContent>
      {draft ? (
        <CardFooter className="flex-wrap justify-end">
          {refused ? (
            <p role="alert" className="mr-auto text-label text-destructive">
              {refused}
            </p>
          ) : unnamed ? (
            <p id="assignment-unnamed" className="mr-auto text-label text-muted-foreground">
              Give each row a name, or remove it. The last row is for any other.
            </p>
          ) : null}
          <Button size="sm" onClick={() => change(null)} disabled={save.isPending}>
            Discard
          </Button>
          <Button
            size="sm"
            variant="primary"
            onClick={() => void submit()}
            disabled={unnamed || save.isPending}
            aria-describedby={unnamed ? 'assignment-unnamed' : undefined}
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : null}
            Save
          </Button>
        </CardFooter>
      ) : null}
    </Card>
  )
}
