// The designer warns about unsaved changes only when they would be lost: a
// behaviour check that `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import type { WorkflowDetail } from '../src/lib/api/workflow-types'
import { ANSWERS } from './fixtures'
import { mockApi } from './mock-api'

const DESIGNER = '/#/projects/acme/widgets/workflows/review-then-ship'

/** Open the designer and leave an unsaved change in it, with a step's panel open. */
async function edit(page: Page) {
  await page.goto(DESIGNER)
  await page.getByRole('toolbar', { name: 'Add a step' }).getByText('Agent step').click()
  await expect(page.getByRole('dialog')).toBeVisible()
  await expect(page.getByText('Unsaved changes')).toBeVisible()
}

test.describe('designer with unsaved changes', () => {
  let warnings: string[]

  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 })
    await mockApi(page)
    warnings = []
    page.on('dialog', (dialog) => {
      warnings.push(dialog.message())
      void dialog.dismiss()
    })
  })

  test('opens and closes a step without a warning', async ({ page }) => {
    await edit(page)
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click()
    await expect(page.getByRole('dialog')).toBeHidden()
    await page.locator('.react-flow__node').first().click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('dialog')).toBeHidden()
    await expect(page.getByText('Unsaved changes')).toBeVisible()
    expect(warnings).toEqual([])
  })

  test('warns before another page, and stays when told to', async ({ page }) => {
    await edit(page)
    await page.keyboard.press('Escape')
    await expect(page.getByRole('dialog')).toBeHidden()
    await page.getByRole('link', { name: 'Back to workflows' }).click()
    await expect.poll(() => warnings.length).toBe(1)
    await expect(page.getByText('Unsaved changes')).toBeVisible()
  })

  test('warns before another version', async ({ page }) => {
    await edit(page)
    await page.keyboard.press('Escape')
    await expect(page.getByRole('dialog')).toBeHidden()
    await page.getByRole('combobox', { name: 'Version' }).click()
    await page.getByRole('option', { name: /Version 3/ }).click()
    await expect.poll(() => warnings.length).toBe(1)
    await expect(page.getByText('Unsaved changes')).toBeVisible()
  })

  test('saves a new draft of a published version without a warning', async ({ page }) => {
    const path = '/api/workflows/review-then-ship'
    const detail = ANSWERS[path] as WorkflowDetail
    const [published, draft] = detail.versions
    let saved = false
    await page.route(`**${path}`, (route) =>
      route.fulfill({
        json: {
          ...detail,
          workflow: { ...detail.workflow, draft: saved ? 4 : null },
          versions: saved ? [published, draft] : [published],
        },
      }),
    )
    await page.route(`**${path}/draft`, (route) => {
      saved = true
      return route.fulfill({ json: draft })
    })
    await page.goto(`${DESIGNER}?v=3`)
    await page.getByRole('button', { name: 'Edit as a new draft' }).click()
    await page.getByRole('toolbar', { name: 'Add a step' }).getByText('Agent step').click()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('dialog')).toBeHidden()
    await page.getByRole('button', { name: 'Save draft' }).click()
    await expect(page).toHaveURL(/v=4/)
    await expect(page.getByText('Unsaved changes')).toBeHidden()
    expect(warnings).toEqual([])
  })
})
