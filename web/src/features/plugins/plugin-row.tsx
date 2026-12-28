import { Globe, KeyRound, Puzzle, ShieldCheck } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import type { Manifest } from '@/lib/api/plugin-types'
import { hostOf } from '@/lib/plugins'

export function PluginIcon() {
  return (
    <span className="flex size-9 shrink-0 items-center justify-center rounded-md bg-secondary text-secondary-foreground">
      <Puzzle className="size-4" aria-hidden="true" />
    </span>
  )
}

/** What a plugin asks for: the servers it calls and the secrets it needs. */
export function Asks({ manifest }: { manifest: Manifest }) {
  return (
    <div className="flex flex-wrap gap-1.5">
      {manifest.hosts.map((h) => (
        <Badge key={h.name} tone="muted" title={h.description}>
          <Globe aria-hidden="true" />
          {h.address ? hostOf(h.address) : `${h.name}: your own server`}
        </Badge>
      ))}
      {manifest.secrets.map((s) => (
        <Badge key={s.name} tone="muted" title={s.description}>
          <KeyRound aria-hidden="true" />
          {s.name}
          {s.required ? '' : ' (optional)'}
        </Badge>
      ))}
      {manifest.hosts.length ? null : (
        <Badge tone="muted">
          <ShieldCheck aria-hidden="true" />
          No network, no secrets
        </Badge>
      )}
    </div>
  )
}
