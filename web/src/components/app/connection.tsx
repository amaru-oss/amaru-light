import { useSyncExternalStore } from 'react'
import { daemonUp } from '@/lib/api/client'
import { liveStatus } from '@/lib/api/live'
import { cn } from '@/lib/utils'

const STATUS = {
  unknown: { label: '…', title: 'Connecting…', dot: 'bg-muted-foreground' },
  live: { label: 'Live', title: 'Connected to the daemon', dot: 'bg-success' },
  polling: {
    label: 'Not live',
    title: 'The daemon answers, but its live updates do not come through: refreshed every 30 s',
    dot: 'bg-warning',
  },
  down: { label: 'Offline', title: 'The daemon is not reachable', dot: 'bg-destructive' },
}

function useConnection(): keyof typeof STATUS {
  const up = useSyncExternalStore(daemonUp.subscribe, daemonUp.get)
  const live = useSyncExternalStore(liveStatus.subscribe, liveStatus.get)
  if (up === false) return 'down'
  return up === undefined || live === 'connecting' ? 'unknown' : live
}

/** A dot that tells whether the daemon answers and the page is live. */
export function ConnectionIndicator({ className }: { className?: string }) {
  const status = useConnection()
  const { label, title, dot } = STATUS[status]
  return (
    <output
      title={title}
      className={cn('inline-flex items-center gap-2 text-label text-muted-foreground', className)}
    >
      <span className="relative flex size-2.5">
        {status === 'live' ? (
          <span className="absolute inline-flex size-full animate-ping rounded-full bg-success opacity-40 [animation-duration:2.5s]" />
        ) : null}
        <span className={cn('relative inline-flex size-2.5 rounded-full', dot)} />
      </span>
      <span className="sr-only sm:not-sr-only">{label}</span>
    </output>
  )
}
