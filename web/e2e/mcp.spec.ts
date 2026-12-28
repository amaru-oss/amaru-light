// The MCP page changes Wanaku through the daemon: a behaviour check that
// `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { ANSWERS } from './fixtures'
import { mockApi } from './mock-api'

/** Answer changes under /api/wanaku, and collect them as `METHOD path body`. */
async function takeChanges(page: Page, status = 200, answer: unknown = {}) {
  const changes: string[] = []
  await page.route('**/api/wanaku/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    changes.push(`${request.method()} ${path} ${request.postData()}`)
    await route.fulfill({ status, json: answer })
  })
  return changes
}

test.beforeEach(async ({ page }) => {
  await mockApi(page)
})

test('turns a tool off for the agents', async ({ page }) => {
  const changes = await takeChanges(page)
  await page.goto('/#/mcp/tools')
  await page.getByRole('switch', { name: 'Turn on search_manual' }).click()
  await expect
    .poll(() => changes)
    .toEqual(['PATCH /api/wanaku/tools/search_manual {"namespace":"amaru","enabled":false}'])
})

test('says why a tool could not be turned off, and leaves it on', async ({ page }) => {
  await takeChanges(page, 502, { error: 'cannot reach Wanaku' })
  await page.goto('/#/mcp/tools')
  const tool = page.getByRole('switch', { name: 'Turn on search_manual' })
  await tool.click()
  await expect(page.getByText('Could not turn off search_manual')).toBeVisible()
  await expect(tool).toBeChecked()
})

test('narrows the list, and keeps that in the address', async ({ page }) => {
  await page.goto('/#/mcp/tools?state=off')
  await expect(page.getByText('delete_page')).toBeVisible()
  await expect(page.getByText('search_manual')).toBeHidden()
  await page.getByRole('searchbox', { name: 'Search tools' }).fill('nothing')
  await page.getByRole('button', { name: 'Clear filters' }).click()
  await expect(page.getByText('search_manual')).toBeVisible()
  await expect(page).toHaveURL(/\/mcp\/tools$/)
})

test('edits and deletes only a forward made by hand', async ({ page }) => {
  const changes = await takeChanges(page, 200, { name: 'widgets-docs', available: true })
  await page.goto('/#/mcp/forwards')
  await page.getByRole('button', { name: 'Actions of context7' }).click()
  await expect(page.getByRole('menuitem')).toHaveText(['Refresh', 'Open its MCP server'])
  await page.keyboard.press('Escape')

  await page.getByRole('button', { name: 'Actions of widgets-docs' }).click()
  await page.getByRole('menuitem', { name: 'Edit' }).click()
  await page.getByRole('textbox', { name: 'Address' }).fill('http://new.example.test/mcp')
  await page.getByRole('button', { name: 'Save changes' }).click()
  await expect(page.getByRole('dialog')).toBeHidden()

  await page.getByRole('button', { name: 'Actions of widgets-docs' }).click()
  await page.getByRole('menuitem', { name: 'Delete' }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click()
  await expect
    .poll(() => changes)
    .toEqual([
      'PUT /api/wanaku/forwards/widgets-docs {"address":"http://new.example.test/mcp","namespace":"amaru"}',
      'DELETE /api/wanaku/forwards/widgets-docs {}',
    ])
})

test('without Wanaku shows the servers alone', async ({ page }) => {
  const info = { ...(ANSWERS['/api/info'] as object), wanaku: null }
  await page.route('**/api/info', (route) => route.fulfill({ json: info }))
  await page.goto('/#/mcp')
  await expect(page.getByRole('tab')).toHaveText(['Servers'])
  await expect(page.getByRole('link', { name: 'Open Wanaku' })).toBeHidden()
  await page.goto('/#/mcp/tools')
  await expect(page.getByText('Wanaku is turned off')).toBeVisible()
})

test('says that Wanaku does not answer, not that there is nothing', async ({ page }) => {
  await page.route('**/api/wanaku', (route) =>
    route.fulfill({ status: 502, json: { error: 'cannot reach Wanaku at http://127.0.0.1:8080' } }),
  )
  await page.goto('/#/mcp/resources')
  await expect(page.getByRole('alert')).toContainText('cannot reach Wanaku')
})

test('opens the addresses the servers had under Agents', async ({ page }) => {
  await page.goto('/#/agents/mcp/context7')
  await expect(page).toHaveURL(/\/mcp\/servers\/context7$/)
  await expect(page.getByRole('heading', { name: 'Context7' })).toBeVisible()
  await page.goto('/#/agents/mcp')
  await expect(page).toHaveURL(/\/mcp$/)
})
