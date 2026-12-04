// How the page words values of the settings files.

import type { Reaction } from './api/types'

const UNITS: Record<string, [string, string]> = {
  s: ['second', 'seconds'],
  m: ['minute', 'minutes'],
  h: ['hour', 'hours'],
  d: ['day', 'days'],
}

/** `45m` → `45 minutes`, `forever` stays; anything else is shown as is. */
export function spanLabel(span: string): string {
  const match = /^(\d+)([smhd])$/.exec(span.trim())
  if (!match) return span
  const [, digits = '', unit = ''] = match
  const names = UNITS[unit]
  if (!names) return span
  const count = Number(digits)
  return `${count} ${count === 1 ? names[0] : names[1]}`
}

const REACTIONS: Record<Reaction, string> = {
  off: 'none',
  thumbs_up: '👍 thumbs up',
  eyes: '👀 eyes',
  heart: '❤️ heart',
  rocket: '🚀 rocket',
  hooray: '🎉 hooray',
  laugh: '😄 laugh',
}

export function reactionLabel(reaction: Reaction): string {
  return REACTIONS[reaction]
}

/** A command line as the operator would type it. */
export function commandLine(parts: readonly string[]): string {
  return parts
    .map((p) => (/^[\w@%+=:,./-]+$/.test(p) ? p : `'${p.replace(/'/g, `'\\''`)}'`))
    .join(' ')
}
