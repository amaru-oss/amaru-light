import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'

/** Which text the prompt guard screens, on the setup and the Settings page. */
export function GuardInputs({
  id,
  value,
  onChange,
  disabled,
}: {
  id: string
  value: string[]
  onChange: (inputs: string[]) => void
  disabled?: boolean
}) {
  return (
    <ToggleGroup
      id={id}
      type="multiple"
      aria-label="Screen"
      className="justify-start"
      value={value}
      disabled={disabled}
      onValueChange={onChange}
    >
      <ToggleGroupItem variant="outline" value="issue">
        Issues
      </ToggleGroupItem>
      <ToggleGroupItem variant="outline" value="review">
        Reviews
      </ToggleGroupItem>
      <ToggleGroupItem variant="outline" value="checks">
        Check output
      </ToggleGroupItem>
    </ToggleGroup>
  )
}
