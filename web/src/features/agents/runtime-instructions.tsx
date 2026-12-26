import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { errorText } from '@/components/app/page'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { useSaveRuntime } from '@/lib/api/config-queries'
import { resourcesQuery } from '@/lib/api/queries'
import type { Runtime } from '@/lib/api/types'
import { Field } from './field'

/** Radix Select needs a non-empty value; this one stands for "none". */
const NONE = '__none__'

/** The resource whose text the runtime's CLI gets as its own instructions file. */
export function RuntimeInstructions({ runtime: r }: { runtime: Runtime }) {
  const save = useSaveRuntime(r.name)
  const resources = useQuery(resourcesQuery('instructions')).data ?? []
  const id = `instructions-${r.name}`
  const current = r.config.instructions
  const choose = (value: string) =>
    save.mutate(
      {
        driver: r.driver,
        command: r.command,
        args: r.config.args,
        instructions: value === NONE ? null : value,
      },
      {
        onSuccess: () => toast.success(`Saved the instructions of ${r.name}`),
        onError: (e) => toast.error(`Could not save ${r.name}`, errorText(e)),
      },
    )
  return (
    <div className="flex flex-col gap-1.5 sm:max-w-96">
      <Field
        id={id}
        label="Instructions"
        hint="Written to the CLI's own instructions file. None leaves that file as it is."
      >
        <Select value={current ?? NONE} disabled={save.isPending} onValueChange={choose}>
          <SelectTrigger id={id} aria-label={`Instructions of ${r.name}`}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={NONE}>None</SelectItem>
            {current && !resources.some((x) => x.id === current) ? (
              <SelectItem value={current}>{current}</SelectItem>
            ) : null}
            {resources.map((x) => (
              <SelectItem key={x.id} value={x.id}>
                {x.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </Field>
      <Link to="/agents/resources" className="text-label text-primary hover:underline">
        Edit instructions under Resources
      </Link>
    </div>
  )
}
