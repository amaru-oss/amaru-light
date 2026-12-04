import { useForm } from '@tanstack/react-form'
import { LoaderCircle, MessageSquarePlus, Send } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Card } from '@/components/ui/card'
import { Kbd } from '@/components/ui/kbd'
import { Textarea } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { useGuide } from '@/lib/api/queries'
import type { Ticket } from '@/lib/api/types'
import { canSkipChecks, guideHint, isOpen } from '@/lib/tickets'

/** Free-form directions for the ticket's agent. The draft survives refreshes. */
export function GuideForm({ ticket }: { ticket: Ticket }) {
  const guide = useGuide(ticket.id)
  const [refused, setRefused] = useState<string | null>(null)
  const form = useForm({
    defaultValues: { text: '' },
    onSubmit: async ({ value, formApi }) => {
      try {
        await guide.mutateAsync(value.text)
        formApi.reset()
        toast.success('Sent to the agent', "It gets it at the daemon's next poll.")
      } catch (error) {
        setRefused(errorText(error))
      }
    },
  })
  if (!isOpen(ticket)) return null
  const skip = canSkipChecks(ticket)
    ? ' The agent cannot skip the checks: use Skip checks for that.'
    : ''

  return (
    <Card>
      <form
        className="flex flex-col gap-3 p-5"
        onSubmit={(e) => {
          e.preventDefault()
          void form.handleSubmit()
        }}
      >
        <Label htmlFor="guide-text" className="flex items-center gap-2 text-control">
          <MessageSquarePlus className="size-4 text-primary" aria-hidden="true" />
          Guide the agent
        </Label>
        <form.Field
          name="text"
          validators={{
            onSubmit: ({ value }) => (value.trim() ? undefined : 'Write what the agent should do.'),
          }}
        >
          {(field) => {
            const errors = [...field.state.meta.errors, ...(refused ? [refused] : [])]
            return (
              <>
                <Textarea
                  id="guide-text"
                  rows={3}
                  placeholder="Tell the agent what to do next…"
                  value={field.state.value}
                  onChange={(e) => {
                    setRefused(null)
                    field.handleChange(e.target.value)
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
                      e.preventDefault()
                      void form.handleSubmit()
                    }
                  }}
                  aria-invalid={errors.length > 0}
                  aria-describedby="guide-hint guide-error"
                />
                {errors.length ? (
                  <p id="guide-error" role="alert" className="text-label text-destructive">
                    {errors.join(' ')}
                  </p>
                ) : null}
              </>
            )
          }}
        </form.Field>
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <p id="guide-hint" className="text-label font-normal text-muted-foreground">
            {guideHint(ticket.state)} The daemon picks them up at its next poll.{skip}
          </p>
          <form.Subscribe selector={(s) => s.isSubmitting}>
            {(submitting) => (
              <Button type="submit" variant="primary" disabled={submitting} className="shrink-0">
                {submitting ? <LoaderCircle className="animate-spin" /> : <Send />}
                Send to agent
                <span className="hidden items-center gap-0.5 opacity-80 md:inline-flex">
                  <Kbd className="border-primary-foreground/30 bg-transparent text-primary-foreground">
                    Ctrl
                  </Kbd>
                  <Kbd className="border-primary-foreground/30 bg-transparent text-primary-foreground">
                    ↵
                  </Kbd>
                </span>
              </Button>
            )}
          </form.Subscribe>
        </div>
      </form>
    </Card>
  )
}
