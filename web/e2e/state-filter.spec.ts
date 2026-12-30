// Filtering tickets by group and by exact state, on both ticket lists:
// behaviour checks that `make screenshots` runs with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { info } from './fixtures'
import { mockApi } from './mock-api'

/** What the address after the `#` asks for. */
const search = (page: Page) =>
  Object.fromEntries(new URL(new URL(page.url()).hash.slice(1), 'http://page').searchParams)

const facet = (page: Page, value: string) =>
  page.getByRole('button', { name: `State: ${value}`, exact: true })

const exact = (page: Page, name: string) =>
  page.getByRole('menuitemcheckbox', { name, exact: true })

/** The queries of the ticket lists the page asked for, oldest first. */
function takeLists(page: Page) {
  const lists: Record<string, string>[] = []
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (url.pathname === '/api/tickets') lists.push(Object.fromEntries(url.searchParams))
  })
  return lists
}

const LISTS = [
  { name: 'all tickets', path: '/#/', repo: undefined },
  {
    name: 'the tickets of a project',
    path: '/#/projects/acme/widgets/tasks',
    repo: 'acme/widgets',
  },
]

for (const { name, path, repo } of LISTS) {
  test.describe(name, () => {
    test.beforeEach(async ({ page }) => {
      await mockApi(page)
    })

    test('filters by exact states, a group, and neither', async ({ page }) => {
      const lists = takeLists(page)
      await page.goto(`${path}?page=2&goal=implement&waiting=true&sort=title`)
      await facet(page, 'Any state').click()
      // The menu stays open for a second state.
      await exact(page, 'implementing').click()
      await expect.poll(() => search(page).state).toBe('IMPLEMENTING')
      await exact(page, 'blocked').click()
      await expect
        .poll(() => search(page))
        .toEqual({
          state: 'BLOCKED,IMPLEMENTING',
          goal: 'implement',
          waiting: 'true',
          sort: 'title',
        })
      await expect
        .poll(() => lists.at(-1))
        .toEqual({
          state: 'BLOCKED,IMPLEMENTING',
          goal: 'implement',
          waiting: 'true',
          sort: 'title',
          page: '1',
          per_page: '25',
          ...(repo ? { repo } : {}),
        })

      await page.getByRole('menuitemradio', { name: 'Needs you' }).click()
      await expect(facet(page, 'Needs you')).toBeVisible()
      await expect.poll(() => search(page)).toMatchObject({ group: 'blocked', goal: 'implement' })
      expect(search(page)).not.toHaveProperty('state')
      await expect.poll(() => lists.at(-1)?.state).toBe('BLOCKED')

      await page.getByRole('button', { name: 'Clear', exact: true }).click()
      await expect(facet(page, 'Any state')).toBeVisible()
      await expect.poll(() => search(page)).toEqual({ sort: 'title' })
      await expect.poll(() => lists.at(-1)).not.toHaveProperty('state')
      expect(lists.at(-1)?.repo).toBe(repo)
    })

    test('restores exact states from the address', async ({ page }) => {
      await page.goto(`${path}?state=IMPLEMENTING,BLOCKED`)
      await expect(facet(page, 'Custom: 2 states')).toBeVisible()
      await page.reload()
      await expect(facet(page, 'Custom: 2 states')).toBeVisible()
      await page.getByRole('table').getByRole('link').first().click()
      await expect(page).toHaveURL(/#\/tickets\/\d+/)
      await page.goBack()
      await expect(facet(page, 'Custom: 2 states')).toBeVisible()
      await page.goForward()
      await expect(page).toHaveURL(/#\/tickets\/\d+/)
    })

    test('a counter takes the place of exact states', async ({ page }) => {
      await page.goto(`${path}?state=DONE`)
      await expect(facet(page, 'Custom: done')).toBeVisible()
      await page.getByRole('button', { name: /^Needs you/ }).click()
      await expect(facet(page, 'Needs you')).toBeVisible()
      expect(search(page)).toEqual({ group: 'blocked' })
    })
  })
}

test('lists only tickets in the chosen states', async ({ page }) => {
  await mockApi(page)
  await page.goto('/#/?state=IMPLEMENTING')
  // The heading and the one ticket at work.
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(2)
  await expect(page.getByRole('table')).toContainText('Add a dark mode toggle')
  await page.goto('/#/?state=CANCELLED')
  await expect(page.getByText('No tickets match')).toBeVisible()
})

test('edits the states of a group into a custom selection, by keyboard', async ({ page }) => {
  await mockApi(page)
  await page.goto('/#/?group=done')
  await facet(page, 'Finished').focus()
  await page.keyboard.press('Enter')
  await expect(exact(page, 'done')).toBeChecked()
  await exact(page, 'cancelled').focus()
  await page.keyboard.press('Space')
  await expect.poll(() => search(page)).toEqual({ state: 'CANCELLED,DONE' })
  await page.keyboard.press('Escape')
  await expect(facet(page, 'Custom: 2 states')).toBeFocused()
})

test('offers the states the daemon names, also new ones, and keeps unknown ones', async ({
  page,
}) => {
  await mockApi(page)
  const states = [...info.states, { name: 'REHEARSING', active: true, terminal: false }]
  await page.route('**/api/info', (route) => route.fulfill({ json: { ...info, states } }))
  await page.goto('/#/?state=FROM_LATER')
  await facet(page, 'Custom: from later').click()
  await expect(page.getByRole('menuitemcheckbox')).toHaveCount(states.length + 1)
  await exact(page, 'rehearsing').click()
  await expect.poll(() => search(page)).toEqual({ state: 'FROM_LATER,REHEARSING' })
})

test('waits for the states of a group, and goes on without them', async ({ page }) => {
  await mockApi(page)
  const lists = takeLists(page)
  let answer = () => {}
  const held = new Promise<void>((done) => (answer = done))
  await page.route('**/api/info', async (route) => {
    await held
    await route.fulfill({ status: 404, json: { error: 'No info.' } })
  })
  await page.goto('/#/?group=blocked')
  await facet(page, 'Needs you').click()
  await expect(page.getByText('Loading the states…')).toBeVisible()
  expect(lists).toEqual([])
  answer()
  await expect(page.getByText('The states could not be loaded.')).toBeVisible()
  await expect.poll(() => lists.at(-1)?.state).toBe('BLOCKED')
})

test('fits a narrow, short screen', async ({ page }) => {
  await mockApi(page)
  await page.setViewportSize({ width: 320, height: 500 })
  await page.goto('/')
  await facet(page, 'Any state').click()
  await exact(page, 'cancelled').click()
  await expect.poll(() => search(page)).toEqual({ state: 'CANCELLED' })
  // Still in view after the list under it changed.
  await expect(page.getByText('No tickets match')).toBeAttached()
  await expect
    .poll(async () => {
      const box = await page.getByRole('menu').boundingBox()
      return (
        box !== null &&
        box.x >= 0 &&
        box.y >= 0 &&
        box.x + box.width <= 320 &&
        box.y + box.height <= 500
      )
    })
    .toBe(true)
  await expect(exact(page, 'cancelled')).toBeInViewport()
})
