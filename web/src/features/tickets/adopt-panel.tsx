import { useQuery } from '@tanstack/react-query'
import { GitPullRequest, LoaderCircle } from 'lucide-react'
import { useState } from 'react'
import { errorText, ErrorState } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { awaitedQuery, useClaim, useTicketAction } from '@/lib/api/queries'
import type { AdoptMode, Ticket } from '@/lib/api/types'
import { babysitText, nothingToChoose } from '@/lib/claim'
import { stateLabel } from '@/lib/tickets'
import { AdoptModeField } from './adopt-mode-field'

/** Choose how a ticket goes on with pull request `number`, which it found on
 *  its issue: the claim again, with a mode. */
export function AdoptPanel({ ticket, number }: { ticket: Ticket; number: number }) {
  const query = useQuery(awaitedQuery(ticket))
  const claim = useClaim()
  const unblock = useTicketAction(ticket.id)
  const [mode, setMode] = useState<'' | AdoptMode>('')
  const found = query.data?.existing_ticket
  // A claim goes by the reference, so it must lead to this ticket.
  const elsewhere = query.data && found?.id !== ticket.id
  const pr = found?.awaited_pr
  const choose = async () => {
    if (!mode) return
    const body = { issue: ticket.reference, agent: '', analyze: false, review: false }
    try {
      const { outcome, ticket: t } = await claim.mutateAsync({ ...body, adopt_mode: mode })
      if (outcome === 'queued') {
        toast.success(
          mode === 'babysit' ? `Babysitting PR #${number}` : `Taking over PR #${number}`,
          'The ticket continues at the next poll.',
        )
      } else {
        toast.info('The ticket no longer waits for a choice', `It is ${stateLabel(t.state)}.`)
      }
    } catch {
      // `claim.error` says why, below the choice.
    }
  }

  return (
    <Card>
      <form
        className="flex flex-col gap-3 p-5"
        aria-labelledby="adopt-title"
        onSubmit={(e) => {
          e.preventDefault()
          void choose()
        }}
      >
        <h2 id="adopt-title" className="flex items-center gap-2 text-control">
          <GitPullRequest className="size-4 text-primary" aria-hidden="true" />
          Choose how to go on with pull request #{number}
        </h2>
        {query.isPending ? (
          <Skeleton className="h-24" aria-label="Loading the pull request" />
        ) : query.isError ? (
          <ErrorState error={query.error} retry={() => void query.refetch()} />
        ) : elsewhere ? (
          <p className="text-body-sm text-muted-foreground">
            {ticket.reference} leads to {found ? `ticket ${found.id}` : 'no open ticket'}, not to
            this one, so the choice cannot be made here. You can cancel this ticket.
          </p>
        ) : nothingToChoose(ticket, pr) ? (
          <>
            <p className="text-body-sm text-muted-foreground">
              It is closed now, so there is nothing left to choose.
            </p>
            {unblock.isError ? (
              <p role="alert" className="text-label text-destructive">
                {errorText(unblock.error)}
              </p>
            ) : null}
            <div className="flex justify-end">
              <Button
                variant="primary"
                disabled={unblock.isPending}
                onClick={() => unblock.mutate('unblock')}
              >
                {unblock.isPending ? <LoaderCircle className="animate-spin" /> : null}
                Go on without it
              </Button>
            </div>
          </>
        ) : (
          <>
            <p className="text-body-sm text-muted-foreground">
              {pr ? babysitText(pr) : 'Whether Amaru can push to its branch could not be checked.'}{' '}
              {pr ? (
                <a
                  href={pr.url}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="font-medium text-foreground underline underline-offset-2"
                >
                  Open it on GitHub
                </a>
              ) : null}
            </p>
            <AdoptModeField
              value={mode}
              onChange={setMode}
              canBabysit={!pr || pr.babysit === 'possible'}
              disabled={claim.isPending}
            />
            {claim.isError ? (
              <p role="alert" className="text-label text-destructive">
                {errorText(claim.error)}
              </p>
            ) : null}
            <div className="flex justify-end">
              <Button type="submit" variant="primary" disabled={!mode || claim.isPending}>
                {claim.isPending ? <LoaderCircle className="animate-spin" /> : null}
                Choose
              </Button>
            </div>
          </>
        )}
      </form>
    </Card>
  )
}
