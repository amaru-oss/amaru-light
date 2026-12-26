import type { AdoptMode, AwaitedPr, Ticket } from '@/lib/api/types'

/** Derived state for the claim dialog's adoption-mode selector. */

export interface AdoptChoice {
  /** Show the Takeover / Babysit selector: a real choice exists. */
  show: boolean
  /** Adopt in babysit mode without asking: the daemon's own work. */
  implicitBabysit: boolean
}

/**
 * How the claim dialog treats the adoption mode for a resolved reference.
 *
 * Adoption only comes up for a pull request, or for an issue that already has
 * pull requests. When it does, the selector is hidden and babysit is implicit
 * only on positive evidence of the daemon's own work (`own`): a pull request it
 * authored, or an issue whose existing pull requests are all on its own
 * repository — there is nothing to choose, as it can always push to its own
 * branch. For external work, and whenever ownership is unknown, the selector is
 * shown so takeover stays reachable.
 */
export function adoptChoice(ref: {
  isPr: boolean
  hasExistingPr: boolean
  own: boolean
}): AdoptChoice {
  const adopts = ref.isPr || ref.hasExistingPr
  return { show: adopts && !ref.own, implicitBabysit: adopts && ref.own }
}

/** Whose pull request a ticket asks about, and whether babysit is possible. */
export function babysitText(pr: AwaitedPr): string {
  const owner = pr.author ? `${pr.author} opened it` : 'It is open'
  const from = pr.head_repo ? ` from ${pr.head_repo}` : ''
  if (pr.babysit === 'closed') return `${owner}${from}. It is closed, so only takeover is possible.`
  if (pr.babysit === 'possible') return `${owner}${from}. Amaru can push to its branch.`
  const why =
    pr.babysit === 'no_access'
      ? 'Amaru cannot push to its branch'
      : 'Amaru cannot push to its branch, and it does not allow edits by maintainers'
  return `${owner}${from}. ${why}, so only takeover is possible.`
}

/** Whether a ticket has nothing left to choose, because the pull request it
 *  asked about is closed. An adopted ticket that opened its own pull request
 *  still has: it asks again until it has a mode. */
export function nothingToChoose(t: Pick<Ticket, 'data'>, pr: AwaitedPr | undefined): boolean {
  const tookOver = t.data.goal === 'implement' && t.data.supersedes != null
  return pr?.babysit === 'closed' && !tookOver
}

/** What the claim dialog's reference allows. */
export interface ClaimContext {
  isPr: boolean
  hasExistingPr: boolean
  own: boolean
  /** An existing ticket waits for a person to choose an adoption mode. */
  awaitingMode: boolean
}

/** Whether "Analyze only" can apply: an analysis is of an issue, and a
 * ticket that waits for an adoption mode is settled by choosing one. */
export function canAnalyze(ctx: ClaimContext): boolean {
  return !ctx.isPr && !ctx.awaitingMode
}

/** Whether "Review only" can apply: it is for a pull request, and a ticket that
 * waits for an adoption mode is settled by choosing one. */
export function canReview(ctx: ClaimContext): boolean {
  return ctx.isPr && !ctx.awaitingMode
}

/**
 * The adoption choice once "Analyze only" and "Review only" are taken into
 * account: neither changes code nor adopts a pull request, so they ask for no
 * mode and send none (the daemon refuses them together with a mode).
 */
export function claimChoice(
  ctx: ClaimContext,
  only: { analyze: boolean; review: boolean },
): AdoptChoice {
  if ((only.analyze && canAnalyze(ctx)) || (only.review && canReview(ctx)))
    return { show: false, implicitBabysit: false }
  return adoptChoice(ctx)
}

/** The `analyze`, `review` and `adopt_mode` fields of the claim request. */
export function claimModes(
  ctx: ClaimContext,
  values: { analyze: boolean; review: boolean; adopt_mode: '' | AdoptMode },
): { analyze: boolean; review: boolean; adopt_mode?: AdoptMode } {
  const analyze = values.analyze && canAnalyze(ctx)
  const review = values.review && canReview(ctx)
  const choice = claimChoice(ctx, values)
  const chosen = choice.show ? values.adopt_mode : ''
  return {
    analyze,
    review,
    adopt_mode: chosen || (choice.implicitBabysit ? 'babysit' : undefined),
  }
}
