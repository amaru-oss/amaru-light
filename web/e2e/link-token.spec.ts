// A link that signs in, in a new tab and in one that has the page already: a
// behaviour check that `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { mockApi } from './mock-api'

const savedToken = (page: Page) => page.evaluate(() => localStorage.getItem('amaru-token'))
const signIn = (page: Page) => page.getByRole('heading', { name: 'Sign in' })

test.describe('link that signs in', () => {
  test.beforeEach(async ({ page }) => {
    await mockApi(page)
    // The daemon refuses every request without its token.
    await page.route('**/api/**', async (route) => {
      const given = await route.request().headerValue('authorization')
      if (given === 'Bearer right') await route.fallback()
      else await route.fulfill({ status: 401, json: { error: 'token' } })
    })
  })

  test('keeps the token of a new tab and takes it out of the address', async ({ page }) => {
    await page.goto('/#/?token=right')
    await expect(page.getByRole('navigation').first()).toBeVisible()
    await expect(signIn(page)).toHaveCount(0)
    expect(await savedToken(page)).toBe('right')
    expect(page.url()).not.toContain('token')
  })

  test('leaves the sign-in screen of a tab that has the page', async ({ page }) => {
    await page.goto('/#/')
    await expect(signIn(page)).toBeVisible()
    await page.evaluate(() => (window.location.hash = '#/agents?token=right'))
    await expect(signIn(page)).toHaveCount(0)
    await expect(page.getByRole('navigation').first()).toBeVisible()
    expect(await savedToken(page)).toBe('right')
    expect(page.url()).not.toContain('token')
  })
})
