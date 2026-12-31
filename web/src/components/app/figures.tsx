import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { Card } from '@/components/ui/card'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { infoQuery } from '@/lib/api/queries'
import { projectOptions } from '@/lib/costs'

/** One number with what it is, and what it compares with. */
export function Tile({ value, label, note }: { value: string; label: string; note?: ReactNode }) {
  return (
    <Card className="flex flex-col gap-1 p-4">
      <span className="text-heading tabular-nums">{value}</span>
      <span className="text-label text-muted-foreground">{label}</span>
      {note ? <span className="text-label text-muted-foreground">{note}</span> : null}
    </Card>
  )
}

export function PeriodSelect<P extends string>({
  periods,
  value,
  onChange,
}: {
  periods: { value: P; label: string }[]
  value: P
  onChange: (p: P) => void
}) {
  return (
    <div className="flex gap-1 rounded-lg border border-border bg-muted p-0.5">
      {periods.map((p) => (
        <button
          key={p.value}
          aria-pressed={value === p.value}
          onClick={() => onChange(p.value)}
          className={`rounded-md px-3 py-1 text-label transition-colors ${
            value === p.value
              ? 'bg-background text-foreground shadow-sm'
              : 'text-muted-foreground hover:text-foreground'
          }`}
        >
          {p.label}
        </button>
      ))}
    </div>
  )
}

const ALL = '__all'

export function ProjectSelect({
  value,
  onChange,
}: {
  value: string | undefined
  onChange: (project: string | undefined) => void
}) {
  const info = useQuery(infoQuery).data
  const repos = projectOptions(info, value)
  return (
    <Select value={value ?? ALL} onValueChange={(v) => onChange(v === ALL ? undefined : v)}>
      <SelectTrigger aria-label="Project" className="w-auto min-w-44">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value={ALL}>All projects</SelectItem>
        {repos.map((repo) => (
          <SelectItem key={repo} value={repo}>
            {repo}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}
