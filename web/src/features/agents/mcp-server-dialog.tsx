import { useQuery } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { ClipboardPaste, ExternalLink, LoaderCircle, Plug } from 'lucide-react'
import { useId, useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Textarea } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { rolesQuery, useCreateMcpServer, useTestMcpServer } from '@/lib/api/queries'
import type { McpServerSpec, Role } from '@/lib/api/types'
import { MCP_CATALOG_URL, address, cleanSpec, specProblem } from '@/lib/mcp'
import { EMPTY_SPEC, parseImport } from '@/lib/mcp-import'
import { McpSpecForm, McpTestResult } from './mcp-spec-form'

/** Paste a command, a URL or JSON; several servers in JSON ask which one. */
function PasteImport({ onFill }: { onFill: (spec: McpServerSpec) => void }) {
  const id = useId()
  const [text, setText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [choices, setChoices] = useState<McpServerSpec[] | null>(null)
  const fill = () => {
    const result = parseImport(text)
    if (!result.ok) {
      setError(result.error)
      return
    }
    setError(null)
    if (result.servers.length === 1) onFill(result.servers[0]!)
    else setChoices(result.servers)
  }
  return (
    <section className="flex flex-col gap-2 rounded-md border border-border bg-secondary/40 p-3">
      <label htmlFor={id} className="flex flex-col gap-0.5">
        <span className="text-label">Paste an install line or configuration</span>
        <span className="text-label font-normal text-muted-foreground">
          A command (npx, uvx, docker run…), a URL, or an mcpServers JSON block, as{' '}
          <a href={MCP_CATALOG_URL} target="_blank" rel="noreferrer" className="underline">
            mcpcatalog.dev
          </a>{' '}
          or a README shows it. Nothing is fetched.
        </span>
      </label>
      <Textarea
        id={id}
        rows={3}
        className="font-mono text-code"
        value={text}
        placeholder="npx -y @playwright/mcp@latest"
        aria-invalid={Boolean(error)}
        aria-describedby={error ? `${id}-error` : undefined}
        onChange={(e) => {
          setText(e.target.value)
          setError(null)
          setChoices(null)
        }}
      />
      {error ? (
        <p id={`${id}-error`} role="alert" className="text-label text-destructive">
          {error}
        </p>
      ) : null}
      {choices ? (
        <fieldset className="flex flex-col gap-1">
          <legend className="mb-1 text-label">
            The JSON has {choices.length} servers: pick one
          </legend>
          {choices.map((s) => (
            <Button
              key={s.name}
              variant="outline"
              className="justify-start font-normal"
              onClick={() => {
                onFill(s)
                setChoices(null)
              }}
            >
              <span className="text-control">{s.name}</span>
              <span className="truncate font-mono text-label text-muted-foreground">
                {address(s)}
              </span>
            </Button>
          ))}
        </fieldset>
      ) : null}
      <div>
        <Button size="sm" variant="outline" disabled={!text.trim()} onClick={fill}>
          <ClipboardPaste />
          Fill in the form
        </Button>
      </div>
    </section>
  )
}

/** Checkboxes for the roles that make a server available. */
export function RoleChecks({
  roles,
  checked,
  onChange,
}: {
  roles: Role[]
  checked: string[]
  onChange: (ids: string[]) => void
}) {
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 flex flex-col gap-0.5">
        <span className="text-label">Roles</span>
        <span className="text-label font-normal text-muted-foreground">
          Profiles of these roles get it on every project; a profile can still switch it off.
        </span>
      </legend>
      <div className="grid gap-2 sm:grid-cols-2">
        {roles.map((r) => (
          <label key={r.id} className="flex items-center gap-2 text-body-sm">
            <Checkbox
              checked={checked.includes(r.id)}
              onCheckedChange={(on) =>
                onChange(on ? [...checked, r.id] : checked.filter((id) => id !== r.id))
              }
            />
            {r.name}
          </label>
        ))}
      </div>
    </fieldset>
  )
}

/** Add a custom server: paste to fill, check, test, link roles; then open it. */
export function McpServerDialog({
  open,
  onOpenChange,
  role,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Preselected when the dialog opens from a role's page. */
  role?: string
}) {
  const roles = useQuery(rolesQuery).data ?? []
  const create = useCreateMcpServer()
  const test = useTestMcpServer()
  const navigate = useNavigate()
  const [spec, setSpec] = useState<McpServerSpec>(EMPTY_SPEC)
  const [linked, setLinked] = useState<string[]>(role ? [role] : [])
  const [touched, setTouched] = useState(false)
  const [refused, setRefused] = useState<string | null>(null)
  const problem = touched ? specProblem(spec) : null
  const change = (next: McpServerSpec) => {
    setRefused(null)
    test.reset()
    setSpec(next)
  }
  const submit = async () => {
    setTouched(true)
    if (specProblem(spec)) return
    try {
      const s = await create.mutateAsync({ ...cleanSpec(spec), roles: linked })
      toast.success(
        `Added ${s.name}`,
        linked.length ? `Linked to ${linked.length} role(s).` : undefined,
      )
      onOpenChange(false)
      if (!role) void navigate({ to: '/mcp/servers/$id', params: { id: s.id } })
    } catch (e) {
      setRefused(errorText(e))
    }
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] max-w-2xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Add MCP server</DialogTitle>
          <DialogDescription>
            A tool server agents reach through the Model Context Protocol. Shared by every role that
            links it.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-5"
          onSubmit={(e) => {
            e.preventDefault()
            void submit()
          }}
        >
          <PasteImport onFill={(s) => change({ ...s, docs_url: spec.docs_url ?? s.docs_url })} />
          <McpSpecForm spec={spec} onChange={change} idPrefix="new-mcp" />
          {roles.length ? <RoleChecks roles={roles} checked={linked} onChange={setLinked} /> : null}
          <section className="flex flex-col gap-2">
            <McpTestResult test={test.data} pending={test.isPending} />
            {test.error ? (
              <p role="alert" className="text-label text-destructive">
                {errorText(test.error)}
              </p>
            ) : null}
          </section>
          {problem || refused ? (
            <p role="alert" className="text-label text-destructive">
              {problem ?? refused}
            </p>
          ) : null}
          <DialogFooter className="sm:justify-between">
            <Button variant="ghost" asChild>
              <a href={MCP_CATALOG_URL} target="_blank" rel="noreferrer">
                <ExternalLink />
                Browse mcpcatalog.dev
              </a>
            </Button>
            <div className="flex gap-2">
              <Button onClick={() => onOpenChange(false)}>Cancel</Button>
              <Button
                variant="outline"
                disabled={Boolean(specProblem(spec)) || test.isPending}
                onClick={() => test.mutate(cleanSpec(spec))}
              >
                <Plug />
                Test
              </Button>
              <Button type="submit" variant="primary" disabled={create.isPending}>
                {create.isPending ? <LoaderCircle className="animate-spin" /> : null}
                Add server
              </Button>
            </div>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
