import type { ReactNode } from 'react'
import { Badge } from '@/components/ui/badge'

/** One setting of a file: its name, the key it has in the file, its value. */
export function Setting({
  name,
  yaml,
  children,
}: {
  name: string
  yaml?: string
  children: ReactNode
}) {
  return (
    <div className="grid gap-1 py-2.5 sm:grid-cols-[11rem_1fr] sm:gap-3">
      <dt className="flex flex-col">
        <span className="text-label text-muted-foreground">{name}</span>
        {yaml ? (
          <code className="font-mono text-caption text-muted-foreground/80">{yaml}</code>
        ) : null}
      </dt>
      <dd className="min-w-0 text-body-sm break-words">{children}</dd>
    </div>
  )
}

/** A titled group of settings. */
export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col pt-4 first:pt-0">
      <h3 className="text-label font-semibold tracking-wide text-foreground uppercase">{title}</h3>
      <dl className="divide-y divide-border">{children}</dl>
    </section>
  )
}

export const none = <span className="text-muted-foreground">—</span>

export function Tags({ values }: { values: readonly string[] }) {
  if (!values.length) return none
  return (
    <span className="flex flex-wrap gap-1">
      {values.map((v) => (
        <Badge key={v} className="font-mono">
          {v}
        </Badge>
      ))}
    </span>
  )
}

export function Mono({ value }: { value: string | null | undefined }) {
  return value ? <code className="font-mono text-code wrap-anywhere">{value}</code> : none
}

export function YesNo({ value, yes, no }: { value: boolean; yes: string; no: string }) {
  return <span>{value ? yes : no}</span>
}
