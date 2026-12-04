import {
  createContext,
  use,
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react'
import { KEYS, load, save } from './storage'

export type ThemeChoice = 'system' | 'light' | 'dark'
type Resolved = 'light' | 'dark'

interface ThemeState {
  choice: ThemeChoice
  resolved: Resolved
  setChoice: (choice: ThemeChoice) => void
}

const ThemeContext = createContext<ThemeState | null>(null)
const query = '(prefers-color-scheme: dark)'

function saved(): ThemeChoice {
  const value = load(KEYS.theme)
  return value === 'light' || value === 'dark' ? value : 'system'
}

function systemTheme(): Resolved {
  return window.matchMedia(query).matches ? 'dark' : 'light'
}

/** Light, dark or the system's, kept in the same storage key as the old page. */
export function ThemeProvider({ children }: { children: ReactNode }) {
  const [choice, setChoiceState] = useState<ThemeChoice>(saved)
  const [system, setSystem] = useState<Resolved>(systemTheme)

  useEffect(() => {
    const media = window.matchMedia(query)
    const change = () => setSystem(media.matches ? 'dark' : 'light')
    media.addEventListener('change', change)
    return () => media.removeEventListener('change', change)
  }, [])

  const resolved = choice === 'system' ? system : choice

  useEffect(() => {
    const root = document.documentElement
    root.classList.remove('light', 'dark')
    root.classList.add(resolved)
  }, [resolved])

  const setChoice = useCallback((next: ThemeChoice) => {
    setChoiceState(next)
    save(KEYS.theme, next === 'system' ? null : next)
  }, [])

  const value = useMemo(() => ({ choice, resolved, setChoice }), [choice, resolved, setChoice])
  return <ThemeContext value={value}>{children}</ThemeContext>
}

export function useTheme(): ThemeState {
  const state = use(ThemeContext)
  if (!state) throw new Error('useTheme outside ThemeProvider')
  return state
}
