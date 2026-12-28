import { useQuery } from '@tanstack/react-query'
import {
  Panel,
  ReactFlowProvider,
  useEdgesState,
  useNodesState,
  useReactFlow,
  type Connection,
  type EdgeChangeset,
  type NodeChangeset,
} from '@xyflow/react'
import { CircleAlert, CircleCheck, type LucideIcon } from 'lucide-react'
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { pluginsQuery } from '@/lib/api/plugin-queries'
import type { PluginVersion } from '@/lib/api/plugin-types'
import { infoQuery } from '@/lib/api/queries'
import { validateQuery } from '@/lib/api/workflow-queries'
import type {
  Graph,
  Issue,
  NodeKind,
  WorkflowEdge,
  WorkflowNode,
  WorkflowVersion,
} from '@/lib/api/workflow-types'
import {
  KIND_LABEL,
  edgeLabel,
  freshId,
  fromFlow,
  issuesBy,
  newNode,
  nextEdgeOn,
  quickIssues,
  toFlow,
  type FlowEdge,
  type StepNode,
} from '@/lib/workflows'
import { newPluginNode, versionToUse } from '@/lib/plugins'
import { EdgeDrawer } from './edge-drawer'
import { NodeDrawer } from './node-drawer'
import { KIND_ICON } from './step-node'
import { WorkflowCanvas, styleEdges } from './workflow-canvas'

/** The steps to add, besides the installed plugins. */
type Added = Exclude<NodeKind, 'plugin'>
const PALETTE: Added[] = ['agent', 'human', 'system', 'condition', 'fork', 'join', 'terminal']

/** The graph without positions: what the checks read. */
function checkedJson(graph: Graph): string {
  return JSON.stringify({
    ...graph,
    nodes: graph.nodes.map((n) => ({ ...n, position: undefined })),
  })
}

/** The server's issues for the graph, asked once edits settle; quick ones meanwhile. */
function useIssues(graph: Graph): Issue[] {
  const json = checkedJson(graph)
  const [settled, setSettled] = useState(json)
  useEffect(() => {
    const timer = setTimeout(() => setSettled(json), 400)
    return () => clearTimeout(timer)
  }, [json])
  const server = useQuery(validateQuery(settled))
  return settled === json && server.data && !server.isPlaceholderData
    ? server.data.issues
    : quickIssues(graph)
}

/** The installed plugins a person can add as a step, by name. */
function usePluginSteps(): { plugins: PluginVersion[]; failed: boolean } {
  const { data = [], isLoadingError } = useQuery(pluginsQuery)
  const plugins = data
    .filter((p) => p.enabled)
    .flatMap((p) => versionToUse(p) ?? [])
    .toSorted((a, b) => a.manifest.name.localeCompare(b.manifest.name))
  return { plugins, failed: isLoadingError }
}

function PaletteButton({
  icon: Icon,
  label,
  onClick,
}: {
  icon: LucideIcon
  label: string
  onClick: () => void
}) {
  return (
    <Button size="sm" variant="ghost" className="max-w-56 justify-start" onClick={onClick}>
      <Icon />
      <span className="truncate">{label}</span>
    </Button>
  )
}

function Palette({ onAdd }: { onAdd: (what: Added | PluginVersion) => void }) {
  const { plugins, failed } = usePluginSteps()
  return (
    <div
      className="flex max-h-[calc(100dvh-14rem)] flex-col gap-1 overflow-y-auto rounded-lg border border-border bg-card p-1.5 shadow-sm"
      role="toolbar"
      aria-label="Add a step"
      aria-orientation="vertical"
    >
      {PALETTE.map((kind) => (
        <PaletteButton
          key={kind}
          icon={KIND_ICON[kind]}
          label={KIND_LABEL[kind]}
          onClick={() => onAdd(kind)}
        />
      ))}
      {plugins.length || failed ? (
        <p className="mt-1 border-t border-border px-3 pt-2 pb-1 text-caption font-semibold tracking-wide text-muted-foreground uppercase">
          Plugins
        </p>
      ) : null}
      {failed ? (
        <p role="alert" className="max-w-40 px-3 pb-1 text-label font-normal text-destructive">
          Could not load them.
        </p>
      ) : null}
      {plugins.map((v) => (
        <PaletteButton
          key={v.manifest.id}
          icon={KIND_ICON.plugin}
          label={v.manifest.name}
          onClick={() => onAdd(v)}
        />
      ))}
    </div>
  )
}

