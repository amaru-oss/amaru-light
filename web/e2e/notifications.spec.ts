// The notification center in a browser (issue #295): focus, links, live
// changes and the read state. `make screenshots` runs it with the screenshots.

import { expect, test, type Page } from '@playwright/test'
import { notificationPage, notifications, NOW } from './fixtures'
import { mockApi } from './mock-api'
import type { Notification } from '@/lib/api/types'

/** A daemon that keeps the read state; `refuse` makes it fail changes. */
async function daemon(page: Page, list: Notification[] = notifications) {
  const state = { list, refuse: false, down: false }
  await page.clock.setFixedTime(NOW)
  await mockApi(page)
  // As the mock's stream, but the test can send a notice (`tell`).
  await page.addInitScript(() => {
    const real = window.fetch
    window.fetch = async (input, init) => {
      if (input !== '/api/live') return real(input, init)
      const encoder = new TextEncoder()
      const body = new ReadableStream({
        start(stream) {
          stream.enqueue(encoder.encode('event: hello\nid: 1-0\ndata: {}\n\n'))
          window.addEventListener('test-notice', () =>
            stream.enqueue(encoder.encode('id: 1-1\ndata: {"kind":"notifications"}\n\n')),
          )
        },
      })
      return new Response(body, { headers: { 'Content-Type': 'text/event-stream' } })
    }
  })
  await page.route('**/api/notifications**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    if (state.down) return route.abort()
    if (request.method() === 'GET')
      return route.fulfill({ json: notificationPage(state.list, url) })
    if (state.refuse) return route.fulfill({ status: 500, json: { error: 'disk full' } })
    const id = Number(url.pathname.split('/')[3])
    const { up_to: upTo } = request.postDataJSON() as { up_to?: number }
    state.list = state.list.map((n) =>
      n.id === id || n.id <= (upTo ?? 0) ? { ...n, read_at: NOW.toISOString() } : n,
    )
    return route.fulfill({ json: {} })
  })
  return state
}

const tell = (page: Page) => page.evaluate(() => window.dispatchEvent(new Event('test-notice')))
const bell = (page: Page) => page.getByRole('button', { name: /^Notifications/ })
const panel = (page: Page) => page.getByRole('dialog', { name: 'Notifications' })

for (const [name, width] of [
  ['popover', 1440],
  ['sheet', 390],
] as const) {
  test(`${name}: focus moves in, Esc closes it and focus returns to the bell`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 })
    await daemon(page)
    await page.goto('/')
    await expect(bell(page)).toHaveAccessibleName('Notifications, 3 unread')
    await bell(page).press('Enter')
    await expect(panel(page).locator(':focus')).toHaveCount(1)
    await panel(page).getByRole('button', { name: 'Mark all as read' }).press('Enter')
    // Now disabled: the keyboard stays in the panel.
    await expect(panel(page).locator(':focus')).toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(panel(page)).toHaveCount(0)
    await expect(bell(page)).toBeFocused()
    await expect(bell(page)).toHaveAccessibleName('Notifications')
    await page.reload()
    await expect(bell(page)).toHaveAccessibleName('Notifications')
  })
}

for (const [title, address] of [
  ['acme/widgets#42 waits for an approval', '#/tickets/1/runs/7'],
  ['Agent claude-work is not signed in', '#/agents/accounts'],
  ['Cron job nightly-clean failed', '#/cron/1'],
  ['acme/widgets#38 is done', '#/tickets/7'],
  ['The project is paused', '#/projects/acme/widgets'],
] as const) {
  test(`opens ${address}`, async ({ page }) => {
    const { list } = await daemon(page)
    await page.goto('/')
    await bell(page).click()
    await panel(page).getByRole('link', { name: title }).click()
    await expect(page).toHaveURL((url) => url.hash.split('?')[0] === address)
    await expect(panel(page)).toHaveCount(0)
    const wasUnread = !list.find((n) => n.title === title)?.read_at
    await expect(bell(page)).toHaveAccessibleName(
      wasUnread ? 'Notifications, 2 unread' : 'Notifications, 3 unread',
    )
  })
}

