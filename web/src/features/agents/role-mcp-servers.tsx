import { Link } from '@tanstack/react-router'
import { Unlink } from 'lucide-react'
import { useId, useState } from 'react'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Command,
  CommandEmpty,
  CommandInput,
  CommandItem,
  CommandList,
} from '@/components/ui/command'
import { Input } from '@/components/ui/input'
import type { McpServer } from '@/lib/api/types'
import { address, serverStatus } from '@/lib/mcp'

const matches = (s: McpServer, query: string) => {
  const q = query.trim().toLowerCase()
  return !q || s.name.toLowerCase().includes(q) || s.description.toLowerCase().includes(q)
}

/** The MCP servers a role links: search to link one, a table to review or unlink. */
export function RoleMcpServers({
  servers,
  linked,
  onChange,
}: {
  servers: McpServer[]
  linked: string[]
  onChange: (ids: string[]) => void
}) {
  const id = useId()
  const [query, setQuery] = useState('')
  const [name, setName] = useState('')
  const results = servers.filter((s) => !linked.includes(s.id) && matches(s, query))
  const rows = servers.filter((s) => linked.includes(s.id) && matches(s, name))
  const total = servers.filter((s) => linked.includes(s.id)).length
  const filtered = Boolean(name.trim())
  return (
    <div className="flex flex-col gap-6">
      <div className="flex max-w-xl flex-col gap-1.5">
        <span className="text-label" aria-hidden="true">
          Link MCP server
        </span>
        <Command
          shouldFilter={false}
          label="Link MCP server"
          className="rounded-md border border-input bg-card"
        >
          <CommandInput
            className="h-9 text-body-sm"
            value={query}
            onValueChange={setQuery}
            placeholder="Search MCP servers by name"
            aria-describedby={`${id}-hint`}
          />
          {query.trim() ? (
            <CommandList aria-label="MCP servers to link">
              <CommandEmpty>
                No unlinked server matches “{query.trim()}”.{' '}
                <Link to="/agents/mcp" className="text-primary underline">
                  Add one
                </Link>
              </CommandEmpty>
              {results.map((s) => (
                <CommandItem
                  key={s.id}
                  value={s.id}
                  onSelect={() => {
                    onChange([...linked, s.id])
                    setQuery('')
                  }}
                >
                  <span className="min-w-0 flex-1 truncate">{s.name}</span>
                  <span className="text-label font-normal text-muted-foreground">
                    {s.transport === 'http' ? 'HTTP' : 'stdio'}
                  </span>
                </CommandItem>
              ))}
            </CommandList>
          ) : null}
        </Command>
        <p id={`${id}-hint`} className="text-label font-normal text-muted-foreground">
          Type part of a name, then pick a result. Linked servers are not offered again.
        </p>
      </div>
      <div className="overflow-hidden rounded-md border border-border">
        <div className="flex flex-wrap items-center gap-3 px-4 py-2.5">
          <Input
            className="w-64"
            value={name}
            placeholder="Filter servers"
            aria-label="Filter linked MCP servers by name"
            onChange={(e) => setName(e.target.value)}
          />
          <p className="text-label font-normal text-muted-foreground" aria-live="polite">
            {filtered ? `${rows.length} of ${total} linked` : `${total} linked`}
          </p>
        </div>
        {rows.length ? (
          <div className="overflow-x-auto">
            <table className="w-full text-left text-body-sm">
              <thead className="bg-secondary text-label text-muted-foreground">
                <tr>
                  <th scope="col" className="px-4 py-2 font-semibold">
                    Name
                  </th>
                  <th scope="col" className="w-20 px-4 py-2 font-semibold">
                    Transport
                  </th>
                  <th scope="col" className="w-44 px-4 py-2 font-semibold">
                    Status
                  </th>
                  <th scope="col" className="w-28 px-4 py-2">
                    <span className="sr-only">Actions</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {rows.map((s) => {
                  const status = serverStatus(s)
                  return (
                    <tr key={s.id} className="border-t border-border">
                      <td className="px-4 py-3">
                        <Link
                          to="/agents/mcp/$id"
                          params={{ id: s.id }}
                          className="text-control hover:underline"
                        >
                          {s.name}
                        </Link>
                        <p className="truncate font-mono text-label font-normal text-muted-foreground">
                          {address(s)}
                        </p>
                      </td>
                      <td className="px-4 py-3">{s.transport === 'http' ? 'HTTP' : 'stdio'}</td>
                      <td className="px-4 py-3">
                        <Badge tone={status.tone}>{status.label}</Badge>
                      </td>
                      <td className="px-4 py-3 text-right">
                        <Button
                          size="sm"
                          variant="ghost"
                          aria-label={`Unlink ${s.name}`}
                          onClick={() => onChange(linked.filter((x) => x !== s.id))}
                        >
                          <Unlink />
                          Unlink
                        </Button>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="border-t border-border px-4 py-6 text-center text-body-sm text-muted-foreground">
            {filtered
              ? `No linked server matches “${name.trim()}”.`
              : 'No MCP servers linked yet. Search above to link one.'}
          </p>
        )}
      </div>
    </div>
  )
}
