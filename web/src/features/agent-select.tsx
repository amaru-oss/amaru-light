import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import type { AgentOption } from '@/lib/api/types'
import { useAccountStatuses } from '@/lib/api/queries'
import {
  accountRefusal,
  groupOptions,
  optionSummary,
  signedInAs,
  type ProjectScope,
} from '@/lib/agents'

/** Radix Select needs a non-empty value; this one stands for "none chosen". */
export const DEFAULT_AGENT = '__default'

/**
 * A select of the agents a project or ticket can choose: profiles (role ·
 * runtime · model · account and who it is signed in as), then runtimes with
 * their default sign-in. The value is the agent key, a runtime name or `profile:<id>`.
 */
export function AgentSelect({
  options,
  value,
  onChange,
  label,
  defaultLabel,
  disabled,
  className,
  id,
  project,
}: {
  options: AgentOption[]
  value: string
  onChange: (value: string) => void
  label: string
  defaultLabel?: string
  disabled?: boolean
  className?: string
  id?: string
  /** Disable agents whose account may not run on this project. */
  project?: ProjectScope
}) {
  const refusal = (o: AgentOption) => (project ? accountRefusal(o.projects, project) : null)
  const statuses = useAccountStatuses()
  const who = (o: AgentOption) => signedInAs(statuses[o.account_id ?? ''])
  const { profiles, runtimes } = groupOptions(options)
  const known = options.some((o) => o.key === value)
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
        {value && !known ? <SelectItem value={value}>{value}</SelectItem> : null}
        {profiles.length ? (
          <SelectGroup>
            <SelectLabel>Profiles</SelectLabel>
            {profiles.map((o) => {
              const why = refusal(o)
              return (
                <SelectItem
                  key={o.key}
                  value={o.key}
                  disabled={Boolean(why) && o.key !== value}
                  description={why ?? optionSummary(o, who(o))}
                >
                  {o.label}
                </SelectItem>
              )
            })}
          </SelectGroup>
        ) : null}
        <SelectGroup>
          {profiles.length ? <SelectLabel>Runtimes</SelectLabel> : null}
          {runtimes.map((o) => {
            const why = refusal(o)
            return (
              <SelectItem
                key={o.key}
                value={o.key}
                disabled={Boolean(why) && o.key !== value}
                description={
                  why ?? (profiles.length || who(o) ? optionSummary(o, who(o)) : undefined)
                }
              >
                {o.label}
              </SelectItem>
            )
          })}
        </SelectGroup>
      </SelectContent>
    </Select>
  )
}
