import { useLayoutEffect, useRef } from 'react'
import { cn } from '@/lib/utils'
import { Linkified } from './linkified'

/** Output of a running command; stays scrolled to the end unless the reader scrolled up. */
export function StreamOutput({ text, className }: { text: string; className?: string }) {
  const ref = useRef<HTMLPreElement>(null)
  const atEnd = useRef(true)

  // After every render: new output keeps the view at the end.
  useLayoutEffect(() => {
    const el = ref.current
    if (el && atEnd.current) el.scrollTop = el.scrollHeight
  })

  return (
    <pre
      ref={ref}
      tabIndex={0}
      aria-live="polite"
      onScroll={(e) => {
        const el = e.currentTarget
        atEnd.current = el.scrollTop + el.clientHeight >= el.scrollHeight - 4
      }}
      className={cn(
        'max-h-80 overflow-auto rounded-md border border-border bg-canvas p-3 text-code break-words whitespace-pre-wrap',
        className,
      )}
    >
      <Linkified text={text || 'Waiting for output…'} />
    </pre>
  )
}
