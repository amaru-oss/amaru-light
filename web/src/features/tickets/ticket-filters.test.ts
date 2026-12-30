import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import type { TicketFilters } from '@/lib/tickets'
import { TicketFilterBar } from './ticket-filters'

describe('TicketFilterBar state facet', () => {
  const html = (filters: TicketFilters) =>
    renderToStaticMarkup(
      createElement(TicketFilterBar, { filters, info: undefined, onChange: () => {} }),
    )
  it('tells a group from a custom selection', () => {
    expect(html({})).toContain('aria-label="State: Any state"')
    expect(html({ group: 'blocked' })).toContain('aria-label="State: Needs you"')
    expect(html({ state: 'BLOCKED' })).toContain('aria-label="State: Custom: blocked"')
    expect(html({ state: 'BLOCKED,DONE' })).toContain('aria-label="State: Custom: 2 states"')
  })
  it('offers to clear exact states', () => {
    expect(html({})).not.toContain('Clear')
    expect(html({ state: 'BLOCKED' })).toContain('Clear')
  })
})

describe('TicketFilterBar search field', () => {
  it('does not shrink below its minimum width when the filter row is full', () => {
    const html = renderToStaticMarkup(
      createElement(TicketFilterBar, {
        filters: {},
        info: undefined,
        onChange: () => {},
        waiting: 3,
      }),
    )
    // The search wrapper is the first flex-1 element; it must keep its minimum width.
    const match = /<div class="([^"]*\bflex-1\b[^"]*)"/.exec(html)
    expect(match).not.toBeNull()
    const classes = (match?.[1] ?? '').split(' ')
    expect(classes).toContain('sm:shrink-0')
    expect(classes).toContain('sm:min-w-72')
  })
})
