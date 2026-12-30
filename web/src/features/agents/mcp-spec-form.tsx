import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import {
  CheckCircle2,
  KeyRound,
  LoaderCircle,
  Plug,
  Plus,
  TriangleAlert,
  X,
  XCircle,
} from 'lucide-react'
import { useId, useState } from 'react'
import { errorText } from '@/components/app/page'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { toast } from '@/components/ui/toast'
import { secretsQuery, useSetSecret } from '@/lib/api/config-queries'
import type { McpServerSpec, McpTest, McpTransport } from '@/lib/api/types'
import { referencedSecrets } from '@/lib/mcp'
import { looksLikeCredential, moveTargetName } from '@/lib/mcp-import'
import { Field } from './field'
import { ListEditor } from './list-editor'

/** Move a plain credential into a secret named after the server and the
 *  field, then reference it. A name already taken (a stored secret, or one
 *  the runtimes or the daemon use) is replaced only when the person agrees. */
function MoveToSecret({
  server,
  name,
  value,
  onMoved,
}: {
  server: string
  name: string
  value: string
  onMoved: (reference: string) => void
}) {
  const set = useSetSecret()
  const secrets = useQuery(secretsQuery).data
  const secret = moveTargetName(server, name)
  const stored = secrets?.secrets.find((s) => s.name === secret)
  const suggested = secrets?.suggested.find((s) => s.name === secret)
  const move = () =>
    set.mutate(
      { name: secret, value },
      {
        onSuccess: () => {
          onMoved(`\${${secret}}`)
          toast.success(`Saved as the secret ${secret}`, 'The server now names it instead.')
        },
        onError: (e) => toast.error(`Could not save ${secret}`, errorText(e)),
      },
    )
  const button = (
    <Button
      size="sm"
      variant="outline"
      disabled={set.isPending || !secrets}
      onClick={stored || suggested ? undefined : move}
    >
      {set.isPending ? <LoaderCircle className="animate-spin" /> : <KeyRound />}
      Move to secrets
    </Button>
  )
  if (!stored && !suggested) return button
  const fromEnv = stored?.from_env || suggested?.in_env
  return (
    <AlertDialog>
      <AlertDialogTrigger asChild>{button}</AlertDialogTrigger>
      <AlertDialogContent className="max-w-lg">
        <div className="flex flex-col gap-2">
          <AlertDialogTitle>Replace the secret {secret}?</AlertDialogTitle>
          <AlertDialogDescription>
            {stored
              ? `${secret} is already set. Its old value is lost, and whatever names it gets this one.`
              : `The runtimes or the daemon read ${secret}. Saving it changes what they use.`}
            {fromEnv
              ? ` The daemon's own environment sets ${secret} too, and wins: this server would get that value.`
              : ''}
          </AlertDialogDescription>
        </div>
        <div className="flex justify-end gap-2">
          <AlertDialogCancel>Keep it</AlertDialogCancel>
          <AlertDialogAction destructive onClick={move}>
            Replace {secret}
          </AlertDialogAction>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  )
}

