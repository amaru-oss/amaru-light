import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'

/** Radix Select needs a non-empty value; this one stands for "none chosen". */
export const DEFAULT_AGENT = '__default'

/** A select of the daemon's agents, with an optional first "default" entry. */
export function AgentSelect({
  names,
  value,
  onChange,
  label,
  defaultLabel,
  disabled,
  className,
  id,
}: {
  names: string[]
  value: string
  onChange: (value: string) => void
  label: string
  defaultLabel?: string
  disabled?: boolean
  className?: string
  id?: string
}) {
  return (
    <Select
      value={value || DEFAULT_AGENT}
      onValueChange={(v) => onChange(v === DEFAULT_AGENT ? '' : v)}
      disabled={disabled}
    >
      <SelectTrigger aria-label={label} className={className} id={id}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {defaultLabel ? <SelectItem value={DEFAULT_AGENT}>{defaultLabel}</SelectItem> : null}
        {names.map((n) => (
          <SelectItem key={n} value={n}>
            {n}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}
