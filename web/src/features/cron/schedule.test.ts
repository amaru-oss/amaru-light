import { describe, expect, it } from 'vitest'
import { describeSchedule, SCHEDULE_HINT, validSchedule } from './schedule'

describe('validSchedule', () => {
  it('takes the five-field shapes the daemon runs', () => {
    for (const ok of ['* * * * *', '0 3 * * *', '*/15 * * * *', '0 9 * * 1-5', '30 2 1,15 * *'])
      expect(validSchedule(ok)).toBe(true)
  })

  it('refuses what the daemon would never run', () => {
    for (const bad of [
      '',
      '0 3 * *',
      '60 * * * *',
      '0 24 * * *',
      '0 0 0 * *',
      '*/0 * * * *',
      'a b c d e',
      '5-1 * * * *',
    ])
      expect(validSchedule(bad)).toBe(false)
  })
})

describe('describeSchedule', () => {
  it('reads common schedules out in words', () => {
    expect(describeSchedule('0 3 * * *')).toBe('Every day at 03:00 UTC')
    expect(describeSchedule('*/15 * * * *')).toBe('Every 15 minutes (UTC)')
    expect(describeSchedule('30 * * * *')).toBe('Every hour at :30 (UTC)')
    expect(describeSchedule('0 9 * * 1-5')).toBe('On weekdays at 09:00 UTC')
    expect(describeSchedule('0 4 * * 1')).toBe('On Monday at 04:00 UTC')
    expect(describeSchedule('0 6 1 * *')).toBe('Day 1 of every month at 06:00 UTC')
  })

  it('falls back to the expression, and hints at a broken one', () => {
    expect(describeSchedule('0 3 1-7 * 1')).toBe('0 3 1-7 * 1 (UTC)')
    // The daemon runs the multiples of the step: minute 0 only, or uneven.
    expect(describeSchedule('*/90 * * * *')).toBe('*/90 * * * * (UTC)')
    expect(describeSchedule('*/7 * * * *')).toBe('*/7 * * * * (UTC)')
    expect(describeSchedule('0 */5 * * *')).toBe('0 */5 * * * (UTC)')
    expect(describeSchedule('0 */6 * * *')).toBe('Every 6 hours at :00 (UTC)')
    expect(describeSchedule('nope')).toBe(SCHEDULE_HINT)
  })
})
