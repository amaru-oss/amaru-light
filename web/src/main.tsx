import '@/styles/index.css'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createHashHistory, createRouter, RouterProvider } from '@tanstack/react-router'
import { setNonce } from 'get-nonce'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Toaster } from '@/components/ui/toast'
import { ApiError, setToken } from '@/lib/api/client'
import { takeLinkToken } from '@/lib/link-token'
import { ThemeProvider } from '@/lib/theme'
import { routeTree } from './routeTree.gen'

// The daemon's content security policy allows <style> elements only with
// the nonce it put in the page; the dialogs' scroll lock adds one.
const nonce = document.querySelector<HTMLMetaElement>('meta[name="csp-nonce"]')?.content
if (nonce && !nonce.startsWith('__')) setNonce(nonce)

// A link such as #/tickets/7?token=... signs in. Before the router reads it.
takeLinkToken(setToken)
// In a tab that has the page already, such a link changes only the hash. Load
// the page again: that clears the sign-in screen and what the old token got.
window.addEventListener('hashchange', () =>
  takeLinkToken((token) => {
    setToken(token)
    window.location.reload()
  }),
)

// After the daemon is upgraded, an open page asks for code files the new
// build no longer has: load the page again to get the new ones.
window.addEventListener('vite:preloadError', (event) => {
  event.preventDefault()
  window.location.reload()
})

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      // A refused token or a missing ticket does not get better by asking again.
      retry: (count, error) =>
        !(error instanceof ApiError && (error.status === 401 || error.status === 404)) && count < 2,
      // The daemon's notices say what to load again, also what changed while
      // the page was out of view (`useLiveUpdates`).
      refetchOnWindowFocus: false,
      staleTime: 30_000,
    },
  },
})

// Hash URLs (#/tickets/7) as the old page had, so saved links still work.
const router = createRouter({
  routeTree,
  history: createHashHistory(),
  defaultPreload: 'intent',
  scrollRestoration: true,
  context: {},
})

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}

const root = document.getElementById('root')
if (root) {
  createRoot(root).render(
    <StrictMode>
      <ThemeProvider>
        <QueryClientProvider client={queryClient}>
          <TooltipProvider delayDuration={300}>
            <RouterProvider router={router} />
            <Toaster />
          </TooltipProvider>
        </QueryClientProvider>
      </ThemeProvider>
    </StrictMode>,
  )
}
