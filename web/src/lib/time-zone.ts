// The time zone every date and time on the page is shown in.

import { useQuery } from '@tanstack/react-query'
import { infoQuery } from './api/queries'

/** The browser's own time zone. */
export function browserZone(): string {
  return new Intl.DateTimeFormat().resolvedOptions().timeZone
}

/** The time zone to use: the saved one, or the browser's when none is saved
 *  or this browser does not know it. */
export function zoneOf(saved: string | null | undefined): string {
  if (!saved) return browserZone()
  try {
    // Throws for a name this browser does not know.
    new Intl.DateTimeFormat(undefined, { timeZone: saved }).format()
    return saved
  } catch {
    return browserZone()
  }
}

/** The IANA time zones to choose from. The browser's list leaves out UTC. */
export function timeZones(): string[] {
  return [...new Set([...Intl.supportedValuesOf('timeZone'), 'UTC'])].toSorted()
}

/** The time zone chosen in the settings, or the browser's. */
export function useTimeZone(): string {
  return zoneOf(useQuery(infoQuery).data?.daemon.timezone)
}
