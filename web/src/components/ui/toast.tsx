import { CircleAlert, CircleCheck, Info, X } from 'lucide-react'
import { Toast as ToastPrimitive } from 'radix-ui'
import { useSyncExternalStore, type ReactNode } from 'react'
import { cn } from '@/lib/utils'

// Toasts on Radix Toast: no injected <style>, so the daemon's content
// security policy allows them.

type Tone = 'success' | 'error' | 'info'

interface Item {
  id: number
  tone: Tone
  title: ReactNode
  description?: ReactNode
}

let items: Item[] = []
let next = 1
const listeners = new Set<() => void>()

function emit() {
  for (const l of listeners) l()
}

function push(tone: Tone, title: ReactNode, description?: ReactNode) {
  items = [...items, { id: next++, tone, title, description }].slice(-4)
  emit()
}

function remove(id: number) {
  items = items.filter((i) => i.id !== id)
  emit()
}

export const toast = {
  success: (title: ReactNode, description?: ReactNode) => push('success', title, description),
  error: (title: ReactNode, description?: ReactNode) => push('error', title, description),
  info: (title: ReactNode, description?: ReactNode) => push('info', title, description),
}

const ICONS = { success: CircleCheck, error: CircleAlert, info: Info } as const
const TONES = {
  success: 'text-success',
  error: 'text-destructive',
  info: 'text-info',
} as const

export function Toaster() {
  const list = useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => items,
  )
  return (
    <ToastPrimitive.Provider swipeDirection="right" duration={6000}>
      {list.map((item) => {
        const Icon = ICONS[item.tone]
        return (
          <ToastPrimitive.Root
            key={item.id}
            type={item.tone === 'error' ? 'foreground' : 'background'}
            duration={item.tone === 'error' ? 10_000 : 6_000}
            onOpenChange={(open) => {
              if (!open) remove(item.id)
            }}
            className="group pointer-events-auto relative flex w-full items-start gap-3 rounded-lg border border-border bg-popover p-4 pr-10 text-popover-foreground shadow-lg data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:slide-in-from-right-4 data-[swipe=end]:animate-out data-[swipe=move]:translate-x-(--radix-toast-swipe-move-x)"
          >
            <Icon className={cn('mt-0.5 size-4 shrink-0', TONES[item.tone])} aria-hidden="true" />
            <div className="flex min-w-0 flex-col gap-1">
              <ToastPrimitive.Title className="text-control break-words">
                {item.title}
              </ToastPrimitive.Title>
              {item.description ? (
                <ToastPrimitive.Description className="text-body-sm break-words text-muted-foreground">
                  {item.description}
                </ToastPrimitive.Description>
              ) : null}
            </div>
            <ToastPrimitive.Close
              className="absolute top-3 right-3 rounded-sm p-1 text-muted-foreground hover:bg-secondary hover:text-foreground"
              aria-label="Dismiss"
            >
              <X className="size-4" />
            </ToastPrimitive.Close>
          </ToastPrimitive.Root>
        )
      })}
      <ToastPrimitive.Viewport className="fixed right-0 bottom-0 z-[100] flex max-h-screen w-full flex-col gap-2 p-4 outline-none sm:max-w-sm" />
    </ToastPrimitive.Provider>
  )
}
