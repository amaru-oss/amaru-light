import { expect, it } from 'vitest'
import {
  duration,
  linkParts,
  plainTitle,
  relative,
  size,
  titleParts,
  tokens,
  usd,
  utcTime,
} from './format'

it('formats sizes', () => {
  expect(size(512)).toBe('512 B')
  expect(size(1536)).toBe('1.5 KB')
  expect(size(5 * 1024 ** 3)).toBe('5.0 GB')
})

it('formats a time in UTC, with the date when it is not today', () => {
  const now = Date.parse('2026-12-31T19:00:00Z')
  expect(utcTime('2026-12-31T20:40:59Z', now)).toBe('20:40 UTC')
  expect(utcTime('2027-01-01T01:40:00Z', now)).toBe('2027-01-01 01:40 UTC')
})

it('formats relative times', () => {
  const now = Date.parse('2026-12-01T12:00:00Z')
  expect(relative('2026-12-01T11:59:50Z', now)).toBe('just now')
  expect(relative('2026-12-01T11:50:00Z', now)).toBe('10 min ago')
  expect(relative('2026-11-29T12:00:00Z', now)).toBe('2 d ago')
  expect(relative(null, now)).toBe('')
})

it('leaves trailing punctuation out of links', () => {
  expect(linkParts('terms (https://example.com/legal).')[1]).toEqual({
    text: 'https://example.com/legal',
    href: 'https://example.com/legal',
  })
})

it('finds links in text', () => {
  expect(linkParts('Open https://example.com/x now')).toEqual([
    { text: 'Open ' },
    { text: 'https://example.com/x', href: 'https://example.com/x' },
    { text: ' now' },
  ])
})

it('formats USD values', () => {
  expect(usd(1.5)).toBe('$1.50')
  expect(usd(0.005)).toBe('$0.0050')
  expect(usd(null)).toBe('-')
  expect(usd(0)).toBe('$0.00')
})

it('formats token counts', () => {
  expect(tokens(500)).toBe('500')
  expect(tokens(1500)).toBe('1.5K')
  expect(tokens(2_500_000)).toBe('2.5M')
  expect(tokens(null)).toBe('-')
})

it('formats durations in seconds', () => {
  expect(duration(45)).toBe('45s')
  expect(duration(90)).toBe('1m 30s')
  expect(duration(3700)).toBe('1h 1m')
  expect(duration(7200)).toBe('2h')
})

it('keeps type roles next to text colors', async () => {
  const { cn } = await import('./utils')
  expect(cn('text-control text-primary-foreground', 'text-label')).toBe(
    'text-primary-foreground text-label',
  )
})

it('splits an issue title at its code', () => {
  expect(titleParts('Add `Layout` as a Resource')).toEqual([
    { text: 'Add ', code: false },
    { text: 'Layout', code: true },
    { text: ' as a Resource', code: false },
  ])
  expect(titleParts('No code')).toEqual([{ text: 'No code', code: false }])
  // One without a partner is text.
  expect(plainTitle("Don't drop the ` key")).toBe("Don't drop the ` key")
  expect(plainTitle('`a` and `b` and `')).toBe('a and b and `')
  expect(titleParts('')).toEqual([])
})
