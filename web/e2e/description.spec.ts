// The description of a ticket's issue on its links (issue #161): a behaviour
// check that `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { mockApi } from './mock-api'

const TITLE = 'Add a dark mode toggle to the settings page'
const card = (page: Page) => page.getByText('Acceptance criteria')

/** The requests the page sends from now on whose address has `part`. */
function requests(page: Page, part: RegExp): string[] {
  const seen: string[] = []
  page.on('request', (r) => {
    if (part.test(r.url())) seen.push(r.url())
  })
  return seen
}

test.describe('ticket description', () => {
  test.beforeEach(async ({ page }) => {
    await mockApi(page)
  })

  test('opens on the title, without loading its images, and closes with Esc', async ({ page }) => {
    const images = requests(page, /images\.example\.com/)
    await page.goto('/')
    await page.getByText(TITLE).hover()
    await expect(card(page)).toBeVisible()
    await expect(page.getByText('The settings page today')).toBeVisible()
    expect(images).toEqual([])
    await page.keyboard.press('Escape')
    await expect(card(page)).toBeHidden()
  })

  test('opens on keyboard focus and closes when the focus leaves', async ({ page }) => {
    await page.goto('/')
    const link = page.getByRole('link', { name: TITLE })
    await page.getByRole('button', { name: 'Updated' }).focus()
    await page.keyboard.press('Tab')
    await expect(link).toBeFocused()
    await expect(card(page)).toBeVisible()
    await page.keyboard.press('Tab')
    await expect(card(page)).toBeHidden()
  })

  test('stays closed over the rest of the row', async ({ page }) => {
    await page.goto('/')
    // The link covers the row, so it is what the pointer is over there.
    await page.getByRole('row', { name: TITLE }).getByRole('cell').last().hover({ force: true })
    await page.waitForTimeout(800)
    await expect(card(page)).toBeHidden()
  })

  test('stays open for a click in it after the keyboard opened it', async ({ page }) => {
    await page.goto('/')
    await page.getByRole('button', { name: 'Updated' }).focus()
    await page.keyboard.press('Tab')
    await card(page).click()
    await page.waitForTimeout(500)
    await expect(card(page)).toBeVisible()
    await page.mouse.move(0, 0)
    await expect(card(page)).toBeHidden()
  })

  test('reads the ticket once, and only when the pointer rests on its link', async ({ page }) => {
    await page.goto('/#/projects/acme/widgets')
    const links = page.locator('main a[href*="/tickets/"] > span')
    await links.first().waitFor()
    expect(await links.count()).toBeGreaterThan(1)
    const read = requests(page, /\/api\/tickets\/\d+$/)
    for (const link of await links.all()) await link.hover()
    await page.mouse.move(0, 0)
    await page.waitForTimeout(800)
    expect(read).toEqual([])
    const open = page.locator('[data-radix-popper-content-wrapper]')
    for (let i = 0; i < 2; i++) {
      await links.first().hover()
      await expect(open).toBeVisible()
      await page.mouse.move(0, 0)
      await expect(open).toBeHidden()
    }
    expect(read).toHaveLength(1)
  })

  test('is on the ticket page too, for those without a pointer', async ({ page }) => {
    await page.goto('/#/tickets/1')
    await expect(card(page)).toBeHidden()
    await page.getByRole('button', { name: 'Description' }).click()
    await expect(card(page)).toBeVisible()
  })
})
