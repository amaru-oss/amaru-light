import { Cable, Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { EdgeOn, Graph, WorkflowEdge } from '@/lib/api/workflow-types'
import { EDGE_LABEL, conditionPaths, edgeKinds } from '@/lib/workflows'
import { Drawer, Problems } from './drawer'
import { ChoiceField, TextField } from './form-bits'

function ConditionEditor({
  edge,
  graph,
  onChange,
  readOnly,
}: {
  edge: WorkflowEdge
  graph: Graph
  onChange: (edge: WorkflowEdge) => void
  readOnly: boolean
}) {
  const paths = conditionPaths(graph)
  return (
    <div className="flex flex-col gap-2">
      <TextField
        label="Condition"
        value={edge.when ?? ''}
        onChange={(when) => onChange({ ...edge, when: when.trim() ? when : null })}
        disabled={readOnly}
        hint={
          'A CEL expression, e.g. wait_for_signal.signal == "MERGED". Empty is the default branch.'
        }
      />
      {paths.length > 0 ? (
        <p className="text-body-sm text-muted-foreground">
          Reads: <span className="font-mono">{paths.join(', ')}</span>
        </p>
      ) : null}
    </div>
  )
}

/** A connection's properties: the outcome it follows and its condition. */
export function EdgeDrawer({
  edge,
  graph,
  issues,
  readOnly,
  onChange,
  onDelete,
  onClose,
}: {
  edge: WorkflowEdge
  graph: Graph
  issues: string[]
  readOnly: boolean
  onChange: (edge: WorkflowEdge) => void
  onDelete: () => void
  onClose: () => void
}) {
  const source = graph.nodes.find((n) => n.id === edge.from)
  const target = graph.nodes.find((n) => n.id === edge.to)
  const kinds = source ? edgeKinds(source.kind) : (['completed'] as EdgeOn[])
  return (
    <Drawer
      open
      onClose={onClose}
      icon={Cable}
      kicker="Connection"
      title={`${source?.name ?? edge.from} → ${target?.name ?? edge.to}`}
      description={edge.id}
      footer={
        readOnly ? null : (
          <Button size="sm" variant="destructive" className="ml-auto" onClick={onDelete}>
            <Trash2 />
            Delete connection
          </Button>
        )
      }
    >
      <Problems issues={issues} />
      <ChoiceField
        label="Follows"
        value={edge.on ?? 'completed'}
        onChange={(on) => onChange({ ...edge, on })}
        disabled={readOnly || kinds.length < 2}
        options={kinds.map((k) => ({ value: k, label: EDGE_LABEL[k] }))}
        hint={
          edge.on === 'handover'
            ? 'The agent may hand its work to this agent step, with its context.'
            : 'Which outcome of the step before takes this connection.'
        }
      />
      <TextField
        label="Label"
        value={edge.label ?? ''}
        onChange={(label) => onChange({ ...edge, label })}
        disabled={readOnly}
        hint="Shown on the canvas."
      />
      {source?.kind === 'condition' ? (
        <ConditionEditor edge={edge} graph={graph} onChange={onChange} readOnly={readOnly} />
      ) : null}
    </Drawer>
  )
}