function ProblemList({ issues, onPick }: { issues: Issue[]; onPick: (issue: Issue) => void }) {
  if (issues.length === 0) {
    return (
      <p className="flex items-center gap-2 text-body-sm text-success">
        <CircleCheck className="size-4" aria-hidden="true" />
        No problems: this version can be published.
      </p>
    )
  }
  return (
    <div className="flex flex-col gap-2">
      <p className="flex items-center gap-2 text-body-sm text-destructive">
        <CircleAlert className="size-4" aria-hidden="true" />
        {issues.length} {issues.length === 1 ? 'problem' : 'problems'} to fix before publishing
      </p>
      <ul className="flex flex-col gap-1">
        {issues.map((i, n) => (
          <li key={n}>
            <button
              type="button"
              className="text-left text-body-sm text-muted-foreground hover:text-foreground hover:underline disabled:no-underline"
              disabled={!i.node && !i.edge}
              onClick={() => onPick(i)}
            >
              {i.node || i.edge ? (
                <span className="font-mono text-foreground">{i.node ?? i.edge}: </span>
              ) : null}
              {i.message}
            </button>
          </li>
        ))}
      </ul>
    </div>
  )
}

interface Props {
  version: WorkflowVersion
  readOnly: boolean
  selected?: string
  onSelect: (node: string | undefined) => void
  onDirty: (dirty: boolean) => void
  renderActions: (graph: Graph, problems: number) => ReactNode
}

