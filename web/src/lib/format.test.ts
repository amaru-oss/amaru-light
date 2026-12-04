import { expect, it } from 'vitest'
import { linkParts, relative, size } from './format'

it('formats sizes', () => {
  expect(size(512)).toBe('512 B')
  expect(size(1536)).toBe('1.5 KB')
  expect(size(5 * 1024 ** 3)).toBe('5.0 GB')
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

it('keeps type roles next to text colors', async () => {
  const { cn } = await import('./utils')
  expect(cn('text-control text-primary-foreground', 'text-label')).toBe(
    'text-primary-foreground text-label',
  )
})
