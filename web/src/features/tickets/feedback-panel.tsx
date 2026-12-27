import { AlertOctagon, FileCode2, GitMerge, MessageCircle, MessagesSquare } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Markdown } from '@/components/app/markdown'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { cn } from '@/lib/utils'
import type { Feedback, FeedbackKind, Ticket } from '@/lib/api/types'

const KIND: Record<FeedbackKind, { label: string; icon: typeof MessageCircle }> = {
  review: { label: 'Review', icon: MessagesSquare },
  line_comment: { label: 'Line comment', icon: FileCode2 },
  comment: { label: 'Comment', icon: MessageCircle },
  failed_check: { label: 'Failed check', icon: AlertOctagon },
  conflict: { label: 'Conflict', icon: GitMerge },
}

/** What the reviewer wrote: its first lines, and the rest on demand. */
function Body({ text }: { text: string }) {
  const [open, setOpen] = useState(false)
  const [cut, setCut] = useState(false)
  const body = useRef<HTMLDivElement>(null)
  // Only the page knows whether the lines fit: it depends on the width too.
  useEffect(() => {
    const el = body.current
    if (!el || open) return
    const resized = new ResizeObserver(() => setCut(el.scrollHeight > el.clientHeight))
    resized.observe(el)
    // Its own height does not change with the text while it is cut.
    for (const child of el.children) resized.observe(child)
    return () => resized.disconnect()
  }, [open])
  return (
    <div className="flex flex-col items-start gap-1">
      <div
        ref={body}
        className={cn(
          'w-full',
          open || 'max-h-36 overflow-hidden',
          cut && !open && 'mask-b-from-70%',
        )}
      >
        <Markdown htmlAsText>{text}</Markdown>
      </div>
      {cut || open ? (
        <Button variant="ghost" size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? 'Show less' : 'Show all'}
        </Button>
      ) : null}
    </div>
  )
}

/** One piece of feedback: what it is, who wrote it, where, and its text; `badge`
 *  says what became of it. */
export function FeedbackItem({
  f,
  badge,
  children,
}: {
  f: Feedback
  badge?: ReactNode
  children?: ReactNode
}) {
  const { label, icon: Icon } = KIND[f.kind] ?? KIND.comment
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2 text-label">
        <Badge
          tone={f.kind === 'failed_check' || f.kind === 'conflict' ? 'destructive' : 'neutral'}
        >
          <Icon aria-hidden="true" />
          {label}
        </Badge>
        <span className="text-muted-foreground">by {f.author}</span>
        {f.path ? (
          <code className="font-mono text-caption text-muted-foreground">
            {f.path}
            {f.line ? `:${f.line}` : ''}
          </code>
        ) : null}
        {badge}
      </div>
      {f.body ? <Body text={f.body} /> : null}
      {children}
    </div>
  )
}

/** The review feedback the agent is addressing in this round. */
export function FeedbackPanel({ ticket }: { ticket: Ticket }) {
  const feedback = ticket.review?.feedback ?? []
  if (!feedback.length) return null
  const replied = new Set(ticket.review?.replies.map((r) => r.thread_id))
  return (
    <section aria-labelledby="feedback-title" className="flex flex-col gap-3">
      <h2 id="feedback-title" className="text-subheading">
        Review round in progress
      </h2>
      <Card>
        <ul className="divide-y divide-border">
          {feedback.map((f) => (
            <li key={f.id} className="p-4">
              <FeedbackItem
                f={f}
                badge={replied.has(f.id) ? <Badge tone="success">replied</Badge> : null}
              />
            </li>
          ))}
        </ul>
      </Card>
    </section>
  )
}