/** Variables or headers: a name and a value per row; values may name a secret as `${NAME}`. */
function PairsEditor({
  server,
  label,
  hint,
  noun,
  pairs,
  onChange,
}: {
  server: string
  label: string
  hint: string
  noun: string
  pairs: Record<string, string>
  onChange: (pairs: Record<string, string>) => void
}) {
  const id = useId()
  const rows = Object.entries(pairs)
  const [draft, setDraft] = useState({ name: '', value: '' })
  const put = (from: string, name: string, value: string) =>
    onChange(Object.fromEntries(rows.map(([k, v]) => (k === from ? [name, value] : [k, v]))))
  const add = () => {
    if (!draft.name.trim()) return
    onChange({ ...pairs, [draft.name.trim()]: draft.value })
    setDraft({ name: '', value: '' })
  }
  return (
    <fieldset className="flex min-w-0 flex-col gap-2" aria-labelledby={`${id}-label`}>
      <legend className="mb-2 flex flex-col gap-0.5">
        <span id={`${id}-label`} className="text-label">
          {label}
        </span>
        <span className="text-label font-normal text-muted-foreground">{hint}</span>
      </legend>
      {rows.map(([name, value], i) => (
        <div key={i} className="flex flex-col gap-1.5">
          <div className="flex gap-2">
            <Input
              className="w-56 shrink-0 font-mono"
              value={name}
              aria-label={`${noun} ${i + 1} name`}
              onChange={(e) => put(name, e.target.value, value)}
            />
            <Input
              className="font-mono"
              value={value}
              aria-label={`${noun} ${i + 1} value`}
              onChange={(e) => put(name, name, e.target.value)}
            />
            <Button
              size="icon"
              variant="ghost"
              aria-label={`Remove ${noun.toLowerCase()} ${name}`}
              onClick={() => onChange(Object.fromEntries(rows.filter(([k]) => k !== name)))}
            >
              <X />
            </Button>
          </div>
          {looksLikeCredential(name, value) ? (
            <output className="flex flex-wrap items-center gap-2 rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-label font-normal text-warning">
              <TriangleAlert className="size-4" aria-hidden="true" />
              <span className="flex-1">
                {name} looks like a credential in plain text. Move it to secrets so that the
                server's settings, events and logs hold only its name. Every agent's environment has
                the secrets.
              </span>
              <MoveToSecret
                server={server}
                name={name}
                value={value}
                onMoved={(ref) => put(name, name, ref)}
              />
            </output>
          ) : null}
        </div>
      ))}
      <div className="flex gap-2">
        <Input
          className="w-56 shrink-0 font-mono"
          value={draft.name}
          placeholder="NAME"
          aria-label={`New ${noun.toLowerCase()} name`}
          onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
        />
        <Input
          className="font-mono"
          value={draft.value}
          placeholder="value or ${SECRET}"
          aria-label={`New ${noun.toLowerCase()} value`}
          onChange={(e) => setDraft((d) => ({ ...d, value: e.target.value }))}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault()
              add()
            }
          }}
        />
        <Button
          variant="outline"
          className="w-20 shrink-0"
          onClick={add}
          disabled={!draft.name.trim()}
        >
          <Plus />
          Add
        </Button>
      </div>
    </fieldset>
  )
}

/** The secrets the spec names that are not set, with a link to set them. */
function MissingSecrets({ spec }: { spec: McpServerSpec }) {
  const secrets = useQuery(secretsQuery).data
  if (!secrets) return null
  const set = new Set(secrets.secrets.map((s) => s.name))
  const missing = referencedSecrets(spec).filter((n) => !set.has(n))
  if (!missing.length) return null
  return (
    <output className="flex items-start gap-2 rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-label font-normal text-warning">
      <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        Not set here: {missing.join(', ')}. Unless the daemon's own environment has them, the server
        is left out of every turn until you add them on the{' '}
        <Link to="/settings" className="underline">
          Settings page
        </Link>
        .
      </span>
    </output>
  )
}

