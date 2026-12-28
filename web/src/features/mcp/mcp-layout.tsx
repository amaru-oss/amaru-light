import { useQuery } from '@tanstack/react-query'
import { Link, Outlet, useLocation } from '@tanstack/react-router'
import {
  ExternalLink,
  FileText,
  MessageSquareText,
  Network,
  Power,
  Server,
  Wrench,
} from 'lucide-react'
import { EmptyState, ErrorState, PageHeader } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { infoQuery } from '@/lib/api/queries'
import type { WanakuUi } from '@/lib/api/types'
import { wanakuQuery } from '@/lib/api/wanaku-queries'
import { wanakuUiUrl } from '@/lib/mcp'

const TABS = [
  { value: 'servers', label: 'Servers', icon: Server, to: '/mcp' },
  { value: 'tools', label: 'Tools', icon: Wrench, to: '/mcp/tools' },
  { value: 'resources', label: 'Resources', icon: FileText, to: '/mcp/resources' },
  { value: 'prompts', label: 'Prompts', icon: MessageSquareText, to: '/mcp/prompts' },
  { value: 'forwards', label: 'Forwards', icon: Network, to: '/mcp/forwards' },
] as const

type Tab = (typeof TABS)[number]['value']

function OpenWanaku({ ui }: { ui: WanakuUi }) {
  return (
    <Button variant="outline" asChild>
      <a href={wanakuUiUrl(ui)} target="_blank" rel="noreferrer">
        Open Wanaku
        <ExternalLink aria-hidden="true" />
        <span className="sr-only">(opens in a new tab)</span>
      </a>
    </Button>
  )
}

/** A tab that shows what Wanaku has, while Wanaku is off. */
function WanakuOff() {
  return (
    <Card>
      <EmptyState icon={Power} title="Wanaku is turned off">
        <p>
          Its tools, resources, prompts and forwards show here while it is on.{' '}
          <Link to="/mcp" className="text-primary hover:underline">
            See the MCP servers
          </Link>
        </p>
      </EmptyState>
    </Card>
  )
}

function McpTabs({ tab, on }: { tab: Tab; on: boolean }) {
  const { data } = useQuery({ ...wanakuQuery, enabled: on })
  return (
    <TabsList aria-label="MCP">
      {TABS.filter((t) => on || t.value === 'servers' || t.value === tab).map(
        ({ value, label, icon: Icon, to }) => (
          <TabsTrigger key={value} value={value} asChild>
            <Link to={to}>
              <Icon aria-hidden="true" />
              {label}
              {data && value !== 'servers' ? <Badge>{data[value].length}</Badge> : null}
            </Link>
          </TabsTrigger>
        ),
      )}
    </TabsList>
  )
}

/** The MCP area: the servers, and what Wanaku offers the agents from them. */
export function McpLayout() {
  const pathname = useLocation({ select: (l) => l.pathname })
  const info = useQuery(infoQuery)
  const segment = pathname.split('/')[2]
  // A server's own page has its own header.
  if (segment === 'servers') return <Outlet />
  const tab = TABS.find((t) => t.value === segment)?.value ?? 'servers'
  const ui = info.data?.wanaku ?? null
  const content = () => {
    if (tab === 'servers') return <Outlet />
    if (info.isPending) return <Skeleton className="h-96" />
    if (!info.data) return <ErrorState error={info.error} retry={() => void info.refetch()} />
    return ui ? <Outlet /> : <WanakuOff />
  }
  return (
    <>
      <PageHeader
        title="MCP"
        description={
          ui
            ? 'The tool servers your agents reach, and what the Wanaku gateway offers them from those servers.'
            : 'Tool servers agents reach through the Model Context Protocol. Roles link them, and a profile adds one or switches one off per project; secrets stay out of prompts and logs.'
        }
        actions={ui ? <OpenWanaku ui={ui} /> : null}
      />
      <Tabs value={tab} activationMode="manual">
        <McpTabs tab={tab} on={Boolean(ui)} />
        <TabsContent value={tab}>{content()}</TabsContent>
      </Tabs>
    </>
  )
}
