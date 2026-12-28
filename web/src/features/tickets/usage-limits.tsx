import { Hourglass } from 'lucide-react'
import { Callout, errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { toast } from '@/components/ui/toast'
import { useClearLimit } from '@/lib/api/queries'
import type { UsageLimit } from '@/lib/api/types'
import { limitMessage, limitText } from '@/lib/tickets'
import { useTimeZone } from '@/lib/time-zone'

/** Accounts without usage left: their tickets wait, and go on by themselves. */
export function UsageLimits({ limits }: { limits: UsageLimit[] | undefined }) {
  const zone = useTimeZone()
  const clear = useClearLimit()
  if (!limits?.length) return null
  return (
    <div className="flex flex-col gap-2">
      {limits.map((l) => (
        <Callout key={l.account} tone="warning" icon={Hourglass} title={limitText(l, zone)}>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span>{limitMessage(l, zone)}</span>
            <Button
              variant="outline"
              size="sm"
              disabled={clear.isPending}
              onClick={() =>
                clear.mutate(l.account, {
                  onError: (e) => toast.error('Could not start the work again', errorText(e)),
                })
              }
            >
              Try now
            </Button>
          </div>
        </Callout>
      ))}
    </div>
  )
}
