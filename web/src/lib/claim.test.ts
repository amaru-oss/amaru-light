import { describe as group, expect, it } from 'vitest'
import { adoptChoice } from './claim'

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
