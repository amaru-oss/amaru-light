import { useQuery } from '@tanstack/react-query'
import { ExternalLink, FolderGit2, LoaderCircle, Plus, RefreshCw, Trash2 } from 'lucide-react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { toast } from '@/components/ui/toast'
import { useRefreshMarketplace, useRemoveMarketplace } from '@/lib/api/plugin-queries'
import type { Marketplace } from '@/lib/api/plugin-types'
import { infoQuery } from '@/lib/api/queries'
import { relative } from '@/lib/format'
import { githubUrl } from '@/lib/github'

function Row({ market: m, web }: { market: Marketplace; web: string }) {
  const refresh = useRefreshMarketplace(m.repo)
  const remove = useRemoveMarketplace(m.repo)
  const doRefresh = () =>
    refresh.mutate(undefined, {
      onSuccess: (now) =>
        now.error
          ? toast.error(`Could not read ${m.repo}`, now.error)
          : toast.success(`Read ${m.repo}`),
      onError: (e) => toast.error(`Could not read ${m.repo}`, errorText(e)),
    })
  const doRemove = () =>
    remove.mutate(undefined, {
      onSuccess: () => toast.success(`Removed ${m.repo}`),
      onError: (e) => toast.error(`Could not remove ${m.repo}`, errorText(e)),
    })
  const count = `${m.plugins.length} ${m.plugins.length === 1 ? 'plugin' : 'plugins'}`
  return (
    <li className="flex items-center gap-3 border-b border-border px-4 py-3.5 last:border-b-0">
      <FolderGit2 className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex flex-wrap items-center gap-2">
          <span className="font-mono text-code">{m.repo}</span>
          {m.default ? <Badge tone="primary">Default</Badge> : null}
        </span>
        <span className="text-label font-normal text-muted-foreground">
          {m.read_at
            ? `${count} · read ${relative(m.read_at)}`
            : m.error
              ? 'Not read yet'
              : 'Reading…'}
        </span>
        {m.error ? (
          <span className="text-label font-normal break-words text-warning">{m.error}</span>
        ) : null}
        {m.problems.map((p) => (
          <span key={p} className="text-label font-normal break-words text-warning">
            Left out: {p}
          </span>
        ))}
      </div>
      <Button size="icon-sm" variant="ghost" asChild>
        <a
          href={`${web}/${m.repo}`}
          target="_blank"
          rel="noreferrer"
          aria-label={`Open ${m.repo} on GitHub`}
        >
          <ExternalLink />
        </a>
      </Button>
      <Button
        size="icon-sm"
        variant="ghost"
        aria-label={`Read ${m.repo} again`}
        disabled={refresh.isPending}
        onClick={doRefresh}
      >
        {refresh.isPending ? <LoaderCircle className="animate-spin" /> : <RefreshCw />}
      </Button>
      <Confirm
        trigger={
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label={`Remove ${m.repo}`}
            disabled={remove.isPending}
          >
            <Trash2 />
          </Button>
        }
        title={`Remove ${m.repo}?`}
        description="The plugins you installed from it stay, and get no more updates."
        confirm="Remove"
        destructive
        onConfirm={doRemove}
      />
    </li>
  )
}

/** Plugins → Marketplaces: the repositories whose plugins the page lists. */
export function MarketplacesTab({ markets, onAdd }: { markets: Marketplace[]; onAdd: () => void }) {
  const info = useQuery(infoQuery)
  const web = githubUrl(info.data?.daemon.github_host)
  return (
    <div className="flex flex-col gap-4">
      <Card className={markets.length ? 'overflow-hidden p-0' : undefined}>
        {markets.length ? (
          <ul aria-label="Marketplaces">
            {markets.map((m) => (
              <Row key={m.repo} market={m} web={web} />
            ))}
          </ul>
        ) : (
          <EmptyState icon={FolderGit2} title="No marketplaces">
            <p>Add a GitHub repository that lists plugins.</p>
          </EmptyState>
        )}
      </Card>
      <div>
        <Button onClick={onAdd}>
          <Plus />
          Add marketplace
        </Button>
      </div>
    </div>
  )
}
