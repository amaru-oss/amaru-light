// The time zone on the settings page and where times are shown, against the
// fixtures.

import { expect, test } from '@playwright/test'
import { info, NOW } from './fixtures'
import { mockApi } from './mock-api'

test.use({ timezoneId: 'Asia/Tokyo' })

test('uses the time zone of the browser until one is chosen', async ({ page }) => {
  await page.clock.setFixedTime(NOW)
  await mockApi(page)
  await page.goto('/#/')
  // 20:40 UTC, as the daemon has it, is the next day in Tokyo.
  await expect(
    page.getByText('work resumes at 2026-12-02 05:40 (Asia/Tokyo)').first(),
  ).toBeVisible()
  await expect(page.getByText('resets 2026-12-02 05:40 (Asia/Tokyo)').first()).toBeVisible()
  await expect(page.getByText('(UTC)')).toHaveCount(0)
})

test('names the time zone of the times of a scheduled job', async ({ page }) => {
  await page.clock.setFixedTime(NOW)
  await mockApi(page)
  await page.goto('/#/cron/1')
  // The next run and the last one, the run in the list and the one shown.
  for (const label of ['Next run', 'Last run'])
    await expect(page.locator('dl > div', { hasText: label })).toContainText('GMT+9')
  await expect(page.getByRole('heading', { name: /^Run of .*GMT\+9$/ })).toBeVisible()
  for (const run of await page.getByRole('list', { name: 'Runs' }).getByRole('button').all())
    await expect(run).toContainText('GMT+9')
})

test('finds a time zone, saves it and shows times in it', async ({ page }) => {
  await page.clock.setFixedTime(NOW)
  await mockApi(page)
  let timezone: string | null = null
  const sent: unknown[] = []
  await page.route('**/api/settings/policy', async (route) => {
    if (route.request().method() !== 'PUT') return route.fallback()
    const changes = route.request().postDataJSON() as { timezone: string | null }
    sent.push(changes)
    timezone = changes.timezone
    return route.fulfill({
      json: {
        effective: {
          poll_interval: '1m',
          max_parallel: 2,
          bot_login: 'amaru-bot',
          timezone,
          guard_enabled: false,
          guard_inputs: ['issue', 'review'],
          guard_on_error: 'block',
          guard_timeout: '30s',
        },
        stored: { timezone },
      },
    })
  })
  await page.route('**/api/info', (route) =>
    route.fulfill({ json: { ...info, daemon: { ...info.daemon, timezone } } }),
  )
  await page.goto('/#/settings')
  const picker = page.getByLabel('Time zone', { exact: true })
  await expect(picker).toHaveText('Automatic (Asia/Tokyo)')
  await picker.click()
  await page.getByPlaceholder('Search time zones').fill('sao paulo')
  await page.keyboard.press('Enter')
  await expect.poll(() => sent).toEqual([{ timezone: 'America/Sao_Paulo' }])
  await expect(picker).toHaveText('America/Sao_Paulo')

  // It wins over the browser's.
  await page.goto('/#/')
  await expect(page.getByText('work resumes at 17:40 (America/Sao_Paulo)').first()).toBeVisible()

  // And the browser's comes back.
  await page.goto('/#/settings')
  await picker.click()
  await page.getByRole('option', { name: 'Automatic (Asia/Tokyo)' }).click()
  await expect.poll(() => sent.at(-1)).toEqual({ timezone: null })
  await expect(picker).toHaveText('Automatic (Asia/Tokyo)')
})