function Editor({ version, readOnly, selected, onSelect, onDirty, renderActions }: Props) {
  const initial = useMemo(() => toFlow(version.graph, version.issues), [version])
  const [nodes, setNodes, applyNodes] = useNodesState<StepNode>(initial.nodes)
  const [edges, setEdges, applyEdges] = useEdgesState<FlowEdge>(initial.edges)
  const [start, setStart] = useState(version.graph.start)
  const [edgeId, setEdgeId] = useState<string | null>(null)
  const { screenToFlowPosition } = useReactFlow()
  const box = useRef<HTMLDivElement>(null)
  const { data: info } = useQuery(infoQuery)

  const graph = useMemo(() => fromFlow(nodes, edges, start), [nodes, edges, start])
  const issues = useIssues(graph)
  const by = useMemo(() => issuesBy(issues), [issues])
  const changed = () => onDirty(true)

  const shownNodes = nodes.map((n) => ({
    ...n,
    selected: n.id === selected,
    data: { ...n.data, start: n.id === start, issues: by.nodes.get(n.id) ?? [] },
  }))
  const shownEdges = styleEdges(
    edges.map((e) => ({
      ...e,
      data: e.data && { ...e.data, issues: by.edges.get(e.id) ?? [] },
    })),
    edgeId,
  )

  const onNodesChange = (set: NodeChangeset<StepNode>) => {
    applyNodes(set)
    const changes = set.toArray()
    if (changes.some((c) => c.type === 'remove' || (c.type === 'position' && c.dragging === false)))
      changed()
    if (changes.some((c) => c.type === 'remove' && c.id === selected)) onSelect(undefined)
  }
  const onEdgesChange = (set: EdgeChangeset<FlowEdge>) => {
    applyEdges(set)
    const changes = set.toArray()
    if (changes.some((c) => c.type === 'remove')) {
      changed()
      if (changes.some((c) => c.type === 'remove' && c.id === edgeId)) setEdgeId(null)
    }
  }

  const onConnect = (c: Connection) => {
    const source = nodes.find((n) => n.id === c.source)?.data.node
    if (!source || c.source === c.target) return
    const edge: WorkflowEdge = {
      id: freshId(
        `${c.source}-${c.target}`,
        edges.map((e) => e.id),
      ),
      from: c.source,
      to: c.target,
      on: nextEdgeOn(source, graph),
    }
    setEdges((list) => [
      ...list,
      {
        id: edge.id,
        source: edge.from,
        target: edge.to,
        label: edgeLabel(edge),
        data: { edge, issues: [], taken: false },
      },
    ])
    changed()
    onSelect(undefined)
    setEdgeId(edge.id)
  }

  const add = (what: Added | PluginVersion) => {
    const rect = box.current?.getBoundingClientRect()
    const at = screenToFlowPosition({
      x: (rect?.left ?? 0) + (rect?.width ?? 0) / 2 - 112,
      y: (rect?.top ?? 0) + (rect?.height ?? 0) / 2 - 30,
    })
    const id = freshId(
      typeof what === 'string' ? what : what.manifest.id,
      nodes.map((n) => n.id),
    )
    const position = { x: Math.round(at.x), y: Math.round(at.y) }
    const node =
      typeof what === 'string' ? newNode(what, id, position) : newPluginNode(what, id, position)
    setNodes((list) => [
      ...list,
      {
        id,
        type: 'step',
        position,
        data: { node, start: false, issues: [], state: 'idle', monitor: false },
      },
    ])
    if (nodes.length === 0) setStart(id)
    changed()
    setEdgeId(null)
    onSelect(id)
  }

  const updateNode = (next: WorkflowNode) => {
    setNodes((list) =>
      list.map((n) => (n.id === next.id ? { ...n, data: { ...n.data, node: next } } : n)),
    )
    changed()
  }
  const updateEdge = (next: WorkflowEdge) => {
    setEdges((list) =>
      list.map((e) =>
        e.id === next.id ? { ...e, label: edgeLabel(next), data: { ...e.data!, edge: next } } : e,
      ),
    )
    changed()
  }
  const removeNode = (id: string) => {
    setNodes((list) => list.filter((n) => n.id !== id))
    setEdges((list) => list.filter((e) => e.source !== id && e.target !== id))
    changed()
    onSelect(undefined)
  }
  const removeEdge = (id: string) => {
    setEdges((list) => list.filter((e) => e.id !== id))
    changed()
    setEdgeId(null)
  }

  const node = selected ? nodes.find((n) => n.id === selected)?.data.node : undefined
  const edge = edgeId ? edges.find((e) => e.id === edgeId)?.data?.edge : undefined

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div ref={box} className="relative min-h-[28rem] flex-1 overflow-hidden">
        <WorkflowCanvas
          label={`Workflow ${version.workflow_id}, version ${version.version}`}
          nodes={shownNodes}
          edges={shownEdges}
          editable={!readOnly}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onConnect={readOnly ? undefined : onConnect}
          onNodeClick={(id) => {
            setEdgeId(null)
            onSelect(id)
          }}
          onEdgeClick={(id) => {
            onSelect(undefined)
            setEdgeId(id)
          }}
          onPaneClick={() => {
            setEdgeId(null)
            onSelect(undefined)
          }}
        >
          {readOnly ? null : (
            <Panel position="top-left">
              <Palette onAdd={add} />
            </Panel>
          )}
          {renderActions(graph, issues.length)}
        </WorkflowCanvas>
      </div>
      <div className="max-h-48 shrink-0 overflow-y-auto border-t border-border bg-card px-4 py-3">
        <ProblemList
          issues={issues}
          onPick={(i) => {
            if (i.node) {
              setEdgeId(null)
              onSelect(i.node)
            } else if (i.edge) {
              onSelect(undefined)
              setEdgeId(i.edge)
            }
          }}
        />
      </div>
      {node ? (
        <NodeDrawer
          node={node}
          start={node.id === start}
          issues={by.nodes.get(node.id) ?? []}
          edges={graph.edges}
          agents={info?.agent_options ?? []}
          readOnly={readOnly}
          onChange={updateNode}
          onStart={() => {
            setStart(node.id)
            changed()
          }}
          onDelete={() => removeNode(node.id)}
          onClose={() => onSelect(undefined)}
        />
      ) : null}
      {edge ? (
        <EdgeDrawer
          key={edge.id}
          edge={edge}
          graph={graph}
          issues={by.edges.get(edge.id) ?? []}
          readOnly={readOnly}
          onChange={updateEdge}
          onDelete={() => removeEdge(edge.id)}
          onClose={() => setEdgeId(null)}
        />
      ) : null}
    </div>
  )
}

/** The canvas of one workflow version, with its palette, problems and drawers. */
export function Designer(props: Props) {
  return (
    <ReactFlowProvider>
      <Editor {...props} />
    </ReactFlowProvider>
  )
}
