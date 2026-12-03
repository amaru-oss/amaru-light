// localStorage that never throws: private windows may refuse storage, and
// the page works without it.

export function load(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

export function save(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key)
    else localStorage.setItem(key, value)
  } catch {
    // Nothing to do: the setting lasts for this page only.
  }
}

export const KEYS = {
  token: 'amaru-token',
  theme: 'amaru-theme',
} as const
