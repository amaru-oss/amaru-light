import { useId } from 'react'
import { Label } from '@/components/ui/label'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import type { AdoptMode } from '@/lib/api/types'

const OPTION = 'h-auto flex-col items-start gap-1 py-2 text-left whitespace-normal'

/** The choice between taking a pull request over and babysitting it. */
export function AdoptModeField({
  value,
  onChange,
  canBabysit,
  disabled = false,
}: {
  value: '' | AdoptMode
  onChange: (mode: '' | AdoptMode) => void
  canBabysit: boolean
  disabled?: boolean
}) {
  const label = useId()
  return (
    <div className="flex flex-col gap-1.5">
      <Label id={label}>Adoption mode</Label>
      <ToggleGroup
        type="single"
        value={value}
        onValueChange={(v) => onChange((v || '') as '' | AdoptMode)}
        disabled={disabled}
        aria-labelledby={label}
        className="grid grid-cols-1 sm:grid-cols-2"
      >
        <ToggleGroupItem value="takeover" variant="outline" className={OPTION}>
          <span className="font-medium">Takeover</span>
          <span className="text-label font-normal text-muted-foreground">
            New PR on a bot-owned branch
          </span>
        </ToggleGroupItem>
        <ToggleGroupItem
          value="babysit"
          variant="outline"
          disabled={!canBabysit}
          className={OPTION}
        >
          <span className="font-medium">Babysit</span>
          <span className="text-label font-normal text-muted-foreground">
            Push to the PR&apos;s branch
            {!canBabysit && ' (no access)'}
          </span>
        </ToggleGroupItem>
      </ToggleGroup>
    </div>
  )
}
