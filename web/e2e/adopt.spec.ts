// A ticket that waits for babysit or takeover takes the choice on its own page
// (issue #449): a behaviour check that `make screenshots` runs with the
// screenshots.

import { expect, test } from '@playwright/test'
import { mockApi } from './mock-api'

test('a ticket takes over the pull request it found, by keyboard', async ({ page }) => {
  await mockApi(page)
  const claims: unknown[] = []
  await page.route('**/api/tickets', async (route) => {
    if (route.request().method() !== 'POST') return route.fallback()
    claims.push(route.request().postDataJSON())
    // Refused first: the page says why, and the choice stays.
    if (claims.length === 1)
      return route.fulfill({ status: 422, json: { error: 'GitHub did not answer' } })
    return route.fulfill({ json: { outcome: 'queued', ticket: { id: 9, state: 'PREPARING' } } })
  })
  await page.goto('/#/tickets/9')

  await expect(page.getByRole('button', { name: 'Unblock' })).toHaveCount(0)
  const choice = page.getByRole('radiogroup', { name: 'Adoption mode' })
  await expect(choice.getByRole('radio', { name: /Babysit/ })).toBeDisabled()
  await expect(page.getByText('does not allow edits by maintainers')).toBeVisible()
  const choose = page.getByRole('button', { name: 'Choose' })
  await expect(choose).toBeDisabled()

  const takeover = choice.getByRole('radio', { name: /Takeover/ })
  await takeover.focus()
  await page.keyboard.press('Space')
  await expect(takeover).toBeChecked()
  await choose.press('Enter')
  await expect(page.getByRole('alert')).toContainText('GitHub did not answer')
  await choose.press('Enter')
  await expect(page.getByText('Taking over PR #253', { exact: true })).toBeVisible()

  const claim = { issue: 'acme/widgets#109', adopt_mode: 'takeover', analyze: false }
  expect(claims).toMatchObject([claim, claim])
  await expect(page).toHaveURL(/#\/tickets\/9$/)
})

test('a ticket goes on by itself once its pull request is closed', async ({ page }) => {
  await mockApi(page)
  await page.route('**/api/resolve?*', (route) =>
    route.fulfill({
      json: {
        kind: 'issue',
        existing_ticket: {
          id: 9,
          state: 'BLOCKED',
          awaiting_mode: 253,
          awaited_pr: { babysit: 'closed' },
        },
      },
    }),
  )
  const unblocked = page.waitForRequest('**/api/tickets/9/unblock')
  await page.goto('/#/tickets/9')
  await page.getByRole('button', { name: 'Go on without it' }).click()
  await unblocked
  await expect(page.getByRole('radio', { name: /Takeover/ })).toHaveCount(0)
})
