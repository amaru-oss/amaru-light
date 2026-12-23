import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { TicketFilterBar } from './ticket-filters'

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
