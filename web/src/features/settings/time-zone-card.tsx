import { useQuery } from '@tanstack/react-query'
import { Check, ChevronDown } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Command,
  CommandEmpty,
  CommandInput,
  CommandItem,
  CommandList,
} from '@/components/ui/command'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { Field } from '@/features/agents/field'
import { policyQuery, useSavePolicy } from '@/lib/api/config-queries'
import { browserZone, timeZones } from '@/lib/time-zone'

const AUTOMATIC = 'Automatic'

/** A button that opens a searchable list of the IANA time zones; null is automatic. */
function TimeZonePicker({
  id,
  value,
  disabled,
  onChange,
}: {
  id: string
  value: string | null
  disabled: boolean
  onChange: (zone: string | null) => void
}) {
  const [open, setOpen] = useState(false)
  const choose = (zone: string | null) => {
    setOpen(false)
    if (zone !== value) onChange(zone)
  }
  const automatic = `${AUTOMATIC} (${browserZone()})`
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          id={id}
          variant="outline"
          className="w-full justify-between"
          aria-describedby={`${id}-hint`}
          disabled={disabled}
        >
          <span className="truncate">{value ?? automatic}</span>
          <ChevronDown aria-hidden="true" />
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-(--radix-popover-trigger-width) p-0">
        <Command label="Search time zones" defaultValue={value ?? AUTOMATIC}>
          <CommandInput className="h-9 text-body-sm" placeholder="Search time zones" />
          <CommandList aria-label="Time zones">
            <CommandEmpty>No time zone matches.</CommandEmpty>
            <CommandItem
              value={AUTOMATIC}
              keywords={['browser', 'system']}
              onSelect={() => choose(null)}
            >
              <span className="min-w-0 flex-1 truncate">{automatic}</span>
              {value === null ? <Check aria-label="Selected" /> : null}
            </CommandItem>
            {timeZones().map((zone) => (
              <CommandItem
                key={zone}
                value={zone}
                // So that "sao paulo" finds America/Sao_Paulo.
                keywords={[zone.replace(/[/_]/g, ' ')]}
                onSelect={() => choose(zone)}
              >
                <span className="min-w-0 flex-1 truncate">{zone}</span>
                {zone === value ? <Check aria-label="Selected" /> : null}
              </CommandItem>
            ))}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  )
}

/** The time zone of every date and time, saved as soon as one is chosen. */
export function TimeZoneCard() {
  const policy = useQuery(policyQuery)
  const save = useSavePolicy()
  const saved = policy.data?.effective.timezone ?? null
  return (
    <Card>
      <CardHeader>
        <CardTitle>Dates and times</CardTitle>
        <CardDescription>
          Kept by the daemon: every browser and the daemon’s messages use it.
        </CardDescription>
      </CardHeader>
      <CardContent>
        {policy.isError ? (
          <p role="alert" className="text-body-sm text-destructive">
            {errorText(policy.error)}
          </p>
        ) : policy.data ? (
          <Field id="time-zone" label="Time zone" hint="Automatic: the time zone of each browser.">
            <TimeZonePicker
              id="time-zone"
              value={saved}
              disabled={save.isPending}
              onChange={(timezone) =>
                save.mutate(
                  { timezone },
                  {
                    onSuccess: () => toast.success('Time zone saved'),
                    onError: (e) => toast.error('Could not save the time zone', errorText(e)),
                  },
                )
              }
            />
          </Field>
        ) : (
          <Skeleton className="h-9" />
        )}
      </CardContent>
    </Card>
  )
}
