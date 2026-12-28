// The MCP page changes Wanaku through the daemon: a behaviour check that
// `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { ANSWERS } from './fixtures'
import type { WanakuInventory } from '@/lib/api/types'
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
  await expect(page.getByText('Could not turn off search_manual', { exact: true })).toBeVisible()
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

test('goes back to every forward after choosing one', async ({ page }) => {
  await page.goto('/#/mcp/tools')
  const forward = page.getByRole('combobox', { name: 'Forward' })
  await forward.click()
  await page.getByRole('option', { name: 'context7' }).click()
  await expect(page.getByText('search_manual')).toBeHidden()
  await forward.click()
  await page.getByRole('option', { name: 'All forwards' }).click()
  await expect(page.getByText('search_manual')).toBeVisible()
  await expect(page).toHaveURL(/\/mcp\/tools$/)
})

test('keeps the list when Wanaku stops answering, and says so', async ({ page }) => {
  await takeChanges(page)
  for (const [tab, shown] of [
    ['tools', 'search_manual'],
    ['forwards', 'staging-metrics'],
  ] as const) {
    await page.unroute('**/api/wanaku')
    await page.goto(`/#/mcp/${tab}`)
    await page.reload()
    await expect(page.getByText(shown).first()).toBeVisible()
    await page.route('**/api/wanaku', (route) =>
      route.fulfill({ status: 502, json: { error: 'cannot reach Wanaku' } }),
    )
    if (tab === 'tools') {
      await page.getByRole('switch', { name: 'Turn on search_manual' }).click()
    } else {
      await page.getByRole('button', { name: 'Actions of context7' }).click()
      await page.getByRole('menuitem', { name: 'Refresh' }).click()
    }
    await expect(page.getByRole('alert')).toContainText('cannot reach Wanaku')
    await expect(page.getByText(shown).first()).toBeVisible()
  }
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

test('edits a forward made outside Amaru, whatever its name', async ({ page }) => {
  const all = ANSWERS['/api/wanaku'] as WanakuInventory
  const [first] = all.forwards.filter((f) => !f.managed)
  const forwards = [{ ...first, name: 'team:docs' }]
  await page.route('**/api/wanaku', (route) => route.fulfill({ json: { ...all, forwards } }))
  const changes = await takeChanges(page, 200, { name: 'team:docs', available: true })
  await page.goto('/#/mcp/forwards')
  await page.getByRole('button', { name: 'Actions of team:docs' }).click()
  await page.getByRole('menuitem', { name: 'Edit' }).click()
  await page.getByRole('button', { name: 'Save changes' }).click()
  await expect(page.getByRole('dialog')).toBeHidden()
  expect(changes).toHaveLength(1)
  expect(changes[0]).toContain('PUT /api/wanaku/forwards/team%3Adocs')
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
