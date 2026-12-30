import { ChevronDown } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { GROUP_STYLE } from '@/components/app/state-badge'
import type { StateInfo } from '@/lib/api/types'
import { GROUPS } from '@/lib/ticket-search'
import { groupStates, stateLabel, stateNames, statesText, type TicketFilters } from '@/lib/tickets'
import { cn } from '@/lib/utils'

const ANY = 'any'
const CUSTOM = 'custom'

const groupName = (group: NonNullable<TicketFilters['group']>) =>
  group === 'open' ? 'Open' : GROUP_STYLE[group].name

/** What the filter is set to: a group by its name, exact states as "Custom". */
function valueText(group: TicketFilters['group'], custom: readonly string[]): string {
  const [first] = custom
  if (first)
    return custom.length === 1 ? `Custom: ${stateLabel(first)}` : `Custom: ${custom.length} states`
  return group ? groupName(group) : 'Any state'
}

/**
 * The state filter: a group of states, or exact ones. A group shows its states
 * checked; changing one of them makes the selection a custom one.
 */
export function StateFacet({
  group,
  state,
  states,
  failed,
  onChange,
}: Pick<TicketFilters, 'group' | 'state'> & {
  /** The daemon's states; undefined until `/api/info` has answered. */
  states: StateInfo[] | undefined
  failed: boolean
  onChange: (next: Pick<TicketFilters, 'group' | 'state'>) => void
}) {
  const custom = stateNames(state)
  const selected: string[] = custom.length ? custom : groupStates(group, states)
  const known: string[] = states?.map((s) => s.name) ?? []
  // A state of the address that the daemon does not have stays in view, to take it out.
  const offered = [...known, ...custom.filter((name) => !known.includes(name))]
  const text = valueText(group, custom)

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="outline"
          aria-label={`State: ${text}`}
          className={cn(
            'min-w-36 justify-between border-input px-3 text-body-sm',
            (group || custom.length > 0) && 'border-primary',
          )}
        >
          <span className="truncate">{text}</span>
          <ChevronDown className="size-4 text-muted-foreground" aria-hidden="true" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="start"
        className="max-h-(--radix-dropdown-menu-content-available-height) overflow-y-auto"
      >
        <DropdownMenuRadioGroup
          aria-label="State groups"
          value={custom.length ? CUSTOM : (group ?? ANY)}
          onValueChange={(v) => onChange({ group: GROUPS.find((g) => g === v), state: undefined })}
        >
          <DropdownMenuRadioItem value={ANY}>Any state</DropdownMenuRadioItem>
          {GROUPS.map((g) => (
            <DropdownMenuRadioItem key={g} value={g}>
              {groupName(g)}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuGroup aria-label="Exact states">
          <DropdownMenuLabel>Exact states</DropdownMenuLabel>
          {offered.map((name) => (
            <DropdownMenuCheckboxItem
              key={name}
              checked={selected.includes(name)}
              // Stay open: several states can be chosen in one go.
              onSelect={(e) => e.preventDefault()}
              onCheckedChange={(on) =>
                onChange({
                  group: undefined,
                  state: statesText(on ? [...selected, name] : selected.filter((s) => s !== name)),
                })
              }
            >
              {stateLabel(name)}
            </DropdownMenuCheckboxItem>
          ))}
          {states ? null : (
            <DropdownMenuLabel>
              {failed ? 'The states could not be loaded.' : 'Loading the states…'}
            </DropdownMenuLabel>
          )}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
