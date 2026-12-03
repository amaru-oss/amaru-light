import { useQuery } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { Plus } from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from '@/components/ui/command'
import { overlayClass } from '@/components/ui/dialog'
import { ticketsQuery } from '@/lib/api/queries'
import { useTheme } from '@/lib/theme'
import { NAV } from './nav'
import { useShell } from './shell-context'
import { StateBadge } from './state-badge'
import { THEMES } from './theme-toggle'

/** Ctrl/Cmd+K: go to a page or a ticket, claim an issue, change the theme. */
export function CommandPalette({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const navigate = useNavigate()
  const { openClaim } = useShell()
  const { setChoice } = useTheme()
  const { data: tickets } = useQuery({ ...ticketsQuery, enabled: open })

  const run = (action: () => void) => {
    onOpenChange(false)
    action()
  }

  return (
    <DialogPrimitive.Root open={open} onOpenChange={onOpenChange}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className={overlayClass} />
        <DialogPrimitive.Content
          className="fixed top-[12vh] left-1/2 z-50 w-[calc(100%-2rem)] max-w-xl -translate-x-1/2 overflow-hidden rounded-xl border border-border bg-popover shadow-lg data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-[0.98]"
          aria-describedby={undefined}
        >
          <DialogPrimitive.Title className="sr-only">Command palette</DialogPrimitive.Title>
          <Command loop>
            <CommandInput placeholder="Type a ticket, page or action…" />
            <CommandList>
              <CommandEmpty>Nothing matches.</CommandEmpty>
              <CommandGroup heading="Actions">
                <CommandItem value="claim an issue" onSelect={() => run(openClaim)}>
                  <Plus />
                  Claim an issue…
                </CommandItem>
              </CommandGroup>
              <CommandGroup heading="Pages">
                {NAV.map(({ to, label, icon: Icon, description }) => (
                  <CommandItem
                    key={to}
                    value={`page ${label}`}
                    keywords={[description]}
                    onSelect={() => run(() => void navigate({ to }))}
                  >
                    <Icon />
                    {label}
                    <span className="ml-auto truncate text-label text-muted-foreground">
                      {description}
                    </span>
                  </CommandItem>
                ))}
              </CommandGroup>
              {tickets?.length ? (
                <CommandGroup heading="Tickets">
                  {tickets.slice(0, 200).map((t) => (
                    <CommandItem
                      key={t.id}
                      value={`ticket ${t.id} ${t.reference} ${t.title}`}
                      keywords={[t.branch ?? '', t.agent ?? '', t.state]}
                      onSelect={() =>
                        run(() => void navigate({ to: '/tickets/$id', params: { id: t.id } }))
                      }
                    >
                      <span className="w-10 shrink-0 font-mono text-label text-muted-foreground">
                        {t.id}
                      </span>
                      <span className="min-w-0 flex-1 truncate">{t.title || t.reference}</span>
                      <StateBadge state={t.state} />
                    </CommandItem>
                  ))}
                </CommandGroup>
              ) : null}
              <CommandGroup heading="Theme">
                {THEMES.map(({ value, label, icon: Icon }) => (
                  <CommandItem
                    key={value}
                    value={`theme ${label}`}
                    onSelect={() => run(() => setChoice(value))}
                  >
                    <Icon />
                    {label} theme
                  </CommandItem>
                ))}
              </CommandGroup>
            </CommandList>
          </Command>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}
