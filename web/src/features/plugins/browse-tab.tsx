import { Check, CircleArrowUp, Download, Store } from 'lucide-react'
import { useState } from 'react'
import { EmptyState } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { SearchField } from '@/components/app/search-field'
import type { Marketplace } from '@/lib/api/plugin-types'
import { matches, type Listed } from '@/lib/plugins'
import { Asks, PluginIcon } from './plugin-row'

/** Why an offer cannot be installed over what there is. */
const REFUSED = {
  older: ['Newer installed', 'A newer version is installed.'],
  clash: ['Version taken', 'Another file with this version is installed.'],
} as const

function OfferAction({ listed, onInstall }: { listed: Listed; onInstall: () => void }) {
  const { name } = listed.offer.manifest
  if (listed.state === 'older' || listed.state === 'clash') {
    const [label, why] = REFUSED[listed.state]
    return (
      <Badge tone="muted" title={why}>
        {label}
      </Badge>
    )
  }
  if (listed.state === 'installed') {
    return (
      <Badge tone="success">
        <Check aria-hidden="true" />
        Installed
      </Badge>
    )
  }
  const update = listed.state === 'update'
  return (
    <Button size="sm" onClick={onInstall} aria-label={`${update ? 'Update' : 'Install'} ${name}`}>
      {update ? <CircleArrowUp /> : <Download />}
      {update ? 'Update' : 'Install'}
    </Button>
  )
}

function OfferRow({ listed, onInstall }: { listed: Listed; onInstall: () => void }) {
  const { manifest } = listed.offer
  return (
    <li className="flex flex-col gap-3 border-b border-border px-4 py-4 last:border-b-0 sm:flex-row sm:items-center">
      <div className="flex min-w-0 flex-1 items-start gap-3">
        <PluginIcon />
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <div className="flex flex-wrap items-baseline gap-x-2">
            <span className="text-control">{manifest.name}</span>
            <span className="font-mono text-label font-normal text-muted-foreground">
              {manifest.version}
            </span>
          </div>
          {manifest.description ? (
            <p className="text-body-sm text-muted-foreground">{manifest.description}</p>
          ) : null}
          <Asks manifest={manifest} />
        </div>
      </div>
      <div className="flex shrink-0 items-center justify-between gap-3 pl-12 sm:pl-0">
        <span className="font-mono text-label font-normal text-muted-foreground">
          {listed.repo}
        </span>
        <span className="flex w-28 justify-end">
          <OfferAction listed={listed} onInstall={onInstall} />
        </span>
      </div>
    </li>
  )
}

/** Why there is nothing to browse: no marketplace, or none that could be read. */
function Nothing({ markets, onAdd }: { markets: Marketplace[]; onAdd: () => void }) {
  const failed = markets.filter((m) => m.error)
  if (markets.some((m) => !m.read_at && !m.error)) {
    return <EmptyState icon={Store} title="Reading the marketplaces…" />
  }
  return (
    <EmptyState icon={Store} title="No plugins to browse yet">
      {failed.map((m) => (
        <p key={m.repo} className="break-words text-warning">
          Could not read {m.repo}: {m.error}
        </p>
      ))}
      <p>Add a marketplace: a GitHub repository that lists plugins.</p>
      <Button size="sm" variant="outline" onClick={onAdd}>
        Add marketplace
      </Button>
    </EmptyState>
  )
}

const ALL = 'all'
const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`

/** Plugins → Browse: what the marketplaces offer. */
export function BrowseTab({
  markets,
  all,
  onInstall,
  onAdd,
}: {
  markets: Marketplace[]
  all: Listed[]
  onInstall: (listed: Listed) => void
  onAdd: () => void
}) {
  const [query, setQuery] = useState('')
  const [repo, setRepo] = useState(ALL)
  // The marketplace chosen may be removed meanwhile.
  const chosen = markets.some((m) => m.repo === repo) ? repo : ALL
  const from = all.filter((l) => chosen === ALL || l.repo === chosen)
  const shown = from.filter((l) => matches(l, query))
  if (!all.length) {
    return (
      <Card>
        <Nothing markets={markets} onAdd={onAdd} />
      </Card>
    )
  }
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center">
        <SearchField label="Search plugins" value={query} onChange={setQuery} />
        <div className="sm:w-64">
          <Select value={chosen} onValueChange={setRepo}>
            <SelectTrigger aria-label="Marketplace">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={ALL}>All marketplaces</SelectItem>
              {markets.map((m) => (
                <SelectItem key={m.repo} value={m.repo}>
                  {m.repo}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <span className="text-label font-normal text-muted-foreground sm:ml-auto">
          {plural(shown.length, 'plugin')} from{' '}
          {plural(new Set(shown.map((l) => l.repo)).size, 'marketplace')}
        </span>
      </div>
      {shown.length ? (
        <Card className="overflow-hidden p-0">
          <ul aria-label="Plugins to install">
            {shown.map((l) => (
              <OfferRow
                key={`${l.repo}/${l.offer.manifest.id}`}
                listed={l}
                onInstall={() => onInstall(l)}
              />
            ))}
          </ul>
        </Card>
      ) : (
        <Card>
          <EmptyState icon={Store} title="No plugins match">
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                setQuery('')
                setRepo(ALL)
              }}
            >
              Clear filters
            </Button>
          </EmptyState>
        </Card>
      )}
      <p className="text-body-sm text-muted-foreground">
        A plugin adds one kind of step to your workflows. It runs in a sandbox and reaches only what
        is listed here.
      </p>
    </div>
  )
}
