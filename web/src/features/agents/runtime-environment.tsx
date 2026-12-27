import { Check, ChevronRight, LoaderCircle, Trash2 } from 'lucide-react'
import { useId, useState } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Textarea } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { useSaveRuntime } from '@/lib/api/config-queries'
import type { Runtime, RuntimeSpec } from '@/lib/api/types'
import { envOf } from '@/lib/setup'

/** A runtime's environment variables: their names, and a way to set and remove
 *  them. The daemon never sends a value, so a change names only its variables. */
export function RuntimeEnvironment({ runtime: r }: { runtime: Runtime }) {
  const id = useId()
  const save = useSaveRuntime(r.name)
  const [draft, setDraft] = useState<string | null>(null)
  const names = r.config.env_names
  const { env, error } = envOf(draft ?? '')
  const change = (what: NonNullable<RuntimeSpec['env']>, done: string, after?: () => void) =>
    save.mutate(
      { driver: r.driver, env: what },
      {
        onSuccess: () => {
          toast.success(done, 'The next turn uses the change.')
          after?.()
        },
        onError: (e) => toast.error(`Could not save ${r.name}`, errorText(e)),
      },
    )
  return (
    <details className="group flex flex-col gap-3" open={names.length > 0 || draft !== null}>
      <summary className="flex cursor-pointer list-none items-center gap-1.5 text-control">
        <ChevronRight className="size-3.5 transition-transform group-open:rotate-90" />
        Environment
      </summary>
      <div className="mt-3 flex flex-col gap-3">
        {names.length ? (
          <ul className="flex flex-col divide-y divide-border">
            {names.map((name) => (
              <li key={name} className="flex items-center gap-2 py-1.5">
                <code className="min-w-0 flex-1 text-code break-all">{name}</code>
                <Confirm
                  title={`Remove ${name} from ${r.name}?`}
                  description="Its value is not shown anywhere, so it cannot be brought back from here."
                  confirm="Remove"
                  destructive
                  onConfirm={() => change({ [name]: null }, `Removed ${name} from ${r.name}`)}
                  trigger={
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      disabled={save.isPending}
                      aria-label={`Remove ${name}`}
                    >
                      <Trash2 />
                    </Button>
                  }
                />
              </li>
            ))}
          </ul>
        ) : null}
        <label htmlFor={id} className="text-control">
          Set variables
        </label>
        <Textarea
          id={id}
          rows={2}
          className="font-mono"
          value={draft ?? ''}
          placeholder="NAME=value"
          aria-describedby={`${id}-hint`}
          aria-invalid={error !== null}
          onChange={(e) => setDraft(e.target.value)}
        />
        <div className="flex flex-wrap items-center gap-2">
          <div id={`${id}-hint`} className="flex-1 text-label font-normal">
            <p className="text-muted-foreground">
              One per line. A name that exists gets the new value, and the others stay. Put keys in
              Secrets, not here.
            </p>
            <p className="text-destructive" role="alert">
              {error}
            </p>
          </div>
          {draft !== null ? (
            <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
              Discard
            </Button>
          ) : null}
          <Button
            size="sm"
            variant="primary"
            disabled={!Object.keys(env).length || error !== null || save.isPending}
            onClick={() => change(env, `Saved the variables of ${r.name}`, () => setDraft(null))}
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
            Save variables
          </Button>
        </div>
      </div>
    </details>
  )
}
