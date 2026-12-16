import { describe, expect, it } from 'vitest'
import { emptyEndpoint, endpointForm, endpointOf, modelExample } from './endpoint'

const form = {
  url: ' https://llm.example.com/v1 ',
  keyEnv: ' LLM_API_KEY ',
  models: 'qwen3-coder\n\n llama-4 \n',
  provider: '',
}

const error = (change: Partial<typeof form>) => endpointOf({ ...form, ...change }).error

describe('endpointOf', () => {
  it('is none when the URL is blank', () => {
    expect(endpointOf(emptyEndpoint)).toEqual({ endpoint: null, error: null })
  })

  it('trims the fields and keeps the default provider', () => {
    expect(endpointOf(form)).toEqual({
      endpoint: {
        url: 'https://llm.example.com/v1',
        key_env: 'LLM_API_KEY',
        models: ['qwen3-coder', 'llama-4'],
        provider: 'custom',
      },
      error: null,
    })
  })

  it('sends no key for an endpoint without one', () => {
    expect(endpointOf({ ...form, keyEnv: '' }).endpoint?.key_env).toBeNull()
  })

  it('names what the daemon would refuse', () => {
    expect(error({ url: 'llm.example.com' })).toMatch(/https:\/\//)
    expect(error({ keyEnv: 'LLM-KEY' })).toMatch(/variable name/)
    expect(error({ models: ' \n' })).toMatch(/at least one model/)
    expect(error({ models: 'a b' })).toMatch(/no spaces/)
    expect(error({ provider: 'a/b' })).toMatch(/one word/)
  })
})

describe('endpointForm', () => {
  it('round-trips a stored endpoint', () => {
    const stored = { url: 'http://llm:8000/v1', key_env: null, models: ['m'], provider: 'lab' }
    const f = endpointForm(stored)
    expect(f).toEqual({ url: 'http://llm:8000/v1', keyEnv: '', models: 'm', provider: 'lab' })
    expect(endpointOf(f).endpoint).toEqual(stored)
    expect(modelExample(f)).toBe('lab/m')
  })

  it('leaves the default provider blank', () => {
    expect(endpointForm({ url: 'http://x', models: [], provider: 'custom' }).provider).toBe('')
    expect(endpointForm(null)).toEqual(emptyEndpoint)
  })
})
