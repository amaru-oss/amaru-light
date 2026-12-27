// The daemon policy on the settings page, against the fixtures.

import { expect, test } from '@playwright/test'
import { mockApi } from './mock-api'

test('sends only the edited fields of the policy', async ({ page }) => {
  await mockApi(page)
  const sent: unknown[] = []
  await page.route('**/api/settings/policy', async (route) => {
    if (route.request().method() !== 'PUT') return route.fallback()
    sent.push(route.request().postDataJSON())
    return route.fulfill({ status: 422, json: { error: 'Not saved in this test.' } })
  })
  await page.goto('/#/settings')
  // The first one saves the page's token.
  const save = page.getByRole('button', { name: 'Save', exact: true }).last()
  await expect(save).toBeDisabled()
  await page.getByLabel('Guard timeout').fill('45s')
  await save.click()
  await expect.poll(() => sent).toEqual([{ guard_timeout: '45s' }])
  // Empty takes the stored login out, so that the account of gh is used.
  await page.getByLabel('Bot login').fill('')
  await expect(save).toBeEnabled()
  await save.click()
  await expect.poll(() => sent.at(-1)).toEqual({ guard_timeout: '45s', bot_login: null })
})
