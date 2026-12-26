// The stream of change notices (`GET /api/live`, src/web/changes.rs): one
// connection while the page is in view, opened again when it breaks.

import { checkDaemon, daemonUp, openStream } from './client'
import type { Notice } from './notices'
import { store } from '@/lib/store'

/** Waits before each new attempt; the last one repeats. */
export const BACKOFF_MS = [1_000, 2_000, 5_000, 10_000, 30_000]
/** How often the page asks for everything it shows while it has no stream. */
export const POLL_MS = 30_000
/** The daemon greets at once: a proxy that holds the greeting back would
 *  hold the notices back too. */
const HELLO_MS = 5_000
/** The daemon sends something every 30 s (`KEEP_ALIVE`), even with no news. */
const SILENCE_MS = 60_000 + 5_000
/** A first connection within this gets the notices since the page loaded:
 *  the daemon repeats those of the last 15 s (`RECENT` in src/changes.rs). */
const FRESH_MS = 10_000

/** Whether notices reach the page: not known yet, yes, or no (it polls). */
export const liveStatus = store<'connecting' | 'live' | 'polling'>('connecting')

export interface StreamEvent {
  event: string
  id: string | undefined
  data: string
}

/** Splits the text of an event stream into events, however it is cut. */
export function eventParser(): (chunk: string) => StreamEvent[] {
  let text = ''
  return (chunk) => {
    text += chunk
    const blocks = text.split('\n\n')
    text = blocks.pop() ?? ''
    return blocks.flatMap((block) => {
      const field = (name: string) =>
        block
          .split('\n')
          .find((line) => line.startsWith(`${name}:`))
          ?.slice(name.length + 1)
          .trimStart()
      const data = field('data')
      // A comment keeps the stream alive and says nothing.
      if (data === undefined) return []
      return [{ event: field('event') ?? 'message', id: field('id'), data }]
    })
  }
}

/** Where the page is in view, and when that changes; `document`, or a test's. */
export interface View {
  visible: () => boolean
  onChange: (listener: () => void) => () => void
}

const pageView: View = {
  visible: () => document.visibilityState === 'visible',
  onChange: (listener) => {
    document.addEventListener('visibilitychange', listener)
    return () => document.removeEventListener('visibilitychange', listener)
  },
}

/**
 * Follow the notices until the returned function is called. `onNotice` gets
 * each one, and `poll` runs every {@link POLL_MS} while there is no stream.
 *
 * Only a page in view holds a connection: over HTTP/1.1 a browser opens about
 * 6 per host for all its tabs, and streams of tabs in the background would
 * leave none for the other requests. Back in view, it asks for what it missed.
 */
export function followNotices(
  onNotice: (notice: Notice) => void,
  poll: () => void,
  view: View = pageView,
): () => void {
  const started = Date.now()
  let last: string | undefined
  let failures = 0
  let open: AbortController | undefined
  let retry: ReturnType<typeof setTimeout> | undefined
  let polling: ReturnType<typeof setInterval> | undefined

  const stopPolling = () => {
    clearInterval(polling)
    polling = undefined
  }

  const greeted = (id: string | undefined) => {
    failures = 0
    stopPolling()
    liveStatus.set('live')
    // Too long since the page loaded its data to know what changed since.
    if (last === undefined && Date.now() - started > FRESH_MS) onNotice({ kind: 'resync' })
    last ??= id
  }

  const read = async (abort: AbortController) => {
    let timer = setTimeout(() => abort.abort(), HELLO_MS)
    try {
      const reader = await openStream('/api/live', last, abort.signal)
      const decoder = new TextDecoder()
      const parse = eventParser()
      let live = false
      for (;;) {
        const { done, value } = await reader.read()
        if (done || abort.signal.aborted) return
        // No other request may follow to say so: a live page does not poll.
        daemonUp.set(true)
        for (const event of parse(decoder.decode(value, { stream: true }))) {
          if (event.event === 'hello') {
            live = true
            greeted(event.id)
          } else {
            last = event.id ?? last
            onNotice(JSON.parse(event.data) as Notice)
          }
        }
        if (live) {
          clearTimeout(timer)
          timer = setTimeout(() => abort.abort(), SILENCE_MS)
        }
      }
    } finally {
      clearTimeout(timer)
    }
  }

  const connect = async () => {
    const abort = new AbortController()
    open = abort
    // Refused, unreachable, cut or silent: all are tried again the same way.
    await read(abort).catch(() => undefined)
    abort.abort()
    if (open !== abort) return
    open = undefined
    liveStatus.set('polling')
    void checkDaemon()
    polling ??= setInterval(poll, POLL_MS)
    retry = setTimeout(() => void connect(), BACKOFF_MS[Math.min(failures, BACKOFF_MS.length - 1)])
    failures += 1
  }

  const close = () => {
    const abort = open
    open = undefined
    abort?.abort()
    clearTimeout(retry)
    stopPolling()
  }

  const follow = () => {
    close()
    if (!view.visible()) return
    if (liveStatus.get() === 'polling') {
      // Nothing was asked for while the page was out of view.
      poll()
      polling = setInterval(poll, POLL_MS)
    }
    void connect()
  }

  const unfollow = view.onChange(follow)
  follow()
  return () => {
    unfollow()
    close()
    liveStatus.set('connecting')
  }
}
