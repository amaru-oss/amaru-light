import { GROUP_STYLE } from '@/components/app/state-badge'
import { Skeleton } from '@/components/ui/skeleton'
import { Toggle } from '@/components/ui/toggle'
import type { Group } from '@/lib/tickets'
import { cn } from '@/lib/utils'

const ORDER: Group[] = ['active', 'review', 'blocked', 'done', 'cancelled']

const RING: Record<Group, string> = {
  active: 'data-[on=true]:border-info data-[on=true]:ring-info/30',
  review: 'data-[on=true]:border-primary data-[on=true]:ring-primary/30',
  blocked: 'data-[on=true]:border-warning data-[on=true]:ring-warning/30',
  done: 'data-[on=true]:border-success data-[on=true]:ring-success/30',
  cancelled: 'data-[on=true]:border-muted-foreground data-[on=true]:ring-muted-foreground/30',
}

const TEXT: Record<Group, string> = {
  active: 'text-info',
  review: 'text-primary',
  blocked: 'text-warning',
  done: 'text-success',
  cancelled: 'text-muted-foreground',
}

/** Five counters that also filter the list; pressing one again shows all. */
export function GroupCounters({
  counts,
  selected,
  onSelect,
}: {
  counts: Record<Group, number> | null
  selected: string | undefined
  onSelect: (group: Group | undefined) => void
}) {
  return (
    <div className="grid grid-cols-2 gap-3 lg:grid-cols-5">
      {ORDER.map((g) => {
        const { icon: Icon, name } = GROUP_STYLE[g]
        const on = selected === g
        return (
          <Toggle
            key={g}
            variant="outline"
            size="tile"
            pressed={on}
            data-on={on}
            onPressedChange={(pressed) => onSelect(pressed ? g : undefined)}
            className={cn(
              'flex-col items-start gap-2 rounded-lg bg-card text-left text-foreground shadow-sm hover:border-input hover:bg-card data-[on=true]:ring-2 data-[state=on]:bg-card data-[state=on]:text-foreground',
              RING[g],
            )}
          >
            <span className="flex items-center gap-2 text-label text-muted-foreground">
              <Icon className={cn('size-4', TEXT[g])} aria-hidden="true" />
              {name}
            </span>
            {counts ? (
              <span className="text-title tabular-nums">{counts[g]}</span>
            ) : (
              <Skeleton className="h-10 w-12" />
            )}
          </Toggle>
        )
      })}
    </div>
  )
}
