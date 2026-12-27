import { CircleCheck, Eye, MessageSquareWarning, type LucideIcon } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import type { ReviewDecision, ReviewVerdict } from '@/lib/api/types'
import { DECISION } from '@/lib/tickets'

const STYLE: Record<ReviewVerdict, { tone: 'muted' | 'success' | 'warning'; icon: LucideIcon }> = {
  waiting: { tone: 'muted', icon: Eye },
  approved: { tone: 'success', icon: CircleCheck },
  changes_requested: { tone: 'warning', icon: MessageSquareWarning },
}

/** What the reviewers of a ticket's open pull request decided. */
export function DecisionBadge({
  decision: { verdict, outdated },
  className,
}: {
  decision: ReviewDecision
  className?: string
}) {
  const { tone, icon: Icon } = STYLE[verdict]
  return (
    <Badge
      tone={tone}
      className={className}
      title={outdated ? 'The approval is for an older commit' : undefined}
    >
      <Icon aria-hidden="true" />
      {DECISION[verdict]}
      {outdated ? <span className="sr-only">, for an older commit</span> : null}
    </Badge>
  )
}