/** The fields of a server. A catalog server (`locked`) keeps its transport and address. */
export function McpSpecForm({
  spec,
  onChange,
  locked,
  idPrefix = 'mcp',
}: {
  spec: McpServerSpec
  onChange: (spec: McpServerSpec) => void
  locked?: boolean
  idPrefix?: string
}) {
  const set = (patch: Partial<McpServerSpec>) => onChange({ ...spec, ...patch })
  const lockHint = locked ? 'From the catalog: it cannot change.' : undefined
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-4 sm:flex-row">
        <Field id={`${idPrefix}-name`} label="Name">
          <Input
            id={`${idPrefix}-name`}
            value={spec.name}
            onChange={(e) => set({ name: e.target.value })}
          />
        </Field>
        <Field id={`${idPrefix}-transport`} label="Transport" hint={lockHint}>
          <ToggleGroup
            id={`${idPrefix}-transport`}
            type="single"
            value={spec.transport}
            disabled={locked}
            onValueChange={(v) => v && set({ transport: v as McpTransport })}
            className="grid grid-cols-2"
          >
            <ToggleGroupItem value="stdio">stdio</ToggleGroupItem>
            <ToggleGroupItem value="http">HTTP</ToggleGroupItem>
          </ToggleGroup>
        </Field>
      </div>
      <Field id={`${idPrefix}-description`} label="Description" hint="What it gives the agent.">
        <Input
          id={`${idPrefix}-description`}
          value={spec.description}
          onChange={(e) => set({ description: e.target.value })}
        />
      </Field>
      {spec.transport === 'stdio' ? (
        <>
          <Field
            id={`${idPrefix}-command`}
            label="Command"
            hint={lockHint ?? 'The program the agent CLI starts, such as npx or uvx.'}
          >
            <Input
              id={`${idPrefix}-command`}
              className="font-mono"
              value={spec.command}
              readOnly={locked}
              onChange={(e) => set({ command: e.target.value })}
            />
          </Field>
          {locked ? (
            <p className="font-mono text-label font-normal text-muted-foreground">
              Arguments: {spec.args.join(' ') || 'none'}
            </p>
          ) : (
            <ListEditor
              label="Arguments"
              hint="One per row, as the command takes them."
              placeholder="e.g. -y"
              items={spec.args}
              onChange={(args) => set({ args })}
            />
          )}
          <PairsEditor
            server={spec.name}
            label="Environment variables"
            hint="Name a secret as ${NAME}; its value never reaches the prompt or the log."
            noun="Variable"
            pairs={spec.env}
            onChange={(env) => set({ env })}
          />
        </>
      ) : (
        <>
          <Field id={`${idPrefix}-url`} label="URL" hint={lockHint ?? 'Streamable HTTP endpoint.'}>
            <Input
              id={`${idPrefix}-url`}
              className="font-mono"
              value={spec.url}
              readOnly={locked}
              placeholder="https://"
              onChange={(e) => set({ url: e.target.value })}
            />
          </Field>
          <PairsEditor
            server={spec.name}
            label="Headers"
            hint="Sent with every request. Name a secret as ${NAME}, e.g. Bearer ${GITHUB_MCP_TOKEN}. Coding agents do not get the daemon's own tokens, so store a separate one for the agent."
            noun="Header"
            pairs={spec.headers}
            onChange={(headers) => set({ headers })}
          />
        </>
      )}
      <MissingSecrets spec={spec} />
      <Field
        id={`${idPrefix}-docs`}
        label="Docs page"
        hint="Optional: where to read about it, such as its mcpcatalog.dev page."
      >
        <Input
          id={`${idPrefix}-docs`}
          value={spec.docs_url ?? ''}
          placeholder="https://"
          onChange={(e) => set({ docs_url: e.target.value || null })}
        />
      </Field>
      <div className="flex items-center gap-3">
        <Switch
          id={`${idPrefix}-enabled`}
          checked={spec.enabled}
          onCheckedChange={(enabled) => set({ enabled })}
        />
        <label htmlFor={`${idPrefix}-enabled`} className="flex flex-col">
          <span className="text-label">Enabled</span>
          <span className="text-label font-normal text-muted-foreground">
            A disabled server keeps its links but reaches no agent.
          </span>
        </label>
      </div>
    </div>
  )
}

/** The outcome of a test: the tools it offered, or why it failed. */
export function McpTestResult({ test, pending }: { test?: McpTest | null; pending?: boolean }) {
  if (pending) {
    return (
      <output className="flex items-center gap-2 text-body-sm text-muted-foreground">
        <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
        Starting the server and asking for its tools…
      </output>
    )
  }
  if (!test) {
    return (
      <p className="flex items-center gap-2 text-body-sm text-muted-foreground">
        <Plug className="size-4" aria-hidden="true" />
        Not tested yet. Test starts it as an agent would and lists its tools.
      </p>
    )
  }
  if (test.ok) {
    return (
      <output className="flex flex-col gap-2 rounded-md border border-success/40 bg-success/10 px-3 py-2">
        <p className="flex items-center gap-2 text-label text-success">
          <CheckCircle2 className="size-4" aria-hidden="true" />
          Answered in {test.millis} ms with {test.tools.length} tool
          {test.tools.length === 1 ? '' : 's'}
        </p>
        {test.tools.length ? (
          <p className="font-mono text-label font-normal break-words text-muted-foreground">
            {test.tools.join(', ')}
          </p>
        ) : null}
      </output>
    )
  }
  return (
    <div
      role="alert"
      className="flex flex-col gap-1 rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2"
    >
      <p className="flex items-center gap-2 text-label text-destructive">
        <XCircle className="size-4" aria-hidden="true" />
        The test failed
      </p>
      <p className="font-mono text-label font-normal break-words whitespace-pre-wrap text-muted-foreground">
        {test.error}
      </p>
    </div>
  )
}
