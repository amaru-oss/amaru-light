/** The parts of a link that signs in, such as `#/tickets/7?token=abc`: the
 *  token, and the hash without it. The token is in the hash because a browser
 *  never sends that to a server, so it is in no log. */
export function splitToken(hash: string): { token: string | null; hash: string } {
  const at = hash.indexOf('?')
  if (at < 0) return { token: null, hash }
  const parts = hash.slice(at + 1).split('&')
  // A + is a plus and not a space: a token written by hand may have one.
  const token = new URLSearchParams(hash.slice(at).replaceAll('+', '%2B')).get('token')
  // The others stay as they are written: the router reads them.
  const others = parts.filter((part) => !part.startsWith('token='))
  const search = others.length > 0 ? `?${others.join('&')}` : ''
  return { token: token?.trim() || null, hash: hash.slice(0, at) + search }
}

/** Take the token out of the page's address and give it to `keep`. The
 *  address, and so the history and what a person copies, has it no more. */
export function takeLinkToken(keep: (token: string) => void): void {
  const { token, hash } = splitToken(window.location.hash)
  if (hash === window.location.hash) return
  const { pathname, search } = window.location
  window.history.replaceState(window.history.state, '', `${pathname}${search}${hash}`)
  if (token) keep(token)
}
