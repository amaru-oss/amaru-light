import { AlertTriangle, RefreshCw, type LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import { Button } from '@/components/ui/button'
import { ApiError } from '@/lib/api/client'
import { cn } from '@/lib/utils'
import { useDocumentTitle } from '@/lib/use-document-title'
import { ChevronRight } from 'lucide-react'

export interface Crumb {
  label: string
  to?: string
}

/** The title row of a page: breadcrumbs, title, description and actions. */
export function PageHeader({
  title,
  description,
  actions,
  crumbs,
  documentTitle,
  stackActions = false,
  children,
}: {
  title: ReactNode
  description?: ReactNode
  actions?: ReactNode
  crumbs?: Crumb[]
  documentTitle?: string
  /** Put the actions under the title until the screen is very wide. */
  stackActions?: boolean
  children?: ReactNode
}) {
  useDocumentTitle(documentTitle ?? (typeof title === 'string' ? title : null))
  return (
    <header className="flex flex-col gap-3">
      {crumbs?.length ? (
        <nav aria-label="Breadcrumb">
          <ol className="flex flex-wrap items-center gap-1 text-label text-muted-foreground">
            {crumbs.map((c, i) => (
              <li key={`${c.label}-${i}`} className="flex items-center gap-1">
                {i > 0 ? <ChevronRight className="size-3" aria-hidden="true" /> : null}
                {c.to ? (
                  <Link to={c.to} className="hover:text-foreground hover:underline">
                    {c.label}
                  </Link>
                ) : (
                  <span aria-current="page" className="text-foreground">
                    {c.label}
                  </span>
                )}
              </li>
            ))}
          </ol>
        </nav>
      ) : null}
      <div
        className={cn(
          'flex flex-col gap-4',
          stackActions
            ? '2xl:flex-row 2xl:items-start 2xl:justify-between'
            : 'sm:flex-row sm:items-start sm:justify-between',
        )}
      >
        <div className="flex min-w-0 flex-col gap-1">
          <h1 className="text-heading break-words sm:text-title">{title}</h1>
          {description ? (
            <div className="max-w-prose-content text-body-sm text-muted-foreground">
              {description}
            </div>
          ) : null}
        </div>
        {actions ? (
          <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>
        ) : null}
      </div>
      {children}
    </header>
  )
}

export function EmptyState({
  icon: Icon,
  title,
  children,
  className,
}: {
  icon: LucideIcon
  title: string
  children?: ReactNode
  className?: string
}) {
  return (
    <div
      className={cn(
        'flex flex-col items-center gap-3 px-6 py-14 text-center text-muted-foreground',
        className,
      )}
    >
      <span className="flex size-11 items-center justify-center rounded-full bg-muted">
        <Icon className="size-5" aria-hidden="true" />
      </span>
      <p className="text-control text-foreground">{title}</p>
      {children ? <div className="max-w-sm text-body-sm">{children}</div> : null}
    </div>
  )
}

export function errorText(error: unknown): string {
  if (error instanceof Error) return error.message
  return String(error)
}

/** A failed request, with a way to try again. 401s go to the token screen. */
export function ErrorState({
  error,
  retry,
  className,
}: {
  error: unknown
  retry?: () => void
  className?: string
}) {
  const unreachable = error instanceof ApiError && error.unreachable
  return (
    <div
      role="alert"
      className={cn(
        'flex flex-col items-start gap-3 rounded-lg border border-l-4 border-border border-l-destructive bg-card p-4 sm:flex-row sm:items-center',
        className,
      )}
    >
      <AlertTriangle className="size-5 shrink-0 text-destructive" aria-hidden="true" />
      <div className="flex-1 text-body-sm">
        <p className="text-control text-destructive">
          {unreachable ? 'The daemon is not reachable' : 'Something went wrong'}
        </p>
        <p className="break-words text-muted-foreground">
          {unreachable
            ? 'Is `amaru serve` running? The page tries again on its own.'
            : errorText(error)}
        </p>
      </div>
      {retry ? (
        <Button size="sm" onClick={retry}>
          <RefreshCw />
          Try again
        </Button>
      ) : null}
    </div>
  )
}

/** A short note on the page, as the website's callouts. */
export function Callout({
  tone = 'info',
  icon: Icon,
  title,
  children,
  className,
}: {
  tone?: 'info' | 'warning' | 'destructive' | 'success'
  icon?: LucideIcon
  title?: ReactNode
  children?: ReactNode
  className?: string
}) {
  const border = {
    info: 'border-l-info',
    warning: 'border-l-warning',
    destructive: 'border-l-destructive',
    success: 'border-l-success',
  }[tone]
  const text = {
    info: 'text-info',
    warning: 'text-warning',
    destructive: 'text-destructive',
    success: 'text-success',
  }[tone]
  return (
    <div
      className={cn(
        'flex gap-3 rounded-md border border-l-4 border-border bg-card p-3 text-body-sm',
        border,
        className,
      )}
    >
      {Icon ? <Icon className={cn('mt-0.5 size-4 shrink-0', text)} aria-hidden="true" /> : null}
      <div className="min-w-0 flex-1">
        {title ? <strong className={cn('text-control', text)}>{title}</strong> : null}
        {children ? <div className={cn(title && 'mt-0.5')}>{children}</div> : null}
      </div>
    </div>
  )
}
