// Installing, approving and using plugins: behaviour checks that
// `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { mockApi } from './mock-api'
import { PLUGIN_ANSWERS } from './plugin-fixtures'

/** Answer what changes something, and collect it as `METHOD path body`. */
async function takeChanges(page: Page, status = 200, answer: unknown = {}) {
  const changes: string[] = []
  await page.route(/\/api\/(plugins|marketplaces|secrets)/, async (route) => {
    const request = route.request()
    if (request.method() === 'GET') return route.fallback()
    changes.push(
      `${request.method()} ${new URL(request.url()).pathname} ${request.postData() ?? ''}`,
    )
    await route.fulfill({ status, json: answer })
  })
  return changes
}

test.beforeEach(async ({ page }) => {
  await mockApi(page)
})

test('installs what was approved, then saves the new secret', async ({ page }) => {
  const changes = await takeChanges(page)
  await page.goto('/#/plugins?tab=browse')
  await page.getByRole('button', { name: 'Install Post to chat' }).click()
  const install = page.getByRole('button', { name: 'Approve and install' })
  await expect(install).toBeDisabled()
  await page.getByRole('textbox', { name: 'Address of chat' }).fill('https://chat.acme.example')
  await page.getByRole('textbox', { name: 'CHAT_TOKEN' }).fill('made-up')
  await install.click()
  await expect(page.getByRole('dialog')).toBeHidden()
  expect(changes).toHaveLength(2)
  expect(changes[0]).toMatch(
    /^POST \/api\/marketplaces\/amaru-oss\/amaru-plugins\/plugins\/chat-message .*"approval":\{"hosts":\{"chat":"https:\/\/chat.acme.example"\},"secrets":\{"CHAT_TOKEN":"PLUGIN_CHAT_MESSAGE_CHAT_TOKEN"\}\}/,
  )
  expect(changes[1]).toBe('PUT /api/secrets/PLUGIN_CHAT_MESSAGE_CHAT_TOKEN {"value":"made-up"}')
})

test('saves no secret when the plugin is refused, and says why', async ({ page }) => {
  const changes = await takeChanges(page, 422, { error: 'the digests differ' })
  await page.goto('/#/plugins?tab=browse')
  await page.getByRole('button', { name: 'Install Post to chat' }).click()
  await page.getByRole('combobox', { name: 'Secret for CHAT_TOKEN' }).click()
  await page.getByRole('option', { name: 'Use CONTEXT7_API_KEY' }).click()
  await page.getByRole('button', { name: 'Approve and install' }).click()
  await expect(page.getByRole('alert')).toHaveText('the digests differ')
  expect(changes).toHaveLength(1)
  expect(changes[0]).toContain('"CHAT_TOKEN":"CONTEXT7_API_KEY"')
})

test('sends a plugin file as it is', async ({ page }) => {
  const changes = await takeChanges(page, 422, { error: 'the file is not a WebAssembly component' })
  await page.goto('/#/plugins')
  await page
    .getByLabel('Plugin file')
    .setInputFiles({ name: 'say.wasm', mimeType: '', buffer: Buffer.from('not wasm') })
  await expect(page.getByText('Could not install say.wasm')).toBeVisible()
  expect(changes).toEqual(['POST /api/plugins not wasm'])
})

test('adds a marketplace only after its index was read', async ({ page }) => {
  const changes = await takeChanges(page, 200, { repo: 'acme/amaru-plugins' })
  await page.goto('/#/plugins')
  await page.getByRole('button', { name: 'Add marketplace' }).click()
  const repo = page.getByRole('textbox', { name: 'GitHub repository' })
  await repo.fill('acme/amaru-plugins')
  await page.getByRole('button', { name: 'Read its index' }).click()
  await expect(page.getByText('Found an index with 2 plugins')).toBeVisible()
  // Another repository was not read yet.
  await repo.fill('acme/other')
  await expect(page.getByRole('button', { name: 'Read its index' })).toBeVisible()
  expect(changes).toEqual([])
  await repo.fill('acme/amaru-plugins')
  await page.getByRole('dialog').getByRole('button', { name: 'Add marketplace' }).click()
  await expect(page).toHaveURL(/tab=browse/)
  expect(changes).toEqual(['POST /api/marketplaces {"repo":"acme/amaru-plugins"}'])
})

test('adds a plugin as a step, and moves a step to a newer version', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/#/projects/acme/widgets/workflows/ship-and-tell')
  await page.getByRole('toolbar', { name: 'Add a step' }).getByText('Deploy preview').click()
  await expect(page.locator('.react-flow__node[data-id="deploy-preview"]')).toBeVisible()
  await page.getByRole('combobox', { name: 'environment' }).click()
  await page.getByRole('option', { name: 'staging' }).click()
  await expect(page.getByRole('combobox', { name: 'environment' })).toHaveText('staging')
  await page.keyboard.press('Escape')
  await page.locator('.react-flow__node[data-id="log"]').click()
  await page.getByRole('button', { name: 'Use version 0.4.0' }).click()
  await expect(page.locator('.react-flow__node[data-id="log"]')).toContainText('changelog 0.4.0')
  // Turned off: not to add.
  await expect(page.getByRole('toolbar').getByText('Release notes')).toHaveCount(0)
})

test('keeps an approved secret that only the daemon has', async ({ page }) => {
  const changes = await takeChanges(page)
  await page.route('**/api/secrets', (route) => route.fulfill({ json: { secrets: [] } }))
  await page.route('**/api/plugins', async (route) => {
    if (route.request().method() !== 'GET') return route.fallback()
    const plugins = structuredClone(PLUGIN_ANSWERS['/api/plugins'])
    for (const version of plugins.flatMap((p) => p.versions)) version.missing_secrets = []
    await route.fulfill({ json: plugins })
  })
  await page.goto('/#/plugins')
  await page.getByRole('button', { name: 'Actions of Deploy preview' }).click()
  await page.getByRole('menuitem', { name: 'What it may use' }).click()
  await expect(page.getByRole('combobox', { name: 'Secret for DEPLOY_KEY' })).toHaveText(
    'Use DEPLOY_KEY',
  )
  await page.getByRole('textbox', { name: 'Address of deploy' }).fill('https://new.acme.example')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('dialog')).toBeHidden()
  expect(changes).toHaveLength(1)
  expect(changes[0]).toContain('"secrets":{"DEPLOY_KEY":"DEPLOY_KEY"}')
})
