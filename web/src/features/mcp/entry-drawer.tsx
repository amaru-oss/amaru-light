import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import type { WanakuEntry, WanakuKind } from '@/lib/api/types'
import { inputFields } from '@/lib/wanaku'
import { EntrySwitch } from './entry-switch'

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </>
  )
}

function Fields({ entry }: { entry: WanakuEntry }) {
  const fields = inputFields(entry)
  return (
    <section className="flex flex-col gap-3">
      <h3 className="text-control">Input</h3>
      {fields.length ? (
        <ul className="flex flex-col divide-y divide-border rounded-md border border-border">
          {fields.map((f) => (
            <li key={f.name} className="flex flex-col gap-1 p-3">
              <span className="flex flex-wrap items-center gap-2">
                <span className="font-mono text-control break-all">{f.name}</span>
                {f.type ? <Badge>{f.type}</Badge> : null}
                {f.required ? <Badge tone="muted">Required</Badge> : null}
              </span>
              {f.description ? (
                <span className="text-label font-normal text-muted-foreground">
                  {f.description}
                </span>
              ) : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-body-sm text-muted-foreground">It takes nothing.</p>
      )}
      {entry.input_schema ? (
        <Collapsible className="flex flex-col gap-2">
          <CollapsibleTrigger asChild>
            <Button variant="link" className="self-start">
              JSON schema
            </Button>
          </CollapsibleTrigger>
          <CollapsibleContent>
            <pre className="overflow-x-auto rounded-md bg-muted p-3 font-mono text-label font-normal">
              {JSON.stringify(entry.input_schema, null, 2)}
            </pre>
          </CollapsibleContent>
        </Collapsible>
      ) : null}
    </section>
  )
}

/** One tool, resource or prompt: what it is, what it takes, and its switch. */
export function EntryDrawer({
  kind,
  entry,
  agents,
  onClose,
}: {
  kind: WanakuKind
  entry: WanakuEntry
  /** The namespace the agents use. */
  agents: string
  onClose: () => void
}) {
  return (
    <Sheet open onOpenChange={(open) => (open ? null : onClose())}>
      <SheetContent side="right" closeLabel="Close">
        <div className="flex flex-col gap-6 overflow-y-auto p-6">
          <div className="flex flex-col gap-1 pr-8">
            <SheetTitle className="font-mono text-subheading break-all">{entry.name}</SheetTitle>
            <SheetDescription className="text-body-sm whitespace-pre-line text-muted-foreground">
              {entry.description || 'No description'}
            </SheetDescription>
          </div>
          <div className="flex items-center justify-between gap-4 rounded-md border border-border p-3">
            <div className="flex flex-col">
              <span className="text-control">Turned on</span>
              <span className="text-label font-normal text-muted-foreground">
                {entry.namespace === agents
                  ? 'For every agent, whatever its role.'
                  : `Agents use the namespace ${agents}, so they do not see it either way.`}
              </span>
            </div>
            <EntrySwitch kind={kind} entry={entry} />
          </div>
          <dl className="grid grid-cols-[7rem_1fr] gap-y-2 text-body-sm">
            {entry.forward ? (
              <Fact label="Forward">
                <Link to="/mcp/forwards" className="text-primary hover:underline">
                  {entry.forward}
                </Link>
              </Fact>
            ) : null}
            <Fact label="Namespace">{entry.namespace}</Fact>
            {entry.uri ? (
              <Fact label="Address">
                <span className="font-mono break-all">{entry.uri}</span>
              </Fact>
            ) : null}
            {entry.mime_type ? <Fact label="Type">{entry.mime_type}</Fact> : null}
          </dl>
          {kind === 'resources' ? null : <Fields entry={entry} />}
        </div>
      </SheetContent>
    </Sheet>
  )
}
