import { useQuery } from '@tanstack/react-query'
import { Clock, FastForward } from 'lucide-react'
import { Markdown } from '@/components/app/markdown'
import { Card } from '@/components/ui/card'
import { pendingQuery } from '@/lib/api/queries'
import { relative, stamp } from '@/lib/format'
import { useTimeZone } from '@/lib/time-zone'

/** Guidance and check skips the agent has not received yet. */
export function PendingPanel({ id }: { id: number }) {
  const zone = useTimeZone()
  const { data } = useQuery(pendingQuery(id))
  if (!data || (!data.guidance.length && !data.check_skips.length)) return null
  return (
    <section aria-labelledby="pending-title" className="flex flex-col gap-3">
      <h2 id="pending-title" className="text-subheading">
        Waiting for the agent
      </h2>
      <Card>
        <ul className="divide-y divide-border">
          {data.guidance.map((g) => (
            <li key={`g${g.id}`} className="flex flex-col gap-1.5 p-4">
              <span className="flex items-center gap-2 text-label text-muted-foreground">
                <Clock className="size-3.5" aria-hidden="true" />
                Guidance from the {g.by},{' '}
                <time dateTime={g.at} title={stamp(g.at, zone)}>
                  {relative(g.at)}
                </time>
              </span>
              <Markdown>{g.text}</Markdown>
            </li>
          ))}
          {data.check_skips.map((s) => (
            <li key={`s${s.id}`} className="flex items-center gap-2 p-4 text-body-sm">
              <FastForward className="size-4 text-accent-foreground" aria-hidden="true" />
              Skip the next checks, asked from the {s.by}{' '}
              <time dateTime={s.at} title={stamp(s.at, zone)} className="text-muted-foreground">
                {relative(s.at)}
              </time>
            </li>
          ))}
        </ul>
      </Card>
    </section>
  )
}
