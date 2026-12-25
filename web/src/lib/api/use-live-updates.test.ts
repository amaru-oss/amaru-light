import { environmentManager, QueryClient, QueryObserver } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { daemonUp } from './client'
import { BACKOFF_MS, liveStatus } from './live'
import { infoQuery } from './queries'
import { followDaemon } from './use-live-updates'

const defaultIsServer = environmentManager.isServer()
const view = { visible: () => true, onChange: () => () => {} }

/** Cuts the stream that is open. */
let cut: () => void
let reachable: boolean
let asked: string[]

/** The network and the daemon behind it. */
async function fetchDaemon(path: string) {
  asked.push(path)
  if (!reachable) throw new TypeError('Failed to fetch')
  if (path !== '/api/live') return Response.json({})
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new TextEncoder().encode('event: hello\nid: 1-4\ndata: {}\n\n'))
      cut = () => controller.close()
    },
  })
  return new Response(body)
}

beforeEach(() => {
  environmentManager.setIsServer(() => false)
  vi.useFakeTimers()
  vi.stubGlobal('fetch', fetchDaemon)
  reachable = true
  asked = []
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  environmentManager.setIsServer(() => defaultIsServer)
})

it('a stream that comes back tells that the daemon is up, with nothing to load', async () => {
  const client = new QueryClient()
  const stop = followDaemon(client, view)
  await vi.advanceTimersByTimeAsync(0)
  reachable = false
  cut()
  await vi.advanceTimersByTimeAsync(0)
  expect(daemonUp.get()).toBe(false)
  reachable = true
  asked = []
  await vi.advanceTimersByTimeAsync(BACKOFF_MS[0]!)
  expect(daemonUp.get()).toBe(true)
  expect(asked).toEqual(['/api/live'])
  stop()
})

it('after a short break what failed loads again', async () => {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  })
  const stop = followDaemon(client, view)
  const loaded = new QueryObserver(client, { queryKey: ['loaded'], queryFn: () => 1 })
  const stops = [loaded.subscribe(() => {})]
  await vi.advanceTimersByTimeAsync(0)
  expect(liveStatus.get()).toBe('live')

  reachable = false
  cut()
  const info = new QueryObserver(client, infoQuery)
  stops.push(info.subscribe(() => {}))
  await vi.advanceTimersByTimeAsync(0)
  expect(daemonUp.get()).toBe(false)
  expect(info.getCurrentResult().status).toBe('error')

  reachable = true
  asked = []
  await vi.advanceTimersByTimeAsync(BACKOFF_MS[0]!)
  expect(liveStatus.get()).toBe('live')
  expect(daemonUp.get()).toBe(true)
  expect(info.getCurrentResult().status).toBe('success')
  expect(asked).toEqual(['/api/live', '/api/info'])
  for (const unsubscribe of stops) unsubscribe()
  stop()
  client.clear()
})
