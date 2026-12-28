import { useQuery } from '@tanstack/react-query'
import {
  Activity,
  ArrowRightLeft,
  CircleCheck,
  File,
  FileText,
  GitCommitHorizontal,
  History,
  RotateCcw,
} from 'lucide-react'
import type { ReactNode } from 'react'
import { Markdown } from '@/components/app/markdown'
import { EmptyState, ErrorState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toast } from '@/components/ui/toast'
import { EventRow } from '@/features/tickets/timeline'
import { stepQuery, useRetryStep } from '@/lib/api/workflow-queries'
import type {
  AgentNode,
  Contract,
  Intervention,
  Outcome,
  StepRun,
  WorkflowNode,
} from '@/lib/api/workflow-types'
import { describe } from '@/lib/events'
import { elapsed, hm, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'
import { KIND_LABEL } from '@/lib/workflows'
import { Drawer } from './drawer'
import { InterventionForm } from './intervention-form'
import { StepStatusBadge } from './run-status'
import { KIND_ICON, nodeSummary } from './step-node'

/** The tabs of the step drawer, as the `tab` search parameter names them. */
export const STEP_TABS = ['outcome', 'attempts', 'activity', 'contract', 'handover'] as const
export type StepTab = (typeof STEP_TABS)[number]

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-caption font-semibold tracking-wide text-muted-foreground uppercase">
        {title}
      </h3>
      {children}
    </section>
  )
}

