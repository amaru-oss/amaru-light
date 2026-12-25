import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useBlocker, useNavigate } from '@tanstack/react-router'
import { Copy, FileWarning, PencilLine, Rocket, Save } from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { useProject } from '@/features/projects/project-context'
import {
  useCreateWorkflow,
  usePublish,
  useSaveDraft,
  workflowQuery,
} from '@/lib/api/workflow-queries'
import type { Item, Workflow, WorkflowVersion } from '@/lib/api/workflow-types'
import { leavesGraph, reviews } from '@/lib/workflows'
import { Designer } from './designer'
import { EditorActions } from './editor-layout'
import { UseWorkflowDialog } from './use-workflow-dialog'

export interface DesignerSearch {
  v?: number
  node?: string
}

/** The version the page shows: the asked one, else the draft, else the newest. */
function chosenVersion(versions: WorkflowVersion[], flow: Workflow, asked?: number) {
  const by = (v: number | null | undefined) => versions.find((x) => x.version === v)
  return by(asked) ?? by(flow.draft) ?? by(flow.published) ?? versions.at(-1)
}

function VersionSelect({
  versions,
  current,
  onChange,
}: {
  versions: WorkflowVersion[]
  current: number
  onChange: (v: number) => void
}) {
  return (
    <Select value={String(current)} onValueChange={(v) => onChange(Number(v))}>
      <SelectTrigger aria-label="Version" className="h-8 w-auto min-w-36">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {versions.toReversed().map((v) => (
          <SelectItem
            key={v.version}
            value={String(v.version)}
            description={v.published_at ? 'Published' : 'Draft'}
          >
            Version {v.version}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}

/** Copy a workflow that cannot change, and open the copy. */
function CopyButton({ flow }: { flow: Workflow }) {
  const { project, owner, name } = useProject()
  const navigate = useNavigate()
  const create = useCreateWorkflow()
  const copy = async () => {
    try {
      const { workflow } = await create.mutateAsync({
        name: `${flow.name} copy`,
        description: flow.description,
        repo: project.repo,
        from: flow.id,
      })
      toast.success(`Copied as ${workflow.name}`)
      void navigate({
        to: '/projects/$owner/$name/workflows/$id',
        params: { owner, name, id: workflow.id },
      })
    } catch (error) {
      toast.error('Could not copy the workflow', errorText(error))
    }
  }
  return (
    <Button size="sm" onClick={() => void copy()} disabled={create.isPending}>
      <Copy />
      Copy to edit
    </Button>
  )
}

/** One workflow's graph: drawn, edited as a draft, checked and published. */
export function DesignerPage({
  id,
  version: asked,
  node,
  onSearch,
}: {
  id: string
  version?: number
  node?: string
  /** Change the address; `saved` when no change is left to warn about. */
  onSearch: (next: DesignerSearch, saved?: boolean) => void
}) {
  const detail = useQuery({ ...workflowQuery(id), placeholderData: keepPreviousData })
  const save = useSaveDraft(id)
  const publish = usePublish(id)
  const [dirty, setDirty] = useState(false)
  const [editing, setEditing] = useState(false)
  /** What the version just published runs on, while the page offers to use it. */
  const [offered, setOffered] = useState<Item | null>(null)

  useBlocker({
    shouldBlockFn: ({ current, next }) =>
      leavesGraph(current, next) &&
      !window.confirm('Leave the designer? Your changes are not saved.'),
    enableBeforeUnload: () => dirty,
    disabled: !dirty,
  })

  if (detail.isError) return <ErrorState error={detail.error} retry={() => void detail.refetch()} />
  if (!detail.data) return <Skeleton className="m-6 flex-1" />
  const { workflow: flow, versions } = detail.data
  const version = chosenVersion(versions, flow, asked)
  if (!version) {
    return <EmptyState icon={FileWarning} title="This workflow has no versions" />
  }
  const published = version.published_at !== null
  const readOnly = flow.builtin || (published && !editing)

  const saveDraft = async (graph: WorkflowVersion['graph']) => {
    try {
      const saved = await save.mutateAsync({ graph })
      setDirty(false)
      setEditing(false)
      toast.success(
        `Saved draft v${saved.version}`,
        saved.issues.length
          ? `${saved.issues.length} problems to fix before publishing.`
          : 'Ready to publish.',
      )
      // The blocker still holds the state from before the save.
      if (saved.version !== version.version) onSearch({ v: saved.version }, true)
      return saved
    } catch (error) {
      toast.error('Could not save the draft', errorText(error))
      return null
    }
  }

  const publishDraft = async (graph: WorkflowVersion['graph']) => {
    const draft = dirty ? await saveDraft(graph) : version
    if (!draft) return
    try {
      await publish.mutateAsync(draft.version)
      setOffered(reviews(graph) ? 'pull_request' : 'issue')
      toast.success(`Published v${draft.version}`, 'New runs use it; running ones keep theirs.')
    } catch (error) {
      toast.error('Not published', errorText(error))
    }
  }

  const versionActions = (
    <>
      {dirty ? <Badge tone="muted">Unsaved changes</Badge> : null}
      <VersionSelect
        versions={versions}
        current={version.version}
        onChange={(v) => {
          setEditing(false)
          onSearch({ v })
        }}
      />
      {flow.builtin ? <CopyButton flow={flow} /> : null}
      {!flow.builtin && readOnly ? (
        flow.draft && flow.draft !== version.version ? (
          <Button size="sm" onClick={() => onSearch({ v: flow.draft ?? undefined })}>
            <PencilLine />
            Open the draft
          </Button>
        ) : (
          <Button size="sm" onClick={() => setEditing(true)}>
            <PencilLine />
            Edit as a new draft
          </Button>
        )
      ) : null}
    </>
  )

  return (
    <>
      <Designer
        key={`${version.workflow_id}-${version.version}`}
        version={version}
        readOnly={readOnly}
        selected={node}
        onSelect={(next) => onSearch({ v: asked, node: next })}
        onDirty={setDirty}
        renderActions={(graph, problems) => (
          <EditorActions>
            {versionActions}
            {readOnly ? null : (
              <>
                <Button
                  size="sm"
                  onClick={() => void saveDraft(graph)}
                  disabled={save.isPending || (!dirty && !editing)}
                >
                  <Save />
                  Save draft
                </Button>
                <Confirm
                  trigger={
                    <Button
                      size="sm"
                      variant="primary"
                      disabled={problems > 0 || publish.isPending || (published && !dirty)}
                    >
                      <Rocket />
                      Publish
                    </Button>
                  }
                  title="Publish this version?"
                  description="It freezes: new runs use it, runs already going keep the version they started with."
                  confirm="Publish"
                  cancel="Not yet"
                  onConfirm={() => void publishDraft(graph)}
                />
              </>
            )}
          </EditorActions>
        )}
      />
      {offered ? (
        <UseWorkflowDialog
          id={flow.id}
          name={flow.name}
          item={offered}
          onClose={() => setOffered(null)}
        />
      ) : null}
    </>
  )
}
