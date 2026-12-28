import { errorText } from '@/components/app/page'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import type { WanakuEntry, WanakuKind } from '@/lib/api/types'
import { useSwitchEntry } from '@/lib/api/wanaku-queries'

/** Whether agents can see and use an entry. */
export function EntrySwitch({ kind, entry }: { kind: WanakuKind; entry: WanakuEntry }) {
  const change = useSwitchEntry(kind, entry)
  return (
    <Switch
      checked={change.isPending ? change.variables : entry.enabled}
      disabled={change.isPending}
      aria-label={`Turn on ${entry.name}`}
      onCheckedChange={(on) =>
        change.mutate(on, {
          onError: (e) =>
            toast.error(`Could not turn ${on ? 'on' : 'off'} ${entry.name}`, errorText(e)),
        })
      }
    />
  )
}
