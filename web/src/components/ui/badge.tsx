import { cva, type VariantProps } from 'class-variance-authority'
import type { ComponentProps } from 'react'
import { cn } from '@/lib/utils'

// Website badges: neutral, highlight, and status badges that always pair
// a symbol with the color.
export const badgeVariants = cva(
  'inline-flex items-center gap-1 rounded-sm px-2 py-0.5 text-label whitespace-nowrap [&_svg]:size-3 [&_svg]:shrink-0',
  {
    variants: {
      tone: {
        neutral: 'bg-secondary text-secondary-foreground',
        highlight: 'bg-accent text-accent-foreground',
        info: 'border border-info/40 bg-info/10 text-info',
        primary: 'border border-primary/40 bg-primary/10 text-primary',
        success: 'border border-success/40 bg-success/10 text-success',
        warning: 'border border-warning/40 bg-warning/10 text-warning',
        destructive: 'border border-destructive/40 bg-destructive/10 text-destructive',
        muted: 'border border-border text-muted-foreground',
      },
    },
    defaultVariants: { tone: 'neutral' },
  },
)

export function Badge({
  className,
  tone,
  ...props
}: ComponentProps<'span'> & VariantProps<typeof badgeVariants>) {
  return <span data-slot="badge" className={cn(badgeVariants({ tone }), className)} {...props} />
}
