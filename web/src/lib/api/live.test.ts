import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { Notice } from './notices'

const openStream = vi.fn()
const checkDaemon = vi.fn()
vi.mock('./client', () => ({
  daemonUp: { set: () => {} },
  openStream: (...args: unknown[]) => openStream(...args),
  checkDaemon: () => checkDaemon(),
  api: {},
  ApiError: class extends Error {},
}))

// Import after the mock is in place.
const { BACKOFF_MS, eventParser, followNotices, liveStatus, POLL_MS } = await import('./live')

/** A connection the test writes to; `openStream` answers with the next one. */
class Stream {
  signal: AbortSignal | undefined
  last: string | undefined
  #controller!: ReadableStreamDefaultController<Uint8Array>
  #body = new ReadableStream<Uint8Array>({ start: (c) => void (this.#controller = c) })

  accept(last: string | undefined, signal: AbortSignal) {
    this.last = last
    this.signal = signal
    signal.addEventListener('abort', () => this.#controller.error(new Error('aborted')))
    return this.#body.getReader()
  }
  async send(text: string) {
    this.#controller.enqueue(new TextEncoder().encode(text))
    await vi.advanceTimersByTimeAsync(0)
  }
  hello = (id: string) => this.send(`event: hello\nid: ${id}\ndata: {}\n\n`)
  notice = (id: string, notice: Notice) =>
    this.send(`id: ${id}\ndata: ${JSON.stringify(notice)}\n\n`)
  async end() {
    this.#controller.close()
    await vi.advanceTimersByTimeAsync(0)
  }
}

let visible: boolean
let look: () => void
const view = {
  visible: () => visible,
  onChange: (listener: () => void) => {
    look = listener
    return () => {}
  },
}
const show = async (now: boolean) => {
  visible = now
  look()
  await vi.advanceTimersByTimeAsync(0)
}

let got: Notice[]
const poll = vi.fn()
let stop: () => void

/** Start following; each stream answers one connection, the rest fail. */
async function follow(...streams: Stream[]) {
  openStream.mockRejectedValue(new Error('refused'))
  for (const stream of streams) {
    openStream.mockImplementationOnce(async (_path, last, signal) => stream.accept(last, signal))
  }
  stop = followNotices((notice) => got.push(notice), poll, view)
  await vi.advanceTimersByTimeAsync(0)
}

beforeEach(() => {
  vi.useFakeTimers()
  visible = true
  got = []
  poll.mockReset()
  openStream.mockReset()
  checkDaemon.mockReset()
})

afterEach(() => {
  stop()
  vi.useRealTimers()
})

it('reads events however the text is cut', () => {
  stop = () => {}
  const parse = eventParser()
  expect(parse('event: hello\nid: 1-0\nda')).toEqual([])
  expect(parse('ta: {}\n\n:\n\nid: 1-1\ndata: {"kind":')).toEqual([
    { event: 'hello', id: '1-0', data: '{}' },
  ])
  expect(parse('"resync"}\n\n')).toEqual([
    { event: 'message', id: '1-1', data: '{"kind":"resync"}' },
  ])
})

it('is live after the greeting, and does not poll', async () => {
  const stream = new Stream()
  await follow(stream)
  expect(liveStatus.get()).toBe('connecting')
  await stream.hello('1-4')
  expect(liveStatus.get()).toBe('live')
  await stream.notice('1-5', { kind: 'ticket', id: 4 })
  expect(got).toEqual([{ kind: 'ticket', id: 4 }])
  for (let i = 0; i < 10; i += 1) {
    await vi.advanceTimersByTimeAsync(30_000)
    await stream.send(':\n\n')
  }
  expect(liveStatus.get()).toBe('live')
  expect(poll).not.toHaveBeenCalled()
  expect(openStream).toHaveBeenCalledTimes(1)
})

it('polls while refused, and tries again less and less often', async () => {
  await follow()
  expect(liveStatus.get()).toBe('polling')
  for (const [i, wait] of [...BACKOFF_MS, 30_000].entries()) {
    expect(openStream).toHaveBeenCalledTimes(i + 1)
    await vi.advanceTimersByTimeAsync(wait - 1)
    expect(openStream).toHaveBeenCalledTimes(i + 1)
    await vi.advanceTimersByTimeAsync(1)
  }
  const waited = [...BACKOFF_MS, 30_000].reduce((a, b) => a + b)
  expect(poll).toHaveBeenCalledTimes(Math.floor(waited / POLL_MS))
})

it('goes on after the last notice when the connection breaks', async () => {
  const [first, second] = [new Stream(), new Stream()]
  await follow(first, second)
  await first.hello('1-4')
  await first.notice('1-5', { kind: 'worktrees' })
  await first.end()
  expect(liveStatus.get()).toBe('polling')
  expect(checkDaemon).toHaveBeenCalledTimes(1)
  await vi.advanceTimersByTimeAsync(BACKOFF_MS[0]!)
  expect(second.last).toBe('1-5')
  // Long after the load, but the daemon knows what was missed.
  await second.hello('1-5')
  expect(liveStatus.get()).toBe('live')
  expect(got).toEqual([{ kind: 'worktrees' }])
  await vi.advanceTimersByTimeAsync(POLL_MS)
  expect(poll).not.toHaveBeenCalled()
})

it('reads everything again when the first connection comes late', async () => {
  const stream = new Stream()
  openStream.mockRejectedValueOnce(new Error('refused'))
  openStream.mockRejectedValueOnce(new Error('refused'))
  openStream.mockRejectedValueOnce(new Error('refused'))
  openStream.mockRejectedValueOnce(new Error('refused'))
  await follow(stream)
  await vi.advanceTimersByTimeAsync(18_000)
  expect(stream.signal).toBeDefined()
  await stream.hello('1-4')
  expect(got).toEqual([{ kind: 'resync' }])
})

it('gives up on a stream held back or gone silent', async () => {
  const [held, silent] = [new Stream(), new Stream()]
  await follow(held, silent)
  await vi.advanceTimersByTimeAsync(5_000)
  expect(held.signal?.aborted).toBe(true)
  expect(liveStatus.get()).toBe('polling')
  await vi.advanceTimersByTimeAsync(BACKOFF_MS[0]!)
  await silent.hello('1-4')
  expect(liveStatus.get()).toBe('live')
  await vi.advanceTimersByTimeAsync(65_000)
  expect(silent.signal?.aborted).toBe(true)
  expect(liveStatus.get()).toBe('polling')
})

it('holds a connection only while the page is in view', async () => {
  const [first, second] = [new Stream(), new Stream()]
  await follow(first, second)
  await first.hello('1-4')
  await show(false)
  expect(first.signal?.aborted).toBe(true)
  await vi.advanceTimersByTimeAsync(300_000)
  expect(openStream).toHaveBeenCalledTimes(1)
  expect(poll).not.toHaveBeenCalled()
  await show(true)
  expect(second.last).toBe('1-4')
  expect(liveStatus.get()).toBe('live')
})

it('a page without a stream polls at once when it comes back into view', async () => {
  await follow()
  await show(false)
  await vi.advanceTimersByTimeAsync(300_000)
  expect(poll).not.toHaveBeenCalled()
  await show(true)
  expect(poll).toHaveBeenCalledTimes(1)
})
