// The environment and setup steps of a runtime, against the fixtures.

import { expect, test } from '@playwright/test'
import { mockApi } from './mock-api'

test('changes only the variables and steps that were edited', async ({ page }) => {
  await mockApi(page)
  const sent: { env?: unknown; setup?: unknown }[] = []
  await page.route('**/api/runtimes/lab', async (route) => {
    if (route.request().method() !== 'PUT') return route.fallback()
    sent.push(route.request().postDataJSON())
    return route.fulfill({ json: { name: 'lab' } })
  })
  await page.goto('/#/agents/runtimes')

  await page.getByRole('button', { name: 'Remove HTTPS_PROXY' }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click()
  await expect.poll(() => sent.at(-1)?.env).toEqual({ HTTPS_PROXY: null })

  const variables = page.getByLabel('Set variables').last()
  const saveVariables = page.getByRole('button', { name: 'Save variables' }).last()
  await variables.fill('oops')
  await expect(page.getByText('"oops" is not NAME=value')).toBeVisible()
  await expect(saveVariables).toBeDisabled()
  await variables.fill('OPENCODE_LOG=debug')
  await saveVariables.click()
  await expect.poll(() => sent.at(-1)?.env).toEqual({ OPENCODE_LOG: 'debug' })
  await expect(variables).toHaveValue('')

  const steps = page.getByLabel('Setup steps').last()
  await expect(steps).toHaveValue('plugin install reviewer@acme')
  await steps.fill('plugin install "my reviewer"')
  await page.getByRole('button', { name: 'Save steps' }).last().click()
  await expect.poll(() => sent.at(-1)?.setup).toEqual([['plugin', 'install', 'my reviewer']])
  for (const change of sent) expect(Object.keys(change)).toHaveLength(2)
})
