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
