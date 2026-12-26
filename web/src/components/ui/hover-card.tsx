import { HoverCard as HoverCardPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'
import { cn } from '@/lib/utils'
import { menuClass } from './dropdown-menu'

export const HoverCardTrigger = HoverCardPrimitive.Trigger

/** More about a link, shown while the pointer rests on it or it has the focus. */
export function HoverCard(props: ComponentProps<typeof HoverCardPrimitive.Root>) {
  return <HoverCardPrimitive.Root openDelay={HOVER_CARD_DELAY} closeDelay={150} {...props} />
}

/** How long to rest on a link before its card opens, so that crossing a list opens none. */
export const HOVER_CARD_DELAY = 500

export function HoverCardContent({
  className,
  align = 'start',
  sideOffset = 6,
  ...props
}: ComponentProps<typeof HoverCardPrimitive.Content>) {
  return (
    <HoverCardPrimitive.Portal>
      <HoverCardPrimitive.Content
        align={align}
        sideOffset={sideOffset}
        collisionPadding={16}
        className={cn(menuClass, 'w-md max-w-[calc(100vw-2rem)] p-4', className)}
        {...props}
      />
    </HoverCardPrimitive.Portal>
  )
}
