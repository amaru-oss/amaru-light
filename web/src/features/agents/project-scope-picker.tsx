import { Globe, Lock } from 'lucide-react'
import { ChoiceTile } from '@/components/app/stepper'
import { Checkbox } from '@/components/ui/checkbox'
import { Label } from '@/components/ui/label'

/**
 * Where an account may run: any project, or only the ticked ones. `value`
 * is `null` for any project, else the ticked repos (maybe none yet).
 * `gone` are repos the account was limited to that are no longer
 * configured: they keep a row, marked, so they can be unticked.
 */
export function ProjectScopePicker({
  repos,
  gone = [],
  value,
  onChange,
  disabled,
}: {
  repos: string[]
  gone?: string[]
  value: string[] | null
  onChange: (value: string[] | null) => void
  disabled?: boolean
}) {
  const only = value !== null
  const toggle = (repo: string, on: boolean) =>
    onChange(on ? [...(value ?? []), repo] : (value ?? []).filter((r) => r !== repo))
  return (
    <fieldset className="flex flex-col gap-2" disabled={disabled}>
      <legend className="mb-2 text-body font-medium">Projects</legend>
      <div className="grid gap-2 sm:grid-cols-2">
        <ChoiceTile
          name="account-scope"
          value="any"
          checked={!only}
          icon={<Globe />}
          title="Any project"
          hint="Unless a project takes only its own"
          onSelect={() => onChange(null)}
        />
        <ChoiceTile
          name="account-scope"
          value="only"
          checked={only}
          icon={<Lock />}
          title="Only these projects"
          hint="Never used anywhere else"
          onSelect={() => onChange(value ?? [])}
        />
      </div>
      {only ? (
        <ul aria-label="Allowed projects" className="flex flex-col rounded-md border">
          {[...repos, ...gone].map((repo) => {
            const id = `scope-${repo}`
            const missing = gone.includes(repo)
            return (
              <li key={repo} className="flex items-center gap-2 px-3 py-2 not-first:border-t">
                <Checkbox
                  id={id}
                  checked={value.includes(repo)}
                  onCheckedChange={(on) => toggle(repo, on === true)}
                />
                <Label htmlFor={id} className="font-mono text-label font-normal">
                  {repo}
                </Label>
                {missing ? (
                  <span className="ml-auto text-label text-muted-foreground">not configured</span>
                ) : null}
              </li>
            )
          })}
        </ul>
      ) : null}
      <p className="text-label text-muted-foreground">
        {only
          ? 'Profiles with this account run only on the projects ticked here.'
          : 'Profiles with this account may run on every project that allows it.'}
      </p>
    </fieldset>
  )
}

/** Whether a scope can be saved: “only” needs at least one project. */
export function scopeReady(value: string[] | null): boolean {
  return value === null || value.length > 0
}
