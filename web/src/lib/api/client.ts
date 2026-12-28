import { KEYS, load, save } from '@/lib/storage'
import { store } from '@/lib/store'

/** An error the daemon answered with, or a failed connection (status 0). */
export class ApiError extends Error {
  readonly status: number

  constructor(status: number, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
  }

  get unauthorized(): boolean {
    return this.status === 401
  }

  get unreachable(): boolean {
    return this.status === 0
  }
}

type Listener = () => void
const authListeners = new Set<Listener>()

/** Whether the daemon answered the last request; not known before the first. */
export const daemonUp = store<boolean | undefined>(undefined)

/** Called when the daemon asks for a token. */
export function onUnauthorized(listener: Listener): () => void {
  authListeners.add(listener)
  return () => authListeners.delete(listener)
}

export function token(): string | null {
  return load(KEYS.token)
}

export function setToken(value: string | null): void {
  save(KEYS.token, value && value.trim() ? value.trim() : null)
}

type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'

/** Send a request with the saved token. */
async function send(path: string, init: RequestInit & { headers: Record<string, string> }) {
  const saved = token()
  if (saved) init.headers.Authorization = `Bearer ${saved}`
  const response = await fetch(path, init)
  if (response.status === 401) {
    for (const listener of authListeners) listener()
    throw new ApiError(401, 'A valid token is required.')
  }
  return response
}

/** Find out whether the daemon answers, for `daemonUp`: a stream that breaks
 *  does not tell, as something between may refuse only the stream. */
export async function checkDaemon(): Promise<void> {
  await api.get('/api/health').catch(() => undefined)
}

/** Open an event stream after the event `last`. It is read with `fetch`
 *  because an `EventSource` cannot send the token, except in the address. */
export async function openStream(path: string, last: string | undefined, signal: AbortSignal) {
  const headers: Record<string, string> = { Accept: 'text/event-stream' }
  if (last !== undefined) headers['Last-Event-ID'] = last
  const response = await send(path, { headers, signal, cache: 'no-store' })
  if (!response.ok || !response.body) {
    throw new ApiError(response.status, `HTTP ${response.status}`)
  }
  return response.body.getReader()
}

/** The answer to a request to the API; an error unless it succeeded. */
async function answerTo(
  method: Method,
  path: string,
  body?: unknown,
  signal?: AbortSignal,
): Promise<Response> {
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (method !== 'GET') {
    headers['Content-Type'] = body instanceof Blob ? 'application/octet-stream' : 'application/json'
    // The daemon refuses changes without it (see src/web/mod.rs).
    headers['X-Amaru-Action'] = '1'
  }
  let response: Response
  try {
    response = await send(
      path,
      method === 'GET'
        ? { method, headers, signal }
        : {
            method,
            headers,
            signal,
            body: body instanceof Blob ? body : JSON.stringify(body ?? {}),
          },
    )
  } catch (error) {
    // Cancelled by the caller: the daemon did not go away.
    if (signal?.aborted) throw error
    // Refused for the token, so it answers.
    daemonUp.set(error instanceof ApiError)
    if (error instanceof ApiError) throw error
    throw new ApiError(0, 'The daemon is not reachable.')
  }
  daemonUp.set(true)
  if (!response.ok) {
    const data: unknown = await response.json().catch(() => null)
    const message =
      data && typeof data === 'object' && 'error' in data && typeof data.error === 'string'
        ? data.error
        : `HTTP ${response.status}`
    throw new ApiError(response.status, message)
  }
  return response
}

async function request<T>(
  method: Method,
  path: string,
  body?: unknown,
  signal?: AbortSignal,
): Promise<T> {
  const response = await answerTo(method, path, body, signal)
  return (await response.json().catch(() => null)) as T
}

export const api = {
  get: <T>(path: string, signal?: AbortSignal) => request<T>('GET', path, undefined, signal),
  /** An answer that is not JSON. */
  text: async (path: string) => (await answerTo('GET', path)).text(),
  post: <T>(path: string, body?: unknown) => request<T>('POST', path, body),
  /** Send a file as it is. */
  upload: <T>(path: string, file: File) => request<T>('POST', path, file),
  put: <T>(path: string, body?: unknown) => request<T>('PUT', path, body),
  patch: <T>(path: string, body?: unknown) => request<T>('PATCH', path, body),
  delete: <T>(path: string) => request<T>('DELETE', path),
}