for (const path of [
  '/#/projects/acme/widgets/workflows/review-then-ship',
  '/#/projects/acme/widgets/workflows/review-then-ship/runs',
]) {
  for (const width of [1440, 768, 390]) {
    test(`is in view on ${path} at ${width}px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 })
      await daemon(page)
      await page.goto(path)
      await page.waitForLoadState('networkidle')
      await expect(bell(page)).toBeInViewport({ ratio: 1 })
      await bell(page).click()
      await expect(panel(page)).toBeVisible()
    })
  }
}

test('shows and announces a new alert once, without a refresh', async ({ page }) => {
  const state = await daemon(page)
  await page.goto('/')
  await expect(bell(page)).toHaveAccessibleName('Notifications, 3 unread')
  const live = page.locator('header [aria-live="polite"]')
  await expect(live).toBeEmpty()
  const alert = { ...notifications[0]!, id: 10, title: 'acme/widgets#43 is blocked' }
  state.list = [alert, ...state.list]
  await tell(page)
  await expect(bell(page)).toHaveAccessibleName('Notifications, 4 unread', { timeout: 1_000 })
  await expect(live).toHaveText('Action required: acme/widgets#43 is blocked')
  // Read in another tab: the count follows, and nothing is said.
  state.list = state.list.map((n) => ({ ...n, read_at: NOW.toISOString() }))
  await tell(page)
  await expect(bell(page)).toHaveAccessibleName('Notifications', { timeout: 1_000 })
  await expect(live).toHaveText('Action required: acme/widgets#43 is blocked')
})

test('announces an alert rewritten under the same id, each time', async ({ page }) => {
  const state = await daemon(page)
  await page.goto('/')
  const live = page.locator('header [aria-live="polite"]')
  const alert = { ...notifications[0]!, id: 10, title: 'acme/widgets#43 is blocked' }
  state.list = [alert, ...state.list]
  await tell(page)
  await expect(live).toHaveText('Action required: acme/widgets#43 is blocked')
  // The daemon rewrites the alert: same id, new description, read_at cleared.
  state.list = [
    { ...alert, description: 'waits for review', read_at: null },
    ...state.list.slice(1),
  ]
  await tell(page)
  await expect(live).toHaveText('Action required: acme/widgets#43 is blocked')
  // A second rewrite with the same title is said again, not left as it was.
  state.list = [{ ...alert, description: 'waits for CI', read_at: null }, ...state.list.slice(1)]
  await tell(page)
  await expect(live).toHaveText('Action required: acme/widgets#43 is blocked')
  await expect(live.locator('span')).toHaveCount(1)
})

test('goes back with an error when marking fails', async ({ page }) => {
  const state = await daemon(page)
  state.refuse = true
  await page.goto('/')
  await bell(page).click()
  await panel(page).getByRole('button', { name: 'Mark all as read' }).click()
  await expect(page.getByText('Could not mark as read', { exact: true }).first()).toBeVisible()
  await expect(bell(page)).toHaveAccessibleName('Notifications, 3 unread')
})

test('each filter has its items or its own empty state', async ({ page }) => {
  const state = await daemon(page)
  await page.goto('/')
  await bell(page).click()
  const items = panel(page).getByRole('listitem')
  await expect(items).toHaveCount(7)
  for (const [filter, count] of [
    ['Action required', 2],
    ['Errors', 1],
    ['Activity', 2],
  ] as const) {
    await panel(page).getByRole('radio', { name: filter }).click()
    await expect(items).toHaveCount(count)
  }
  state.list = []
  await tell(page)
  for (const [filter, empty] of [
    ['All', 'No notifications yet'],
    ['Action required', 'Nothing waits for you'],
    ['Errors', 'No errors'],
    ['Activity', 'No activity yet'],
  ] as const) {
    await panel(page).getByRole('radio', { name: filter }).click()
    await expect(panel(page).getByText(empty)).toBeVisible()
  }
})

test('loads older ones, and shows text from issues as text', async ({ page }) => {
  const many = Array.from({ length: 45 }, (_, i) => ({ ...notifications[0]!, id: 100 - i }))
  await daemon(page, many)
  await page.goto('/')
  await bell(page).click()
  const items = panel(page).getByRole('listitem')
  await expect(items).toHaveCount(30)
  await expect(items.first()).toContainText('<b>theme</b>')
  await expect(items.first()).toContainText('**dark mode**')
  await panel(page).getByRole('button', { name: 'Load older' }).click()
  await expect(items).toHaveCount(45)
  await expect(panel(page).getByRole('button', { name: 'Load older' })).toHaveCount(0)
})

test('says when the daemon is not reachable', async ({ page }) => {
  const state = await daemon(page)
  await page.goto('/')
  await expect(bell(page)).toHaveAccessibleName('Notifications, 3 unread')
  await bell(page).click()
  await expect(panel(page).getByRole('listitem')).toHaveCount(7)
  state.down = true
  await panel(page).getByRole('button', { name: 'Mark all as read' }).click()
  // The loaded ones stay, unread again.
  await expect(panel(page).getByText('The daemon is not reachable')).toBeVisible()
  await expect(panel(page).getByRole('listitem')).toHaveCount(7)
  await expect(bell(page)).toHaveAccessibleName('Notifications, 3 unread')
  // Nothing is loaded for this filter, so there is only the error.
  await panel(page).getByRole('radio', { name: 'Errors' }).click()
  await expect(panel(page).getByRole('alert')).toBeVisible({ timeout: 10_000 })
})
