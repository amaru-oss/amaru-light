import { useEffect, useState } from 'react'
import { onConnection } from '@/lib/api/client'
import { cn } from '@/lib/utils'

type Status = 'unknown' | 'up' | 'down'

export function useConnection(): Status {
  const [status, setStatus] = useState<Status>('unknown')
  useEffect(() => onConnection((up) => setStatus(up ? 'up' : 'down')), [])
  return status
}

/** A dot that tells whether the daemon answers. */
export function ConnectionIndicator({ className }: { className?: string }) {
  const status = useConnection()
  const text = {
    unknown: 'Connecting…',
    up: 'Connected to the daemon',
    down: 'The daemon is not reachable',
  }[status]
  return (
    <output
      title={text}
      className={cn('inline-flex items-center gap-2 text-label text-muted-foreground', className)}
    >
      <span className="relative flex size-2.5">
        {status === 'up' ? (
          <span className="absolute inline-flex size-full animate-ping rounded-full bg-success opacity-40 [animation-duration:2.5s]" />
        ) : null}
        <span
          className={cn(
            'relative inline-flex size-2.5 rounded-full',
            status === 'up' && 'bg-success',
            status === 'down' && 'bg-destructive',
            status === 'unknown' && 'bg-muted-foreground',
          )}
        />
      </span>
      <span className="sr-only sm:not-sr-only">
        {status === 'up' ? 'Live' : status === 'down' ? 'Offline' : '…'}
      </span>
    </output>
  )
}
