import { Card } from '@/components/ui/card'

export interface Bar {
  key: string
  /** Under the bar. */
  label: string
  value: number | null
  /** The value in words. */
  text: string
}

/** One number of several weeks as bars, the last week in full colour. */
export function WeekBars({ title, bars }: { title: string; bars: Bar[] }) {
  const highest = Math.max(0, ...bars.map((b) => b.value ?? 0))
  return (
    <Card className="flex flex-col gap-4 p-4">
      <h2 className="text-subheading">{title}</h2>
      <ol className="flex gap-2">
        {bars.map((bar, i) => {
          const height = highest ? ((bar.value ?? 0) / highest) * 100 : 0
          return (
            <li key={bar.key} className="flex min-w-0 flex-1 flex-col items-center gap-1">
              <span className="text-label whitespace-nowrap tabular-nums">{bar.text}</span>
              <svg aria-hidden="true" className="h-24 w-full max-w-10 border-b border-border">
                <rect
                  y={`${100 - height}%`}
                  width="100%"
                  height={`${height}%`}
                  className={i === bars.length - 1 ? 'fill-primary' : 'fill-primary/40'}
                />
              </svg>
              <span className="text-center text-label text-muted-foreground">{bar.label}</span>
            </li>
          )
        })}
      </ol>
    </Card>
  )
}

/** Parts of a whole, one below another, each with its share as a bar. */
export function Shares({ rows }: { rows: { label: string; share: number; text: string }[] }) {
  return (
    <ul className="flex flex-col gap-4 p-4">
      {rows.map(({ label, share, text }) => (
        <li key={label} className="flex flex-col gap-1.5">
          <span className="flex flex-wrap justify-between gap-x-4 text-body-sm">
            <span>{label}</span>
            <span className="text-muted-foreground tabular-nums">{text}</span>
          </span>
          <svg aria-hidden="true" className="h-2 w-full">
            <rect width="100%" height="100%" rx="4" className="fill-muted" />
            <rect width={`${share}%`} height="100%" rx="4" className="fill-primary" />
          </svg>
        </li>
      ))}
    </ul>
  )
}
