import { AlertOctagon, FileCode2, GitMerge, MessageCircle, MessagesSquare } from 'lucide-react'
import { Markdown } from '@/components/app/markdown'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import type { Feedback, FeedbackKind, Ticket } from '@/lib/api/types'

const KIND: Record<FeedbackKind, { label: string; icon: typeof MessageCircle }> = {
  review: { label: 'Review', icon: MessagesSquare },
  line_comment: { label: 'Line comment', icon: FileCode2 },
  comment: { label: 'Comment', icon: MessageCircle },
  failed_check: { label: 'Failed check', icon: AlertOctagon },
  conflict: { label: 'Conflict', icon: GitMerge },
}

function Item({ f, replied }: { f: Feedback; replied: boolean }) {
  const { label, icon: Icon } = KIND[f.kind] ?? KIND.comment
  return (
    <li className="flex flex-col gap-2 p-4">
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
        {replied ? <Badge tone="success">replied</Badge> : null}
      </div>
      {f.body ? (
        <div className="line-clamp-6">
          <Markdown>{f.body}</Markdown>
        </div>
      ) : null}
    </li>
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
            <Item key={f.id} f={f} replied={replied.has(f.id)} />
          ))}
        </ul>
      </Card>
    </section>
  )
}
