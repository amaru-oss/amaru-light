import { useQuery } from '@tanstack/react-query'
import { FolderGit2, LoaderCircle, Plus, Puzzle, Store, Upload } from 'lucide-react'
import { useRef, useState } from 'react'
import { ErrorState, PageHeader, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toast } from '@/components/ui/toast'
import { marketplacesQuery, pluginsQuery, useUploadPlugin } from '@/lib/api/plugin-queries'
import type { Plugin, PluginVersion } from '@/lib/api/plugin-types'
import { listed, type Listed } from '@/lib/plugins'
import { AddMarketplaceDialog } from './add-marketplace-dialog'
import { BrowseTab } from './browse-tab'
import { ApproveDialog, InstallDialog } from './install-dialog'
import { InstalledTab } from './installed-tab'
import { MarketplacesTab } from './marketplaces-tab'

const TABS = [
  { value: 'installed', label: 'Installed', icon: Puzzle },
  { value: 'browse', label: 'Browse', icon: Store },
  { value: 'marketplaces', label: 'Marketplaces', icon: FolderGit2 },
] as const

export type PluginTab = (typeof TABS)[number]['value']

export const isPluginTab = (tab: unknown): tab is PluginTab => TABS.some((t) => t.value === tab)

/** Install a file the person built; then it asks what the plugin may use. */
function UploadButton({
  onInstalled,
}: {
  onInstalled: (plugin: Plugin, version: PluginVersion) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const upload = useUploadPlugin()
  const send = (file: File) =>
    upload.mutate(file, {
      onSuccess: (plugin) => {
        const version = plugin.versions[0]
        if (!version) return
        toast.success(`Installed ${version.manifest.name} ${version.version}`)
        if (!version.approval) onInstalled(plugin, version)
      },
      onError: (e) => toast.error(`Could not install ${file.name}`, errorText(e)),
    })
  return (
    <>
      <input
        ref={input}
        type="file"
        accept=".wasm"
        className="hidden"
        aria-label="Plugin file"
        onChange={(e) => {
          const file = e.target.files?.[0]
          // So that the same file can be chosen again.
          e.target.value = ''
          if (file) send(file)
        }}
      />
      <Button onClick={() => input.current?.click()} disabled={upload.isPending}>
        {upload.isPending ? <LoaderCircle className="animate-spin" /> : <Upload />}
        Install from file
      </Button>
    </>
  )
}

type Open =
  | { what: 'add' }
  | { what: 'install'; listed: Listed }
  | { what: 'approve'; plugin: Plugin; version: PluginVersion }

/** The plugins that add steps to workflows, and the marketplaces they come from. */
export function PluginsPage({
  tab: asked,
  onTab,
}: {
  tab: PluginTab | undefined
  onTab: (tab: PluginTab) => void
}) {
  const plugins = useQuery(pluginsQuery)
  const markets = useQuery(marketplacesQuery)
  const [open, setOpen] = useState<Open | null>(null)
  const close = () => setOpen(null)
  const add = () => setOpen({ what: 'add' })
  const install = (l: Listed) => setOpen({ what: 'install', listed: l })
  const installed = plugins.data ?? []
  const all = listed(markets.data ?? [], installed)
  const tab = asked ?? 'installed'
  const query = tab === 'marketplaces' ? markets : plugins
  const counts = {
    installed: plugins.data?.length,
    browse: undefined,
    marketplaces: markets.data?.length,
  }

  const content = () => {
    const waits = query.isPending || (tab === 'browse' && markets.isPending)
    if (waits) return <Skeleton className="h-96" />
    if (!query.data) return <ErrorState error={query.error} retry={() => void query.refetch()} />
    if (tab !== 'installed' && !markets.data)
      return <ErrorState error={markets.error} retry={() => void markets.refetch()} />
    if (tab === 'browse')
      return <BrowseTab markets={markets.data ?? []} all={all} onInstall={install} onAdd={add} />
    if (tab === 'marketplaces') return <MarketplacesTab markets={markets.data ?? []} onAdd={add} />
    return (
      <InstalledTab
        plugins={installed}
        all={all}
        onUpdate={install}
        onApprove={(plugin, version) => setOpen({ what: 'approve', plugin, version })}
        onBrowse={() => onTab('browse')}
      />
    )
  }

  return (
    <>
      <PageHeader
        title="Plugins"
        description="Extra workflow steps, written in JavaScript or TypeScript and run as WebAssembly."
        actions={
          <>
            <UploadButton
              onInstalled={(plugin, version) => setOpen({ what: 'approve', plugin, version })}
            />
            <Button variant="primary" onClick={() => setOpen({ what: 'add' })}>
              <Plus />
              Add marketplace
            </Button>
          </>
        }
      />
      <Tabs value={tab} onValueChange={(v) => (isPluginTab(v) ? onTab(v) : null)}>
        <TabsList aria-label="Plugins">
          {TABS.map(({ value, label, icon: Icon }) => (
            <TabsTrigger key={value} value={value}>
              <Icon aria-hidden="true" />
              {label}
              {counts[value] === undefined ? null : <Badge>{counts[value]}</Badge>}
            </TabsTrigger>
          ))}
        </TabsList>
        <TabsContent value={tab}>{content()}</TabsContent>
      </Tabs>
      {open?.what === 'add' ? (
        <AddMarketplaceDialog
          onClose={close}
          onAdded={() => {
            close()
            onTab('browse')
          }}
        />
      ) : null}
      {open?.what === 'install' ? (
        <InstallDialog
          listed={open.listed}
          plugin={installed.find((p) => p.id === open.listed.offer.manifest.id)}
          onClose={close}
        />
      ) : null}
      {open?.what === 'approve' ? (
        <ApproveDialog plugin={open.plugin} version={open.version} onClose={close} />
      ) : null}
    </>
  )
}
