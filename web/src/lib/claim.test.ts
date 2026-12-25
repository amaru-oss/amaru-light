import { describe as group, expect, it } from 'vitest'
import { adoptChoice, canAnalyze, canReview, claimChoice, claimModes } from './claim'

group('adoptChoice', () => {
  it('shows the selector for an external PR', () => {
    const c = adoptChoice({ isPr: true, hasExistingPr: false, own: false })
    expect(c.show).toBe(true)
    expect(c.implicitBabysit).toBe(false)
  })

  it('hides the selector and babysits implicitly for our own PR', () => {
    // Own PRs need no choice: the daemon can always push to its own branch.
    const c = adoptChoice({ isPr: true, hasExistingPr: false, own: true })
    expect(c.show).toBe(false)
    expect(c.implicitBabysit).toBe(true)
  })

  it('shows the selector for a PR whose ownership is unknown', () => {
    // No positive evidence of own work: keep the selector so takeover is
    // reachable rather than sending babysit a fork would reject.
    const c = adoptChoice({ isPr: true, hasExistingPr: false, own: false })
    expect(c.show).toBe(true)
    expect(c.implicitBabysit).toBe(false)
  })

  it('shows the selector for an issue whose existing PRs are external', () => {
    const c = adoptChoice({ isPr: false, hasExistingPr: true, own: false })
    expect(c.show).toBe(true)
    expect(c.implicitBabysit).toBe(false)
  })

  it('hides the selector and babysits implicitly for an issue with only own PRs', () => {
    const c = adoptChoice({ isPr: false, hasExistingPr: true, own: true })
    expect(c.show).toBe(false)
    expect(c.implicitBabysit).toBe(true)
  })

  it('leaves a plain issue with no pull requests alone', () => {
    const c = adoptChoice({ isPr: false, hasExistingPr: false, own: false })
    expect(c.show).toBe(false)
    expect(c.implicitBabysit).toBe(false)
  })
})

const issueWithPrs = { isPr: false, hasExistingPr: true, own: false, awaitingMode: false }
const ownIssue = { ...issueWithPrs, own: true }
const ownPr = { isPr: true, hasExistingPr: false, own: true, awaitingMode: false }

group('claimChoice and claimModes', () => {
  it('analyzes an issue with an external PR without asking for a mode', () => {
    expect(claimChoice(issueWithPrs, { analyze: true, review: false }).show).toBe(false)
    const modes = claimModes(issueWithPrs, { analyze: true, review: false, adopt_mode: '' })
    expect(modes).toEqual({ analyze: true, review: false, adopt_mode: undefined })
  })

  it('sends no implicit babysit with an analysis of an issue with own PRs', () => {
    expect(claimModes(ownIssue, { analyze: true, review: false, adopt_mode: '' })).toEqual({
      analyze: true,
      review: false,
      adopt_mode: undefined,
    })
    // Without the analysis, own work is still babysat implicitly.
    expect(claimModes(ownIssue, { analyze: false, review: false, adopt_mode: '' }).adopt_mode).toBe(
      'babysit',
    )
  })

  it('drops a mode chosen before the analysis was switched on', () => {
    const modes = claimModes(issueWithPrs, { analyze: true, review: false, adopt_mode: 'takeover' })
    expect(modes.adopt_mode).toBeUndefined()
  })

  it('never analyzes a pull request, even with the switch left on', () => {
    expect(canAnalyze(ownPr)).toBe(false)
    expect(claimChoice({ ...ownPr, own: false }, { analyze: true, review: false }).show).toBe(true)
    expect(claimModes(ownPr, { analyze: true, review: false, adopt_mode: '' })).toEqual({
      analyze: false,
      review: false,
      adopt_mode: 'babysit',
    })
  })

  it('settles a ticket that waits for a mode by the mode, not an analysis', () => {
    const waiting = { ...issueWithPrs, awaitingMode: true }
    expect(canAnalyze(waiting)).toBe(false)
    expect(claimModes(waiting, { analyze: true, review: false, adopt_mode: 'babysit' })).toEqual({
      analyze: false,
      review: false,
      adopt_mode: 'babysit',
    })
  })

  it('keeps a plain issue claim as it was', () => {
    const plain = { isPr: false, hasExistingPr: false, own: false, awaitingMode: false }
    expect(claimModes(plain, { analyze: false, review: false, adopt_mode: '' })).toEqual({
      analyze: false,
      review: false,
      adopt_mode: undefined,
    })
  })
})

group('reviewing a pull request', () => {
  const externalPr = { ...ownPr, own: false }
  const review = { analyze: false, review: true, adopt_mode: 'takeover' as const }

  it('asks for no mode and sends none', () => {
    for (const pr of [ownPr, externalPr]) {
      expect(claimChoice(pr, review)).toEqual({ show: false, implicitBabysit: false })
      expect(claimModes(pr, review)).toEqual({
        analyze: false,
        review: true,
        adopt_mode: undefined,
      })
    }
  })

  it('is not for an issue, nor for a ticket that waits for a mode', () => {
    expect(canReview(issueWithPrs)).toBe(false)
    expect(canReview({ ...externalPr, awaitingMode: true })).toBe(false)
    // The switch stays on while the reference changes to an issue.
    expect(claimModes(ownIssue, review)).toEqual({
      analyze: false,
      review: false,
      adopt_mode: 'babysit',
    })
  })
})
