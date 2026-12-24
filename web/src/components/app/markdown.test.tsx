import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'
import { Markdown } from './markdown'

const review = (body: string) => renderToStaticMarkup(<Markdown htmlAsText>{body}</Markdown>)
const visible = (html: string) => html.replace(/<[^>]*>/g, ' ')

it('shows the text of the HTML a review bot writes', () => {
  const html = review(
    [
      '<!-- This is an auto-generated comment -->',
      '',
      '**<picture><source srcset="https://bot.example/d.svg"><img alt="Major" src="https://bot.example/m.svg"></picture>&nbsp;Bug**',
      '',
      '<details>',
      '<summary>Unchecked index &amp; length</summary>',
      '',
      'The index can be `-1`.',
      '',
      '</details>',
      '',
      '<!-- fingerprint -->',
    ].join('\n'),
  )
  const text = visible(html)
  expect(text).not.toMatch(/&lt;|--&gt;|auto-generated|fingerprint|nbsp/)
  expect(html).not.toContain('bot.example')
  expect(text).toContain('Major')
  expect(text).toContain('Unchecked index &amp; length')
  expect(html).toContain('<code>-1</code>')
})

it('keeps the words of separate lines and cells apart', () => {
  expect(visible(review('first<br>second'))).toContain('first second')
  expect(visible(review('<ul><li>one</li><li>two</li></ul>'))).toContain('one two')
})

it('renders nothing active', () => {
  const html = review(
    '<script>alert(1)</script>\n\n<img src=x onerror="alert(2)">\n\n[go](javascript:alert(3))\n\n![pixel](https://bot.example/p.png)',
  )
  expect(html).not.toMatch(/script|onerror|alert|<img|bot\.example/)
  expect(html).toContain('pixel')
})

it('renders plain Markdown the same with and without HTML as text', () => {
  const body = '# Title\n\n**Bold** and `code`\n\n- one\n- two\n\n```rust\nlet a: Vec<String>;\n```'
  expect(review(body)).toBe(renderToStaticMarkup(<Markdown>{body}</Markdown>))
})

it('keeps what looks like a tag in text that is not a review', () => {
  const html = renderToStaticMarkup(<Markdown>{'Returns a Vec<String> now'}</Markdown>)
  expect(html).toContain('Vec&lt;String&gt;')
})
