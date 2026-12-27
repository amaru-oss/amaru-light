import { useQuery } from '@tanstack/react-query'
import { Bell } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Sheet, SheetContent, SheetTitle, SheetTrigger } from '@/components/ui/sheet'
import { toast } from '@/components/ui/toast'
import { newestNotificationsQuery, usePendingReads, useReadNotifications } from '@/lib/api/queries'
import type { NotificationPage } from '@/lib/api/types'
import { announcement, badgeText, bellLabel, unreadCount } from '@/lib/notifications'
import { useMediaQuery } from '@/lib/use-media-query'
import { NotificationPanel } from './notification-panel'

/** Tells screen reader users of each new alert, once, but not of the count. */
function Announcer({ page }: { page: NotificationPage | undefined }) {
  const seen = useRef<number | undefined>(undefined)
  const [said, setSaid] = useState<{ id: number; text: string } | null>(null)
  useEffect(() => {
    if (!page) return
    const before = seen.current
    const newest = Math.max(before ?? 0, page.notifications[0]?.id ?? 0)
    seen.current = newest
    // What was there when the page opened is not news.
    const text = before === undefined ? null : announcement(page.notifications, before)
    if (text) setSaid({ id: newest, text })
  }, [page])
  return (
    <span className="sr-only" aria-live="polite">
      {/* A new element, so that the same words are said again. */}
      {said ? <span key={said.id}>{said.text}</span> : null}
    </span>
  )
}

/** The notification center: a bell with the unread count, and its panel. It
 *  belongs in the top bar of every page, also of those without the app shell. */
export function NotificationBell() {
  const [open, setOpen] = useState(false)
  const newest = useQuery(newestNotificationsQuery).data
  const reads = usePendingReads()
  // Here and not in the panel, which is closed by the time a request fails.
  const read = useReadNotifications((error) =>
    toast.error('Could not mark as read', errorText(error)),
  )
  const unread = unreadCount(newest, reads)
  // Tailwind's `sm`.
  const wide = useMediaQuery('(width >= 40rem)')

  const bell = (
    <Button variant="ghost" size="icon" className="relative" aria-label={bellLabel(unread)}>
      <Bell />
      {unread ? (
        <span
          aria-hidden="true"
          className="absolute top-0 right-0 min-w-4 rounded-full bg-primary px-1 text-center text-caption text-primary-foreground"
        >
          {badgeText(unread)}
        </span>
      ) : null}
    </Button>
  )
  const titleClass = 'text-control font-semibold'
  const panel = (title: ReactNode) => (
    <NotificationPanel
      title={title}
      unread={unread}
      reads={reads}
      onRead={(what) => read.mutate(what)}
      onClose={() => setOpen(false)}
    />
  )
  return (
    <>
      <Announcer page={newest} />
      {wide ? (
        <Popover open={open} onOpenChange={setOpen}>
          <PopoverTrigger asChild>{bell}</PopoverTrigger>
          <PopoverContent
            align="end"
            aria-label="Notifications"
            className="flex max-h-(--radix-popover-content-available-height) w-96 flex-col p-0"
          >
            {panel(<h2 className={titleClass}>Notifications</h2>)}
          </PopoverContent>
        </Popover>
      ) : (
        <Sheet open={open} onOpenChange={setOpen}>
          <SheetTrigger asChild>{bell}</SheetTrigger>
          <SheetContent side="right" closeLabel="Close notifications" aria-describedby={undefined}>
            {panel(<SheetTitle className={titleClass}>Notifications</SheetTitle>)}
          </SheetContent>
        </Sheet>
      )}
    </>
  )
}
