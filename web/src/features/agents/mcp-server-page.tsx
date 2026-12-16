import { useQuery } from '@tanstack/react-query'
import { Link, useNavigate } from '@tanstack/react-router'
import { ExternalLink, Link2, LoaderCircle, Plug, Save, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, ErrorState, PageHeader, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import {
  mcpServerQuery,
  rolesQuery,
  useDeleteMcpServer,
  useSaveMcpServer,
  useSetMcpServerRoles,
  useTestMcpServer,
} from '@/lib/api/queries'
import type { McpServer } from '@/lib/api/types'
import { cleanSpec, gatewayStatus, serverStatus, specOf, specProblem } from '@/lib/mcp'
import { relative } from '@/lib/format'
import { RoleChecks } from './mcp-server-dialog'
import { McpSpecForm, McpTestResult } from './mcp-spec-form'

/** Pick the roles that make the server available. */
function LinkRolesDialog({
  server,
  onOpenChange,
}: {
  server: McpServer
  onOpenChange: (open: boolean) => void
}) {
  const roles = useQuery(rolesQuery).data ?? []
  const save = useSetMcpServerRoles(server.id)
  const [checked, setChecked] = useState(server.roles)
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>Link {server.name} to roles</DialogTitle>
          <DialogDescription>
            Profiles of these roles get it from their next turn on.
          </DialogDescription>
        </DialogHeader>
        <RoleChecks roles={roles} checked={checked} onChange={setChecked} />
        {save.error ? (
          <p role="alert" className="text-label text-destructive">
            {errorText(save.error)}
          </p>
        ) : null}
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button
            variant="primary"
            disabled={save.isPending}
            onClick={() =>
              save.mutate(checked, {
                onSuccess: () => {
                  toast.success('Roles saved')
                  onOpenChange(false)
                },
              })
            }
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : null}
            Save roles
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function UsedBy({ server: s }: { server: McpServer }) {
  const [linking, setLinking] = useState(false)
  const roles = useQuery(rolesQuery).data ?? []
  const names = s.roles.map((id) => roles.find((r) => r.id === id)?.name ?? id)
  const profiles = s.used_by.filter((u) => u.startsWith('profile '))
  return (
    <Card className="flex flex-col gap-3 p-5">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-subheading">Roles</h2>
        <Button size="sm" variant="outline" onClick={() => setLinking(true)}>
          <Link2 />
          Link to roles
        </Button>
      </div>
      {s.roles.length ? (
        <ul className="flex flex-wrap gap-2">
          {s.roles.map((id, i) => (
            <li key={id}>
              <Link to="/agents/roles/$id" params={{ id }} search={{ tab: 'mcp' }}>
                <Badge tone="primary">{names[i]}</Badge>
              </Link>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-body-sm text-muted-foreground">
          No role links it: no agent gets it unless a profile adds it.
        </p>
      )}
      {profiles.length ? (
        <p className="text-label font-normal text-muted-foreground">
          Profiles that add or switch it off: {profiles.map((p) => p.slice(8)).join(', ')}
        </p>
      ) : null}
      {linking ? <LinkRolesDialog server={s} onOpenChange={setLinking} /> : null}
    </Card>
  )
}

function TestCard({ server: s }: { server: McpServer }) {
  const test = useTestMcpServer(s.id)
  return (
    <Card className="flex flex-col gap-3 p-5">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-subheading">Test</h2>
        <Button
          size="sm"
          variant="outline"
          disabled={test.isPending}
          onClick={() => test.mutate(undefined)}
        >
          <Plug />
          {s.last_test ? 'Test again' : 'Test'}
        </Button>
      </div>
      <McpTestResult test={test.data ?? s.last_test} pending={test.isPending} />
      {!test.data && s.last_test ? (
        <p className="text-label font-normal text-muted-foreground">
          Last tested {relative(s.last_test.at)}
        </p>
      ) : null}
      {test.error ? (
        <p role="alert" className="text-label text-destructive">
          {errorText(test.error)}
        </p>
      ) : null}
      <p className="text-label font-normal text-muted-foreground">
        Tests the saved server. When an agent's CLI cannot start it during a turn, the ticket's
        timeline shows an MCP server event.
      </p>
    </Card>
  )
}

/** How the server reaches agents through Wanaku, while it is on. */
function GatewayCard({ server: s }: { server: McpServer }) {
  const status = gatewayStatus(s)
  if (!status) return null
  return (
    <Card className="flex flex-col gap-3 p-5">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-subheading">Wanaku</h2>
        <Badge tone={status.tone}>{status.label}</Badge>
      </div>
      {status.detail ? <p className="text-body-sm">{status.detail}</p> : null}
      <p className="text-label font-normal text-muted-foreground">
        While Wanaku is on, every agent reaches every enabled HTTP server through it, whatever its
        role, and Wanaku records each call. Two servers with a tool of the same name share one
        namespace: the first keeps the name.
      </p>
    </Card>
  )
}

function McpServerEditor({ server: s }: { server: McpServer }) {
  const navigate = useNavigate()
  const save = useSaveMcpServer(s.id)
  const remove = useDeleteMcpServer(s.id)
  const [spec, setSpec] = useState(() => specOf(s))
  const [refused, setRefused] = useState<string | null>(null)
  const dirty = JSON.stringify(cleanSpec(spec)) !== JSON.stringify(cleanSpec(specOf(s)))
  const problem = specProblem(spec)
  const status = serverStatus(s)
  return (
    <>
      <PageHeader
        title={s.name}
        documentTitle={s.name}
        crumbs={[
          { label: 'Agents', to: '/agents' },
          { label: 'MCP servers', to: '/agents/mcp' },
          { label: s.name },
        ]}
        description={s.description || undefined}
        actions={
          <>
            <Confirm
              title={`Delete ${s.name}?`}
              description="A server a role or profile uses cannot be deleted: unlink it first."
              confirm="Delete"
              destructive
              onConfirm={() =>
                remove.mutate(undefined, {
                  onSuccess: () => {
                    toast.success(`Deleted ${s.name}`)
                    void navigate({ to: '/agents/mcp' })
                  },
                  onError: (e) => toast.error(`Could not delete ${s.name}`, errorText(e)),
                })
              }
              trigger={
                <Button variant="ghost" disabled={remove.isPending}>
                  <Trash2 />
                  Delete
                </Button>
              }
            />
            <Button
              variant="primary"
              disabled={!dirty || Boolean(problem) || save.isPending}
              onClick={() =>
                save.mutate(cleanSpec(spec), {
                  onSuccess: (saved) => {
                    setSpec(specOf(saved))
                    toast.success('Server saved', 'Agents get it from their next turn on.')
                  },
                  onError: (e) => setRefused(errorText(e)),
                })
              }
            >
              {save.isPending ? <LoaderCircle className="animate-spin" /> : <Save />}
              Save changes
            </Button>
          </>
        }
      />
      <div className="flex flex-wrap items-center gap-2">
        <Badge tone="muted">{s.transport === 'http' ? 'HTTP' : 'stdio'}</Badge>
        <Badge tone={s.catalog ? 'primary' : 'neutral'}>{s.catalog ? 'Catalog' : 'Custom'}</Badge>
        <Badge tone={status.tone}>{status.label}</Badge>
        {s.docs_url ? (
          <a
            href={s.docs_url}
            target="_blank"
            rel="noreferrer"
            className="flex items-center gap-1 text-label font-normal text-muted-foreground underline"
          >
            <ExternalLink className="size-3" aria-hidden="true" />
            Docs
          </a>
        ) : null}
      </div>
      <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_22rem]">
        <Card className="flex flex-col gap-4 p-6">
          <McpSpecForm
            spec={spec}
            locked={Boolean(s.catalog)}
            idPrefix="mcp-edit"
            onChange={(next) => {
              setRefused(null)
              setSpec(next)
            }}
          />
          {(dirty && problem) || refused ? (
            <p role="alert" className="text-label text-destructive">
              {refused ?? problem}
            </p>
          ) : null}
        </Card>
        <div className="flex flex-col gap-4">
          <GatewayCard server={s} />
          <TestCard server={s} />
          <UsedBy server={s} />
        </div>
      </div>
    </>
  )
}

/** Agents → MCP servers → one server: its fields, test and roles. */
export function McpServerPage({ id }: { id: string }) {
  const server = useQuery(mcpServerQuery(id))
  const crumbs = [
    { label: 'Agents', to: '/agents' },
    { label: 'MCP servers', to: '/agents/mcp' },
    { label: id },
  ]
  if (server.isPending) {
    return (
      <>
        <PageHeader title="MCP server" crumbs={crumbs} />
        <Skeleton className="h-96" />
      </>
    )
  }
  if (!server.data) {
    const missing = server.error && 'status' in server.error && server.error.status === 404
    return (
      <>
        <PageHeader title={id} crumbs={crumbs} />
        {missing ? (
          <Card>
            <EmptyState icon={Plug} title={`No MCP server ${id}`}>
              <Link to="/agents/mcp" className="text-primary hover:underline">
                See the MCP servers
              </Link>
            </EmptyState>
          </Card>
        ) : (
          <ErrorState error={server.error} retry={() => void server.refetch()} />
        )}
      </>
    )
  }
  return <McpServerEditor key={server.data.updated_at} server={server.data} />
}
