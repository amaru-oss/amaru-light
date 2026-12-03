import { useQuery } from '@tanstack/react-query'
import { Link, useRouterState } from '@tanstack/react-router'
import { Menu, Plus, Search } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { Kbd } from '@/components/ui/kbd'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { ClaimDialog } from '@/features/tickets/claim-dialog'
import { spanLabel } from '@/lib/settings'
import { infoQuery, ticketsQuery } from '@/lib/api/queries'
import { countGroups } from '@/lib/tickets'
import { cn } from '@/lib/utils'
import { CommandPalette } from './command-palette'
import { ConnectionIndicator } from './connection'
import { NAV } from './nav'
import { ShellContext } from './shell-context'
import { ThemeToggle } from './theme-toggle'

function Brand() {
  return (
    <Link to="/" className="flex items-center gap-2.5 rounded-md px-2 py-1.5">
      <img src="/amaru-light-logo.png" alt="" className="size-8" width={32} height={32} />
      <span className="flex flex-col leading-tight">
        <span className="text-control">Amaru Light</span>
        <span className="text-caption text-muted-foreground">Issues to pull requests</span>
      </span>
    </Link>
  )
}

function NavLinks({ onNavigate }: { onNavigate?: () => void }) {
  const { data: tickets } = useQuery(ticketsQuery)
  const { data: info } = useQuery(infoQuery)
  const blocked = tickets ? countGroups(tickets, info?.states).blocked : 0
  const waiting = info?.projects.some((p) => p.waiting_for_sign_in.length) ?? false
  const marks: Partial<Record<string, ReactNode>> = {
    '/': blocked ? (
      <span
        className="ml-auto rounded-sm bg-warning/15 px-1.5 text-label text-warning"
        title={`${blocked} blocked`}
      >
        {blocked}
      </span>
    ) : null,
    '/agents': waiting ? (
      <span
        className="ml-auto size-2 rounded-full bg-destructive"
        title="An agent is not signed in"
      />
    ) : null,
  }
  return (
    <nav aria-label="Main" className="flex flex-col gap-0.5">
      {NAV.map(({ to, label, icon: Icon }) => (
        <Link
          key={to}
          to={to}
          onClick={onNavigate}
          activeOptions={{ exact: to === '/', includeSearch: false }}
          className="group flex items-center gap-3 rounded-md px-3 py-2 text-control text-sidebar-foreground/80 transition-colors duration-(--duration-fast) hover:bg-sidebar-accent hover:text-sidebar-accent-foreground data-[status=active]:bg-sidebar-accent data-[status=active]:text-sidebar-primary"
        >
          <Icon className="size-4 shrink-0" aria-hidden="true" />
          {label}
          {marks[to]}
        </Link>
      ))}
    </nav>
  )
}

function DaemonFooter() {
  const { data: info } = useQuery(infoQuery)
  if (!info) return null
  return (
    <div className="flex flex-col gap-0.5 px-3 text-caption text-muted-foreground">
      <span>Amaru Light {info.version}</span>
      <span>
        Polls every {spanLabel(info.daemon.poll_interval)} · up to {info.max_parallel}{' '}
        {info.max_parallel === 1 ? 'ticket' : 'tickets'} at once
      </span>
    </div>
  )
}

function Sidebar({ className, onNavigate }: { className?: string; onNavigate?: () => void }) {
  return (
    <div className={cn('flex h-full flex-col gap-6 px-3 py-4', className)}>
      <Brand />
      <NavLinks onNavigate={onNavigate} />
      <div className="mt-auto">
        <DaemonFooter />
      </div>
    </div>
  )
}

/** Sidebar, top bar and page area, with the palette and the claim dialog. */
export function AppShell({ children }: { children: ReactNode }) {
  const [palette, setPalette] = useState(false)
  const [claim, setClaim] = useState(false)

  // The navigation sheet belongs to the page it was opened on: any change
  // of page closes it.
  const href = useRouterState({ select: (s) => s.location.href })
  const [menuOn, setMenuOn] = useState<string | null>(null)
  const menu = menuOn === href
  const setMenu = (open: boolean) => setMenuOn(open ? href : null)

  const openPalette = useCallback(() => setPalette(true), [])
  const openClaim = useCallback(() => setClaim(true), [])
  const actions = useMemo(() => ({ openPalette, openClaim }), [openPalette, openClaim])

  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setPalette((open) => !open)
      }
    }
    window.addEventListener('keydown', keys)
    return () => window.removeEventListener('keydown', keys)
  }, [])

  return (
    <ShellContext value={actions}>
      <a
        href="#main"
        className="sr-only z-50 rounded-md bg-primary px-3 py-2 text-primary-foreground focus:not-sr-only focus:fixed focus:top-2 focus:left-2"
        onClick={(e) => {
          e.preventDefault()
          document.getElementById('main')?.focus()
        }}
      >
        Skip to content
      </a>
      <div className="flex min-h-dvh">
        <aside className="sticky top-0 hidden h-dvh w-64 shrink-0 border-r border-sidebar-border bg-sidebar lg:block">
          <Sidebar />
        </aside>
        <Sheet open={menu} onOpenChange={setMenu}>
          <SheetContent>
            <SheetTitle className="sr-only">Navigation</SheetTitle>
            <SheetDescription className="sr-only">Pages of Amaru Light</SheetDescription>
            <Sidebar onNavigate={() => setMenu(false)} />
          </SheetContent>
        </Sheet>
        <div className="flex min-w-0 flex-1 flex-col">
          <header className="sticky top-0 z-30 flex h-14 items-center gap-2 border-b border-border bg-background/85 px-(--layout-gutter) backdrop-blur supports-[backdrop-filter]:bg-background/70">
            <Button
              variant="ghost"
              size="icon"
              className="lg:hidden"
              aria-label="Open navigation"
              onClick={() => setMenu(true)}
            >
              <Menu />
            </Button>
            <Link to="/" className="flex items-center gap-2 lg:hidden" aria-label="Amaru Light">
              <img src="/amaru-light-logo.png" alt="" className="size-7" width={28} height={28} />
            </Link>
            <button
              type="button"
              onClick={openPalette}
              className="flex h-9 min-w-0 flex-1 items-center gap-2 rounded-md border border-border bg-card px-3 text-body-sm text-muted-foreground transition-colors duration-(--duration-fast) hover:border-input sm:max-w-sm"
            >
              <Search className="size-4 shrink-0" aria-hidden="true" />
              <span className="truncate">Search tickets and pages…</span>
              <span className="ml-auto hidden items-center gap-0.5 sm:flex">
                <Kbd>Ctrl</Kbd>
                <Kbd>K</Kbd>
              </span>
            </button>
            <div className="ml-auto flex items-center gap-1">
              <ConnectionIndicator className="mr-2" />
              <Button
                variant="primary"
                size="sm"
                onClick={openClaim}
                className="hidden sm:inline-flex"
              >
                <Plus />
                Claim issue
              </Button>
              <Button
                variant="primary"
                size="icon-sm"
                onClick={openClaim}
                className="sm:hidden"
                aria-label="Claim issue"
              >
                <Plus />
              </Button>
              <ThemeToggle />
            </div>
          </header>
          <main
            id="main"
            tabIndex={-1}
            className="mx-auto flex w-full max-w-content flex-1 flex-col gap-6 px-(--layout-gutter) py-8 outline-none"
          >
            {children}
          </main>
        </div>
      </div>
      <CommandPalette open={palette} onOpenChange={setPalette} />
      <ClaimDialog open={claim} onOpenChange={setClaim} />
    </ShellContext>
  )
}
