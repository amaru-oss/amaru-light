import { Check, ChevronRight, LoaderCircle } from 'lucide-react'
import { useId, useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { Textarea } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { useSaveRuntime } from '@/lib/api/config-queries'
import type { Runtime } from '@/lib/api/types'
import { stepLine, stepsOf } from '@/lib/setup'

/** The steps that prepare a runtime's CLI, such as installing a plugin. */
export function RuntimeSetup({ runtime: r }: { runtime: Runtime }) {
  const id = useId()
  const save = useSaveRuntime(r.name)
  const saved = r.config.setup.map(stepLine).join('\n')
  const [draft, setDraft] = useState<string | null>(null)
  const text = draft ?? saved
  const { steps, error } = stepsOf(text)
  const changed = JSON.stringify(steps) !== JSON.stringify(r.config.setup)
  const submit = () =>
    save.mutate(
      { driver: r.driver, setup: steps },
      {
        onSuccess: () => {
          toast.success(`Saved the setup steps of ${r.name}`, 'They run now.')
          setDraft(null)
        },
        onError: (e) => toast.error(`Could not save ${r.name}`, errorText(e)),
      },
    )
  return (
    <details className="group flex flex-col gap-3" open={saved !== '' || draft !== null}>
      <summary className="flex cursor-pointer list-none items-center gap-1.5 text-control">
        <ChevronRight className="size-3.5 transition-transform group-open:rotate-90" />
        Setup steps
      </summary>
      <div className="mt-3 flex flex-col gap-1.5">
        <Textarea
          id={id}
          rows={2}
          className="font-mono"
          value={text}
          placeholder="plugin install name@marketplace"
          aria-label="Setup steps"
          aria-describedby={`${id}-hint`}
          aria-invalid={error !== null}
          onChange={(e) => setDraft(e.target.value)}
        />
        <div className="flex flex-wrap items-center gap-2">
          <div id={`${id}-hint`} className="flex-1 text-label font-normal">
            <p className="text-muted-foreground">
              Arguments of <code className="text-code">{r.command}</code>, one step per line. They
              run after a save and at every start of the daemon, so each must be safe to repeat.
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
            disabled={!changed || error !== null || save.isPending}
            onClick={submit}
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
            Save steps
          </Button>
        </div>
      </div>
    </details>
  )
}
