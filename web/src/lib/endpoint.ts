// The self-hosted endpoint of an OpenCode runtime, as its form holds it.

import type { Endpoint } from './api/types'

/** What the endpoint fields hold; a blank URL means no endpoint. */
export interface EndpointForm {
  url: string
  keyEnv: string
  /** One model id per line. */
  models: string
  provider: string
}

/** The provider id the daemon uses when none is given. */
export const DEFAULT_PROVIDER = 'custom'

export const emptyEndpoint: EndpointForm = { url: '', keyEnv: '', models: '', provider: '' }

/** The form for a stored endpoint. */
export function endpointForm(e: Endpoint | null | undefined): EndpointForm {
  if (!e) return emptyEndpoint
  return {
    url: e.url,
    keyEnv: e.key_env ?? '',
    models: e.models.join('\n'),
    provider: e.provider && e.provider !== DEFAULT_PROVIDER ? e.provider : '',
  }
}

function modelLines(text: string): string[] {
  return text
    .split('\n')
    .map((s) => s.trim())
    .filter(Boolean)
}

/**
 * The endpoint the form describes, `null` when its URL is blank, and the
 * first problem the daemon would refuse it for.
 */
export function endpointOf(form: EndpointForm): {
  endpoint: Endpoint | null
  error: string | null
} {
  const url = form.url.trim()
  if (!url) return { endpoint: null, error: null }
  const keyEnv = form.keyEnv.trim()
  const models = modelLines(form.models)
  const provider = form.provider.trim() || DEFAULT_PROVIDER
  const endpoint: Endpoint = { url, models, provider, key_env: keyEnv || null }
  const error = !/^https?:\/\//.test(url)
    ? 'The endpoint URL starts with https:// or http://.'
    : keyEnv && !/^[A-Za-z_][A-Za-z0-9_]*$/.test(keyEnv)
      ? 'The key secret is a variable name, such as LLM_API_KEY.'
      : !models.length
        ? 'Name at least one model the endpoint serves.'
        : models.some((m) => /[\s#]/.test(m))
          ? 'A model id has no spaces or #.'
          : /[\s/#]/.test(provider)
            ? 'The provider is one word without / or #.'
            : null
  return { endpoint, error }
}

/** How a profile names the endpoint's first model, for hints. */
export function modelExample(form: EndpointForm): string {
  const model = modelLines(form.models)[0] ?? 'model-id'
  return `${form.provider.trim() || DEFAULT_PROVIDER}/${model}`
}
