import {
  CircleArrowUp,
  KeyRound,
  LoaderCircle,
  MoreHorizontal,
  Puzzle,
  ShieldCheck,
  Trash2,
} from 'lucide-react'
import { useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { EmptyState, errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { useRemovePlugin, useSwitchPlugin } from '@/lib/api/plugin-queries'
import type { Plugin, PluginVersion } from '@/lib/api/plugin-types'
import { sourceText, updateOf, type Listed } from '@/lib/plugins'
import { PluginIcon } from './plugin-row'

function PluginSwitch({ plugin, name }: { plugin: Plugin; name: string }) {
  const change = useSwitchPlugin(plugin.id)
  return (
    <Switch
      checked={change.isPending ? change.variables : plugin.enabled}
      disabled={change.isPending}
      aria-label={`Turn on ${name}`}
      onCheckedChange={(on) =>
        change.mutate(on, {
          onError: (e) => toast.error(`Could not turn ${on ? 'on' : 'off'} ${name}`, errorText(e)),
        })
      }
    />
  )
}

/** Change what the newest version may use, or remove versions no workflow runs. */
function Actions({
  plugin,
  name,
  onApprove,
}: {
  plugin: Plugin
  name: string
  onApprove: () => void
}) {
  const [removing, setRemoving] = useState<string | null>(null)
  const remove = useRemovePlugin(plugin.id)
  const older = plugin.versions.slice(1)
  const what = removing ? `${name} ${removing}` : name
  const doRemove = () =>
    remove.mutate(removing || undefined, {
      onSuccess: () => toast.success(`Removed ${what}`),
      onError: (e) => toast.error(`Could not remove ${what}`, errorText(e)),
    })
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={`Actions of ${name}`}
            disabled={remove.isPending}
          >
            {remove.isPending ? <LoaderCircle className="animate-spin" /> : <MoreHorizontal />}
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={onApprove}>
            <ShieldCheck />
            What it may use
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          {older.map((v) => (
            <DropdownMenuItem key={v.version} onSelect={() => setRemoving(v.version)}>
              <Trash2 />
              Remove version {v.version}
            </DropdownMenuItem>
          ))}
          <DropdownMenuItem destructive onSelect={() => setRemoving('')}>
            <Trash2 />
            Remove
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <Confirm
        open={removing !== null}
        onOpenChange={(open) => (open ? null : setRemoving(null))}
        title={`Remove ${what}?`}
        description="Amaru refuses while a published workflow or a run still uses it."
        confirm="Remove"
        destructive
        onConfirm={doRemove}
      />
    </>
  )
}

/** Why the newest version cannot run now, with what helps. */
function Trouble({ plugin, version }: { plugin: Plugin; version: PluginVersion }) {
  return (
    <>
      {plugin.enabled ? null : <Badge tone="muted">Off</Badge>}
      {version.approval ? null : <Badge tone="warning">Not approved</Badge>}
      {version.missing_secrets.map((name) => (
        <Badge key={name} tone="warning">
          <KeyRound aria-hidden="true" />
          {name} is not set
        </Badge>
      ))}
    </>
  )
}

function Row({
  plugin,
  version,
  update,
  onUpdate,
  onApprove,
}: {
  plugin: Plugin
  version: PluginVersion
  update: Listed | undefined
  onUpdate: (listed: Listed) => void
  onApprove: () => void
}) {
  const { name } = version.manifest
  const used = [...new Set(plugin.versions.flatMap((v) => v.used_by))]
  const needs = !version.approval || version.missing_secrets.length > 0
  return (
    <li className="flex flex-wrap items-center gap-3 border-b border-border px-4 py-3.5 last:border-b-0">
      <PluginIcon />
      <div className="flex min-w-0 flex-1 basis-56 flex-col gap-0.5">
        <span className="flex flex-wrap items-center gap-2">
          <span className="text-control">{name}</span>
          <span className="font-mono text-label font-normal text-muted-foreground">
            {version.version}
          </span>
          <Trouble plugin={plugin} version={version} />
        </span>
        <span className="truncate font-mono text-label font-normal text-muted-foreground">
          {sourceText(version.source)}
        </span>
        <span className="truncate text-label font-normal text-muted-foreground">
          {used.length ? `Used in ${used.join(', ')}` : 'Not used'}
        </span>
      </div>
      <div className="ml-auto flex items-center gap-3">
        {needs ? (
          <Button size="sm" onClick={onApprove} aria-label={`Set up ${name}`}>
            <ShieldCheck />
            {version.approval ? 'Set secret' : 'Approve'}
          </Button>
        ) : null}
        {update ? (
          <Button size="sm" onClick={() => onUpdate(update)} aria-label={`Update ${name}`}>
            <CircleArrowUp />
            Update to {update.offer.manifest.version}
          </Button>
        ) : null}
        <PluginSwitch plugin={plugin} name={name} />
        <Actions plugin={plugin} name={name} onApprove={onApprove} />
      </div>
    </li>
  )
}

/** Plugins → Installed: what workflows can use, and what each plugin may do. */
export function InstalledTab({
  plugins,
  all,
  onUpdate,
  onApprove,
  onBrowse,
}: {
  plugins: Plugin[]
  all: Listed[]
  onUpdate: (listed: Listed) => void
  onApprove: (plugin: Plugin, version: PluginVersion) => void
  onBrowse: () => void
}) {
  if (!plugins.length) {
    return (
      <Card>
        <EmptyState icon={Puzzle} title="No plugins installed">
          <p>Install one from a marketplace, or a file you built.</p>
          <Button size="sm" variant="outline" onClick={onBrowse}>
            Browse plugins
          </Button>
        </EmptyState>
      </Card>
    )
  }
  return (
    <div className="flex flex-col gap-4">
      <Card className="overflow-hidden p-0">
        <ul aria-label="Installed plugins">
          {plugins.map((p) => {
            const newest = p.versions[0]
            return newest ? (
              <Row
                key={p.id}
                plugin={p}
                version={newest}
                update={updateOf(p, all)}
                onUpdate={onUpdate}
                onApprove={() => onApprove(p, newest)}
              />
            ) : null
          })}
        </ul>
      </Card>
      <p className="text-body-sm text-muted-foreground">
        Workflows keep the version they were published with. Turn a plugin off and its steps stop
        and ask you, instead of being skipped.
      </p>
    </div>
  )
}
