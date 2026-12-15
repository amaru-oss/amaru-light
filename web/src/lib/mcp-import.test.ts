import { describe, expect, it } from 'vitest'
import {
  looksLikeCredential,
  moveTargetName,
  parseImport,
  secretName,
  splitCommand,
} from './mcp-import'

function one(input: string) {
  const result = parseImport(input)
  if (!result.ok) throw new Error(result.error)
  expect(result.servers).toHaveLength(1)
  return result.servers[0]!
}

describe('splitCommand', () => {
  it('keeps quoted words together', () => {
    expect(splitCommand(`npx -y "@scope/pkg" --dir 'a b' c\\ d`)).toEqual([
      'npx',
      '-y',
      '@scope/pkg',
      '--dir',
      'a b',
      'c d',
    ])
  })

  it('refuses an open quote', () => {
    expect(() => splitCommand('npx "x')).toThrow(/quote/)
  })
})

describe('parseImport', () => {
  it('reads an npx line', () => {
    const s = one('npx -y @playwright/mcp@latest')
    expect(s).toMatchObject({
      name: 'Playwright',
      transport: 'stdio',
      command: 'npx',
      args: ['-y', '@playwright/mcp@latest'],
    })
  })

  it('reads a uvx line and leading variables', () => {
    const s = one('$ API_KEY=abc uvx mcp-server-fetch --ignore-robots-txt')
    expect(s.name).toBe('Fetch')
    expect(s.command).toBe('uvx')
    expect(s.env).toEqual({ API_KEY: 'abc' })
  })

  it('reads docker run with its variables', () => {
    const s = one(
      'docker run -i --rm -e GITHUB_PERSONAL_ACCESS_TOKEN=ghp_x ghcr.io/github/github-mcp-server',
    )
    expect(s.name).toBe('Github')
    expect(s.args).toContain('GITHUB_PERSONAL_ACCESS_TOKEN')
    expect(s.args.join(' ')).not.toContain('ghp_x')
    expect(s.env).toEqual({ GITHUB_PERSONAL_ACCESS_TOKEN: 'ghp_x' })
  })

  it('reads a URL as an http server', () => {
    expect(one('https://mcp.context7.com/mcp')).toMatchObject({
      name: 'Context7',
      transport: 'http',
      url: 'https://mcp.context7.com/mcp',
    })
  })

  it('reads several servers from mcpServers JSON', () => {
    const result = parseImport(
      JSON.stringify({
        mcpServers: {
          context7: {
            type: 'http',
            url: 'https://mcp.context7.com/mcp',
            headers: { CONTEXT7_API_KEY: 'k' },
          },
          fetch: { command: 'uvx', args: ['mcp-server-fetch'] },
        },
      }),
    )
    expect(result.ok && result.servers.map((s) => [s.name, s.transport])).toEqual([
      ['context7', 'http'],
      ['fetch', 'stdio'],
    ])
  })

  it('turns VS Code inputs into secret references', () => {
    const s = one(
      JSON.stringify({
        servers: {
          gh: { url: 'https://x.test/mcp', headers: { Authorization: 'Bearer ${input:gh-token}' } },
        },
      }),
    )
    expect(s.headers).toEqual({ Authorization: 'Bearer ${GH_TOKEN}' })
  })

  it('explains what it cannot read', () => {
    expect(parseImport('')).toMatchObject({ ok: false })
    expect(parseImport('{"mcpServers": {"x": {}}}')).toMatchObject({
      ok: false,
      error: expect.stringContaining('neither a command nor a url'),
    })
    expect(parseImport('{ not json')).toMatchObject({ ok: false })
    expect(parseImport('npx a\nnpx b')).toMatchObject({ ok: false })
  })
})

describe('credentials', () => {
  it('spots plain credentials, not references', () => {
    expect(looksLikeCredential('GITHUB_TOKEN', 'ghp_x')).toBe(true)
    expect(looksLikeCredential('X-Api-Key', 'abc')).toBe(true)
    expect(looksLikeCredential('GITHUB_TOKEN', '${GH_TOKEN}')).toBe(false)
    expect(looksLikeCredential('LOG_LEVEL', 'debug')).toBe(false)
  })

  it('names the secret after the variable or header', () => {
    expect(secretName('X-Api-Key')).toBe('X_API_KEY')
    expect(secretName('gh-token')).toBe('GH_TOKEN')
  })

  it('moves a credential to a secret named after the server and the field', () => {
    expect(moveTargetName('Widgets search', 'API_KEY')).toBe('WIDGETS_SEARCH_API_KEY')
    // Two servers reading API_KEY never share a secret, nor take GH_TOKEN.
    expect(moveTargetName('Docs', 'API_KEY')).not.toBe(moveTargetName('Widgets', 'API_KEY'))
    expect(moveTargetName('GitHub', 'GH_TOKEN')).toBe('GITHUB_GH_TOKEN')
    expect(moveTargetName('  ', 'X-Api-Key')).toBe('X_API_KEY')
  })
})
