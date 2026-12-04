/** "3 min ago" for a time in the past. */
export function relative(iso: string | null | undefined, now: number = Date.now()): string {
  if (!iso) return ''
  const seconds = Math.round((now - new Date(iso).getTime()) / 1000)
  if (Number.isNaN(seconds)) return ''
  if (seconds < 45) return 'just now'
  const units: [string, number][] = [
    ['d', 86_400],
    ['h', 3_600],
    ['min', 60],
  ]
  for (const [unit, span] of units) {
    if (seconds >= span) return `${Math.floor(seconds / span)} ${unit} ago`
  }
  return '1 min ago'
}

export function clock(iso: string): string {
  return new Date(iso).toLocaleTimeString([], {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
}

export function stamp(iso: string | null | undefined): string {
  return iso ? new Date(iso).toLocaleString() : ''
}

export function size(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let n = bytes
  let unit = 0
  while (n >= 1024 && unit < units.length - 1) {
    n /= 1024
    unit += 1
  }
  return unit ? `${n.toFixed(1)} ${units[unit]}` : `${bytes} B`
}

export function firstLine(text: string | null | undefined, limit = 160): string {
  const line = String(text ?? '').split('\n')[0] ?? ''
  return line.length > limit ? `${line.slice(0, limit)}…` : line
}

export function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`
}

export type TextPart = { text: string; href?: string }

/** Text cut into plain parts and web links. */
export function linkParts(text: string): TextPart[] {
  return (
    text
      // A link ends before trailing punctuation: "(see https://x.y/z)." links x.y/z.
      .split(/(https?:\/\/[^\s"'<>]*[^\s"'<>.,;:!?)\]])/g)
      .map((part, i) => (i % 2 ? { text: part, href: part } : { text: part }))
      .filter((p) => p.text)
  )
}
