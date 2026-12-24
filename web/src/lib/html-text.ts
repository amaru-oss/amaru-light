/** The part of a Markdown syntax tree (hast) that `rehypeHtmlText` reads. */
interface Node {
  type: string
  tagName?: string
  value?: string
  properties?: Record<string, unknown>
  children?: Node[]
}

const ENTITIES: Record<string, string> = {
  amp: '&',
  apos: "'",
  gt: '>',
  hellip: '…',
  lt: '<',
  mdash: '—',
  nbsp: ' ',
  ndash: '–',
  quot: '"',
}

function decode(entity: string, name: string): string {
  if (!name.startsWith('#')) return ENTITIES[name] ?? entity
  const code = /^#x/i.test(name) ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10)
  return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : entity
}

/**
 * The readable text of a piece of HTML: no comments, tags, scripts or styles,
 * the `alt` text in place of an image, and a space where a line or a block ends. The result is text and is only ever
 * shown as text, so a tag this misses is harmless.
 */
function htmlText(html: string): string {
  return html
    .replace(/<!--[\s\S]*?(-->|$)/g, '')
    .replace(/<(script|style)\b[\s\S]*?(<\/\1\s*>|$)/gi, '')
    .replace(/<img\b[^>]*?\balt\s*=\s*(?:"([^"]*)"|'([^']*)')[^>]*>/gi, (_, a, b) => a ?? b ?? '')
    .replace(/<br\b[^>]*>|<\/(?:p|div|li|td|th|tr|h[1-6]|summary)\s*>/gi, ' ')
    .replace(/<\/?[a-z][^>]*>/gi, '')
    .replace(/&(#x[\da-f]+|#\d+|[a-z]+);/gi, decode)
}

/** Where a text needs a paragraph of its own. */
const BLOCKS = new Set(['blockquote', 'li'])

function textOf(node: Node, parent: Node): Node[] {
  if (node.tagName === 'img') {
    const alt = node.properties?.alt
    return typeof alt === 'string' && alt ? [{ type: 'text', value: alt }] : []
  }
  if (node.type !== 'raw') {
    clean(node)
    return [node]
  }
  const value = htmlText(node.value ?? '')
  const block = parent.type === 'root' || BLOCKS.has(parent.tagName ?? '')
  if (block ? !value.trim() : !value) return []
  const text = { type: 'text', value }
  return [block ? { type: 'element', tagName: 'p', properties: {}, children: [text] } : text]
}

function clean(node: Node) {
  if (node.children) node.children = node.children.flatMap((child) => textOf(child, node))
}

/**
 * A rehype plugin for Markdown from third parties: shows the text of the HTML
 * in it instead of its source, and the `alt` text instead of images, which
 * would tell a stranger's server that someone opened the page.
 */
export function rehypeHtmlText() {
  return clean
}