function KeyValue({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[7rem_1fr] gap-3 text-body-sm">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  )
}

function Bullets({ title, items }: { title: string; items: ReactNode[] }) {
  if (items.length === 0) return null
  return (
    <Section title={title}>
      <ul className="flex list-disc flex-col gap-1 pl-5 text-body-sm">
        {items.map((it, n) => (
          <li key={n}>{it}</li>
        ))}
      </ul>
    </Section>
  )
}

/** The step's status, which attempt it is on, how long it took and when it ended. */
function OutcomeStrip({ step, attempts }: { step: StepRun; attempts: number }) {
  const zone = useTimeZone()
  const meta = [
    `attempt ${step.attempt} of ${Math.max(attempts, step.attempt)}`,
    elapsed(step.started_at, step.finished_at),
    hm(step.finished_at ?? step.started_at, zone),
  ].filter(Boolean)
  return (
    <div className="flex flex-wrap items-center gap-2">
      <StepStatusBadge state={step.status} />
      <span className="text-label text-muted-foreground" title={stamp(step.finished_at, zone)}>
        {meta.join(' · ')}
      </span>
    </div>
  )
}

/** What the engine accepted from the step: summary, outputs, artifacts and the rest. */
function OutcomeView({ outcome }: { outcome: Outcome }) {
  const outputs = Object.entries(outcome.outputs ?? {})
  return (
    <>
      {outcome.summary ? <Markdown>{outcome.summary}</Markdown> : null}
      {outcome.error ? <Markdown className="text-destructive">{outcome.error}</Markdown> : null}
      {outputs.length ? (
        <Section title="Outputs">
          <dl className="flex flex-col gap-1.5 rounded-md bg-muted p-3">
            {outputs.map(([k, v]) => (
              <div key={k} className="grid grid-cols-[7rem_1fr] gap-3 font-mono text-code">
                <dt className="text-muted-foreground">{k}</dt>
                <dd className="min-w-0 break-words">{JSON.stringify(v)}</dd>
              </div>
            ))}
          </dl>
        </Section>
      ) : null}
      {outcome.handover ? (
        <div className="flex flex-col gap-1 rounded-md border border-info/40 bg-info/10 p-3 text-body-sm">
          <p className="flex items-center gap-2 text-info">
            <ArrowRightLeft className="size-4" aria-hidden="true" />
            Handed over to <span className="font-mono">{outcome.handover.to}</span>
          </p>
          {outcome.handover.reason ? <Markdown>{outcome.handover.reason}</Markdown> : null}
          {outcome.handover.context ? (
            <Markdown className="text-muted-foreground">{outcome.handover.context}</Markdown>
          ) : null}
        </div>
      ) : null}
      {outcome.artifacts?.length ? (
        <Section title="Artifacts">
          <ul className="flex flex-col gap-1.5">
            {outcome.artifacts.map((a) => {
              const Icon = a.kind === 'commit' ? GitCommitHorizontal : File
              return (
                <li key={a.path} className="flex min-w-0 items-center gap-2 text-body-sm">
                  <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="font-mono text-code">{a.path}</span>
                  {a.description ? (
                    <span className="truncate text-muted-foreground">{a.description}</span>
                  ) : null}
                </li>
              )
            })}
          </ul>
        </Section>
      ) : null}
      <Bullets title="Assumptions" items={outcome.assumptions ?? []} />
      <Bullets
        title="Questions left for later"
        items={(outcome.questions ?? []).map((q) => (
          <span key={q.text}>
            {q.text} {q.essential ? <Badge tone="warning">essential</Badge> : null}
          </span>
        ))}
      />
      {outcome.files?.length ? (
        <Section title="Files">
          <ul className="flex flex-col font-mono text-code break-all">
            {outcome.files.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        </Section>
      ) : null}
    </>
  )
}

/** Whose session an implement or analyze step runs in. */
function sessionOf(node: WorkflowNode) {
  return node.kind === 'system' && node.action === 'analyze'
    ? "The ticket's session, or one of its own when the workflow also changes code"
    : "The ticket's session"
}

/** Every attempt of this visit, newest first, with why one did not count. */
function Attempts({ attempts, node }: { attempts: StepRun[]; node: WorkflowNode }) {
  const zone = useTimeZone()
  // Implement and analyze steps take an agent turn too, with the ticket agent's settings.
  const builtIn =
    node.kind === 'system' && (node.action === 'implement' || node.action === 'analyze')
  const turn: Partial<AgentNode> | null = node.kind === 'agent' ? node : builtIn ? {} : null
  return (
    <>
      <ol className="flex flex-col gap-2">
        {attempts.toReversed().map((a) => (
          <li key={a.id} className="flex flex-col gap-1.5 rounded-md border border-border p-3">
            <div className="flex flex-wrap items-center gap-3 text-body-sm">
              <span className="font-mono text-muted-foreground">#{a.attempt}</span>
              <StepStatusBadge state={a.status} />
              <span className="min-w-0 flex-1 truncate font-mono text-code">{a.agent ?? '—'}</span>
              <span className="text-muted-foreground">{elapsed(a.started_at, a.finished_at)}</span>
              <span className="text-muted-foreground" title={stamp(a.started_at, zone)}>
                {hm(a.started_at, zone)}
              </span>
            </div>
            {a.outcome?.error ? (
              <Markdown className="text-destructive">{a.outcome.error}</Markdown>
            ) : null}
          </li>
        ))}
      </ol>
      {turn ? (
        <dl className="flex flex-col gap-2">
          <KeyValue label="Session">
            {turn.session === 'fresh'
              ? 'A fresh session: the agent sees only its contract'
              : builtIn
                ? sessionOf(node)
                : "Continued the ticket's session"}
          </KeyValue>
          <KeyValue label="Timeout">
            {turn.timeout_minutes
              ? `${turn.timeout_minutes} min per attempt`
              : "The ticket agent's timeout"}
          </KeyValue>
        </dl>
      ) : null}
    </>
  )
}

function ContractText({ label, value }: { label: string; value: string | undefined }) {
  return value ? (
    <Section title={label}>
      <Markdown>{value}</Markdown>
    </Section>
  ) : null
}

/** What the step was asked to do: its contract, read-only. */
function ContractView({ contract }: { contract: Partial<Contract> }) {
  return (
    <>
      <ContractText label="Objective" value={contract.objective} />
      <ContractText label="Scope" value={contract.scope} />
      <ContractText label="Context" value={contract.context} />
      <Bullets title="Constraints" items={contract.constraints ?? []} />
      <Bullets title="Expected artifacts" items={contract.artifacts ?? []} />
      <Bullets title="Done when" items={contract.criteria ?? []} />
      <Bullets title="Stop and report when" items={contract.stop ?? []} />
      <Bullets title="Hand over when" items={contract.handover ?? []} />
    </>
  )
}

/** How the work reached this step and where it went, oldest first. */
function HandoverChain({
  chain,
  names,
  onOpen,
}: {
  chain: StepRun[]
  names: Map<string, string>
  onOpen: (node: string) => void
}) {
  const zone = useTimeZone()
  const name = (id: string) => names.get(id) ?? id
  return (
    <>
      <p className="text-body-sm text-muted-foreground">
        How the work reached this step, oldest first.
      </p>
      <ol className="flex flex-col gap-3">
        {chain.map((s) => {
          const h = s.outcome!.handover!
          return (
            <li key={s.id} className="flex flex-col gap-1.5 border-l-2 border-warning/60 pl-3">
              <p className="flex flex-wrap items-center gap-2 text-body-sm">
                <button
                  type="button"
                  className="text-control hover:underline"
                  onClick={() => onOpen(s.node)}
                >
                  {name(s.node)}
                </button>
                <ArrowRightLeft className="size-3.5 text-warning" aria-hidden="true" />
                <button
                  type="button"
                  className="text-control hover:underline"
                  onClick={() => onOpen(h.to)}
                >
                  {name(h.to)}
                </button>
                <span
                  className="ml-auto text-label text-muted-foreground"
                  title={stamp(s.finished_at, zone)}
                >
                  {hm(s.finished_at, zone)}
                </span>
              </p>
              {h.reason ? (
                <Section title="Reason">
                  <Markdown>{h.reason}</Markdown>
                </Section>
              ) : null}
              {h.context ? (
                <Section title="Context for the next step">
                  <Markdown className="rounded-md bg-muted p-3 font-mono text-code">
                    {h.context}
                  </Markdown>
                </Section>
              ) : null}
            </li>
          )
        })}
      </ol>
    </>
  )
}

/** One step of a run: what it did, its attempts, its log, its contract, the handovers it
 * took part in and what it asks of you. */
export function StepDrawer({
  runId,
  node,
  step,
  open,
  chain,
  names,
  tab,
  onTab,
  onOpen,
  onClose,
}: {
  runId: number
  node: WorkflowNode
  step: StepRun | undefined
  open: Intervention | undefined
  /** Handovers to or from this step, oldest first. */
  chain: StepRun[]
  names: Map<string, string>
  tab: StepTab | undefined
  onTab: (tab: StepTab) => void
  onOpen: (node: string) => void
  onClose: () => void
}) {
  const zone = useTimeZone()
  const detail = useQuery({
    ...stepQuery(runId, step?.id ?? 0),
    enabled: step !== undefined,
  })
  const retry = useRetryStep(runId)
  const contract = node.kind === 'agent' || node.kind === 'system' ? node.contract : undefined
  const shown: StepTab[] = [
    'outcome',
    'attempts',
    'activity',
    ...(contract ? (['contract'] as const) : []),
    ...(chain.length ? (['handover'] as const) : []),
  ]
  const current = tab && shown.includes(tab) ? tab : 'outcome'
  const visit = step ? ` · visit ${step.visit}` : ''
  const who = [nodeSummary(node), step?.agent].filter(Boolean).join(' · ')

  const again = async () => {
    if (!step) return
    try {
      await retry.mutateAsync(step.id)
      toast.success(`Running ${node.name} again`)
    } catch (error) {
      toast.error('Could not run the step again', errorText(error))
    }
  }

  return (
    <Drawer
      open
      onClose={onClose}
      icon={KIND_ICON[node.kind]}
      kicker={open ? 'Waiting for you' : `${KIND_LABEL[node.kind]}${visit}`}
      title={node.name}
      description={who}
      footer={
        <div className="ml-auto flex gap-2">
          {step?.status === 'failed' && !open ? (
            <Button size="sm" disabled={retry.isPending} onClick={() => void again()}>
              <RotateCcw />
              Run again
            </Button>
          ) : null}
          <Button size="sm" variant="primary" onClick={onClose}>
            Close
          </Button>
        </div>
      }
    >
      {open ? <InterventionForm request={open} name={node.name} /> : null}
      {!step ? (
        <EmptyState icon={KIND_ICON[node.kind]} title="This step did not run" />
      ) : (
        <Tabs
          value={current}
          onValueChange={(v) => onTab(v as StepTab)}
          className="flex flex-col gap-4"
        >
          <TabsList aria-label="Step" className="-mx-5 px-2">
            <TabsTrigger value="outcome">
              <CircleCheck aria-hidden="true" />
              Outcome
            </TabsTrigger>
            <TabsTrigger value="attempts">
              <History aria-hidden="true" />
              Attempts
            </TabsTrigger>
            <TabsTrigger value="activity">
              <Activity aria-hidden="true" />
              Activity
            </TabsTrigger>
            {contract ? (
              <TabsTrigger value="contract">
                <FileText aria-hidden="true" />
                Contract
              </TabsTrigger>
            ) : null}
            {chain.length ? (
              <TabsTrigger value="handover">
                <ArrowRightLeft aria-hidden="true" />
                Handovers
              </TabsTrigger>
            ) : null}
          </TabsList>
          <TabsContent value="outcome" className="flex flex-col gap-4">
            <OutcomeStrip step={step} attempts={detail.data?.attempts.length ?? step.attempt} />
            {step.outcome ? (
              <OutcomeView outcome={step.outcome} />
            ) : (
              <p className="text-body-sm text-muted-foreground">
                {step.status === 'running' ? 'Working…' : 'No outcome yet.'}
              </p>
            )}
          </TabsContent>
          <TabsContent value="attempts" className="flex flex-col gap-4">
            {detail.data ? (
              <Attempts attempts={detail.data.attempts} node={node} />
            ) : detail.isError ? (
              <ErrorState error={detail.error} retry={() => void detail.refetch()} />
            ) : (
              <Skeleton className="h-24" />
            )}
          </TabsContent>
          <TabsContent value="activity">
            {detail.data ? (
              detail.data.events.length ? (
                <ol className="-mx-2">
                  {detail.data.events.map((e) => (
                    <EventRow key={e.id} event={e} view={describe(e, zone)} />
                  ))}
                </ol>
              ) : (
                <p className="text-body-sm text-muted-foreground">No events yet.</p>
              )
            ) : (
              <Skeleton className="h-24" />
            )}
          </TabsContent>
          {contract ? (
            <TabsContent value="contract" className="flex flex-col gap-4">
              <ContractView contract={contract} />
            </TabsContent>
          ) : null}
          {chain.length ? (
            <TabsContent value="handover" className="flex flex-col gap-3">
              <HandoverChain chain={chain} names={names} onOpen={onOpen} />
            </TabsContent>
          ) : null}
        </Tabs>
      )}
    </Drawer>
  )
}
