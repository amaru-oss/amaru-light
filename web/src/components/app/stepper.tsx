import { Check } from 'lucide-react'
import { Fragment } from 'react'
import { cn } from '@/lib/utils'

/** Where a wizard is: done steps checked, the current one numbered and bold. */
export function Stepper({ steps, current }: { steps: string[]; current: number }) {
  return (
    <ol aria-label="Steps" className="flex items-center gap-2">
      {steps.map((label, i) => {
        const state = i < current ? 'done' : i === current ? 'current' : 'todo'
        return (
          <Fragment key={label}>
            {i ? (
              <li
                aria-hidden="true"
                className={cn('h-px min-w-4 flex-1', i <= current ? 'bg-primary' : 'bg-border')}
              />
            ) : null}
            <li
              className="flex shrink-0 items-center gap-2"
              aria-current={state === 'current' ? 'step' : undefined}
            >
              <span
                className={cn(
                  'flex size-[1.375rem] items-center justify-center rounded-full text-caption font-semibold',
                  state === 'todo'
                    ? 'border border-border text-muted-foreground'
                    : 'bg-primary text-primary-foreground',
                )}
              >
                {state === 'done' ? <Check className="size-3.5" aria-label="done" /> : i + 1}
              </span>
              <span
                className={cn(
                  'text-body-sm',
                  state === 'current' && 'font-semibold',
                  state === 'todo' && 'text-muted-foreground',
                )}
              >
                {label}
              </span>
            </li>
          </Fragment>
        )
      })}
    </ol>
  )
}

/** A choice tile for a wizard's radio group. */
export function ChoiceTile({
  checked,
  disabled,
  title,
  hint,
  icon,
  badge,
  onSelect,
  name,
  value,
}: {
  checked: boolean
  disabled?: boolean
  title: string
  hint: string
  icon: React.ReactNode
  badge?: React.ReactNode
  onSelect: () => void
  name: string
  value: string
}) {
  return (
    <label
      className={cn(
        'flex gap-2.5 rounded-md border bg-card p-3 transition-colors',
        // The radio is visually hidden: draw the page's focus ring on the tile.
        'has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-ring',
        checked ? 'border-primary ring-1 ring-primary' : 'border-border',
        disabled ? 'cursor-not-allowed opacity-50' : 'cursor-pointer hover:bg-secondary',
      )}
    >
      <input
        type="radio"
        name={name}
        value={value}
        checked={checked}
        disabled={disabled}
        onChange={onSelect}
        className="sr-only"
      />
      <span
        className={cn(
          'mt-0.5 [&_svg]:size-[1.125rem]',
          checked ? 'text-primary' : 'text-muted-foreground',
        )}
      >
        {icon}
      </span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="flex flex-wrap items-center gap-1.5 text-control">
          {title}
          {badge}
        </span>
        <span className="text-label font-normal text-muted-foreground">{hint}</span>
      </span>
    </label>
  )
}
