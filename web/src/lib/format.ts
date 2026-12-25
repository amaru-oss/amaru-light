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

/** "20:40 UTC", with the date when that is not today: "2026-12-16 20:40 UTC". */
export function utcTime(iso: string, now: number = Date.now()): string {
  const [day, time] = new Date(iso).toISOString().split('T') as [string, string]
  const today = new Date(now).toISOString().startsWith(day)
  return `${today ? '' : `${day} `}${time.slice(0, 5)} UTC`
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

export function usd(value: number | null | undefined): string {
  if (value == null) return '-'
  return value < 0.01 && value > 0 ? `$${value.toFixed(4)}` : `$${value.toFixed(2)}`
}

export function tokens(value: number | null | undefined): string {
  if (value == null) return '-'
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}K`
  return String(value)
}

export function duration(secs: number): string {
  if (secs < 60) return `${secs}s`
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`
  const h = Math.floor(secs / 3600)
  const m = Math.floor((secs % 3600) / 60)
  return m ? `${h}h ${m}m` : `${h}h`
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

/** The time between two instants, or until now, as `duration` writes it. */
export function elapsed(from: string | null | undefined, to?: string | null): string {
  if (!from) return ''
  const end = to ? Date.parse(to) : Date.now()
  return duration(Math.max(0, Math.round((end - Date.parse(from)) / 1000)))
}

/** Hours and minutes of an instant, in local time: "10:45". */
export function hm(iso: string | null | undefined): string {
  if (!iso) return ''
  return new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false })
}

/**
 * An issue title in parts, as GitHub shows it: text between a pair of
 * backticks is code. A backtick without a partner stays as it is.
 */
export function titleParts(title: string): { text: string; code: boolean }[] {
  return title
    .split(/(`[^`]+`)/)
    .filter(Boolean)
    .map((part) =>
      /^`[^`]+`$/.test(part)
        ? { text: part.slice(1, -1), code: true }
        : { text: part, code: false },
    )
}

/** An issue title without the backticks around its code, where only text fits. */
export function plainTitle(title: string): string {
  return titleParts(title)
    .map((p) => p.text)
    .join('')
}
