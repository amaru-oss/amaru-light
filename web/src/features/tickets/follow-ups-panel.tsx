import { useQuery } from '@tanstack/react-query'
import { CircleDot, ExternalLink, LoaderCircle, Wrench, X } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { toast } from '@/components/ui/toast'
import { followUpsQuery, useFollowUp, type FollowUpAction } from '@/lib/api/queries'
import type { FollowUp, FollowUps } from '@/lib/api/types'
import { FeedbackItem } from './feedback-panel'

/** The most characters GitHub and Jira take in a title (`MAX_ISSUE_TITLE`). */
const MAX_TITLE = 255

/** What became of a note a person decided about. */
function Outcome({ note }: { note: FollowUp }) {
  if (note.status === 'opening') return <Badge tone="info">opening the issue</Badge>
  if (note.status === 'fix') {
    return note.round_over ? (
      <Badge>review round finished</Badge>
    ) : (
      <Badge tone="info">fix requested</Badge>
    )
  }
  if (note.status !== 'issue' || !note.issue_url) return null
  return (
    <a
      href={note.issue_url}
      target="_blank"
      rel="noopener noreferrer"
      className="inline-flex items-center gap-1 text-label text-primary hover:underline"
    >
      <CircleDot className="size-3.5" aria-hidden="true" />
      Issue {note.issue}
    </a>
  )
}

/** Asks for the title of the issue a note becomes. */
function IssueDialog({
  note,
  where,
  onClose,
  onCreate,
  pending,
}: {
  note: FollowUp
  where: string
  onClose: () => void
  onCreate: (title: string) => void
  pending: boolean
}) {
  const [title, setTitle] = useState(note.title)
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Create an issue</DialogTitle>
          <DialogDescription>
            It opens in {where} with the note, its author, and links to the pull request and the
            review.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-5"
          onSubmit={(e) => {
            e.preventDefault()
            onCreate(title.trim())
          }}
        >
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="follow-up-title">Title</Label>
            <Input
              id="follow-up-title"
              autoComplete="off"
              maxLength={MAX_TITLE}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </div>
          <DialogFooter>
            <Button type="button" onClick={onClose}>
              Back
            </Button>
            <Button type="submit" variant="primary" disabled={pending || !title.trim()}>
              {pending ? <LoaderCircle className="animate-spin" /> : <CircleDot />}
              Create issue
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

const DONE: Record<FollowUpAction, string> = {
  issue: 'Opened an issue for the note.',
  fix: 'The agent looks at the note in a review round.',
  dismiss: 'Dismissed the note.',
}

function Note({
  id,
  note,
  issuesIn,
  canFix,
}: {
  id: number
  note: FollowUp
  issuesIn: string | null
  canFix: boolean
}) {
  const [asking, setAsking] = useState(false)
  const decide = useFollowUp(id)
  const run = (action: FollowUpAction, title?: string) =>
    decide.mutate(
      { note: note.id, action, title },
      {
        onSuccess: () => {
          setAsking(false)
          toast.success(DONE[action])
        },
        onError: (e) => toast.error('The daemon refused', errorText(e)),
      },
    )
  return (
    <li className="p-4">
      <FeedbackItem f={note.feedback} badge={<Outcome note={note} />}>
        <div className="flex flex-wrap items-center gap-2">
          {note.status === 'open' ? (
            <>
              {issuesIn ? (
                <Button size="sm" disabled={decide.isPending} onClick={() => setAsking(true)}>
                  <CircleDot />
                  Create issue
                </Button>
              ) : null}
              {canFix ? (
                <Button size="sm" disabled={decide.isPending} onClick={() => run('fix')}>
                  <Wrench />
                  Fix in this pull request
                </Button>
              ) : null}
              <Button
                variant="ghost"
                size="sm"
                disabled={decide.isPending}
                onClick={() => run('dismiss')}
              >
                <X />
                Dismiss
              </Button>
            </>
          ) : null}
          {note.feedback.url ? (
            <Button variant="ghost" size="sm" asChild>
              <a href={note.feedback.url} target="_blank" rel="noopener noreferrer">
                Review
                <ExternalLink className="text-muted-foreground" aria-hidden="true" />
              </a>
            </Button>
          ) : null}
        </div>
        {asking && issuesIn ? (
          <IssueDialog
            note={note}
            where={issuesIn}
            onClose={() => setAsking(false)}
            onCreate={(title) => run('issue', title)}
            pending={decide.isPending}
          />
        ) : null}
      </FeedbackItem>
    </li>
  )
}

/** The follow-ups to show: a dismissed one is done with. */
function shown(data: FollowUps | undefined): FollowUp[] {
  return data?.follow_ups.filter((f) => f.status !== 'dismissed') ?? []
}

/** The notes reviewers left in approvals, for a person to decide about. Nothing
 *  shows while they load: most tickets have none. */
export function FollowUpsPanel({ id }: { id: number }) {
  const { data } = useQuery(followUpsQuery(id))
  const notes = shown(data)
  if (!data || !notes.length) return null
  return (
    <section aria-labelledby="follow-ups-title" className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 id="follow-ups-title" className="text-subheading">
          Possible follow-ups
        </h2>
        <p className="text-body-sm text-muted-foreground">
          Notes from approvals and dismissed reviews. The agent does nothing about them unless you
          ask.
        </p>
      </div>
      <Card>
        <ul className="divide-y divide-border">
          {notes.map((note) => (
            <Note
              key={note.id}
              id={id}
              note={note}
              issuesIn={data.issues_in}
              canFix={data.can_fix}
            />
          ))}
        </ul>
      </Card>
    </section>
  )
}
