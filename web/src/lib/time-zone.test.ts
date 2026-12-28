import { expect, it } from 'vitest'
import { browserZone, timeZones, zoneOf } from './time-zone'

it('prefers the saved time zone to the browser’s', () => {
  // Two, so that one of them is not the zone of the machine that tests.
  expect(zoneOf('Asia/Tokyo')).toBe('Asia/Tokyo')
  expect(zoneOf('America/Sao_Paulo')).toBe('America/Sao_Paulo')
})

it('uses the browser’s time zone when none is saved, or an unknown one', () => {
  expect(zoneOf(null)).toBe(browserZone())
  expect(zoneOf(undefined)).toBe(browserZone())
  expect(zoneOf('Mars/Olympus')).toBe(browserZone())
})

it('offers IANA time zones, UTC among them, each once', () => {
  const zones = timeZones()
  expect(zones).toEqual(expect.arrayContaining(['America/Sao_Paulo', 'Europe/Paris', 'UTC']))
  expect(new Set(zones).size).toBe(zones.length)
})
