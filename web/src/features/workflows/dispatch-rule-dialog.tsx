import { LoaderCircle } from 'lucide-react'
import { useId, useState } from 'react'
import { errorText } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import type { DispatchRule } from '@/lib/api/workflow-types'
import {
  ACTIONS,
  EVENTS,
  NEW_RULE,
  type RuleForm,
  formProblem,
  fromForm,
  toForm,
} from '@/lib/dispatch-rules'
import { ChoiceField, Row, TextField } from './form-bits'

/** A switch with its label and hint on the left, as on the settings pages. */
function SwitchRow({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string
  hint: string
  checked: boolean
  onChange: (checked: boolean) => void
}) {
  const id = useId()
  return (
    <div className="flex items-center justify-between gap-4">
      <div className="flex flex-col gap-0.5">
        <Label htmlFor={id}>{label}</Label>
        <p className="text-label font-normal text-muted-foreground">{hint}</p>
      </div>
      <Switch id={id} checked={checked} onCheckedChange={onChange} />
    </div>
  )
}

/**
 * Add a dispatch rule, or change one. `onSave` saves the whole list with it;
 * what the daemon refuses shows in the dialog, which stays open.
 */
export function DispatchRuleDialog({
  rule,
  labels,
  onSave,
  onOpenChange,
}: {
  /** The rule to change; none adds one. */
  rule?: DispatchRule
  /** The project's labels, offered for the label. */
  labels: string[]
  onSave: (rule: DispatchRule) => Promise<void>
  onOpenChange: (open: boolean) => void
}) {
  const [form, setForm] = useState<RuleForm>(rule ? toForm(rule) : NEW_RULE)
  const [refused, setRefused] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const labelId = useId()
  const problem = formProblem(form)
  const set = (next: Partial<RuleForm>) => {
    setForm({ ...form, ...next })
    setRefused(null)
  }

  const save = async () => {
    setSaving(true)
    try {
      await onSave(fromForm(form, rule?.id))
      onOpenChange(false)
    } catch (error) {
      setRefused(errorText(error))
    } finally {
      setSaving(false)
    }
  }

  const labeled = form.event === 'labeled'
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{rule ? 'Edit the dispatch rule' : 'Add a dispatch rule'}</DialogTitle>
          <DialogDescription>
            What an open pull request must show for Amaru to adopt it, or leave it alone.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-5"
          onSubmit={(e) => {
            e.preventDefault()
            if (!problem) void save()
          }}
        >
          <ChoiceField
            label="Event"
            value={form.event}
            onChange={(event) => set({ event })}
            options={EVENTS}
          />
          <Row
            id={labelId}
            label={labeled ? 'Label' : 'Label (optional)'}
            hint={
              labeled
                ? 'The label someone adds.'
                : 'Only pull requests that have this label; empty is any.'
            }
          >
            <Input
              id={labelId}
              list="dispatch-rule-labels"
              autoComplete="off"
              className="font-mono"
              value={form.label}
              onChange={(e) => set({ label: e.target.value })}
              aria-invalid={problem !== null}
              aria-describedby={`${labelId}-error`}
            />
            <datalist id="dispatch-rule-labels">
              {labels.map((l) => (
                <option key={l} value={l}>
                  {l}
                </option>
              ))}
            </datalist>
          </Row>
          <TextField
            label="Authors"
            value={form.authors}
            onChange={(authors) => set({ authors })}
            placeholder="renovate[bot], dependabot[bot]"
            hint="GitHub logins separated by commas; an app's ends in [bot]. Empty is anyone."
            mono
          />
          <TextField
            label="Base branch"
            value={form.base}
            onChange={(base) => set({ base })}
            placeholder="main"
            hint="Only pull requests into this branch; empty is any."
            mono
          />
          <ChoiceField
            label="Action"
            value={form.action}
            onChange={(action) => set({ action })}
            options={ACTIONS}
          />
          <SwitchRow
            label="Include drafts"
            hint="Match draft pull requests too."
            checked={form.include_drafts}
            onChange={(include_drafts) => set({ include_drafts })}
          />
          <SwitchRow
            label="Enabled"
            hint="A disabled rule stays in the list and matches nothing."
            checked={form.enabled}
            onChange={(enabled) => set({ enabled })}
          />
          <p id={`${labelId}-error`} role="alert" className="text-label text-destructive">
            {refused ?? problem ?? ''}
          </p>
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={problem !== null || saving}>
              {saving ? <LoaderCircle className="animate-spin" /> : null}
              {rule ? 'Save' : 'Add'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
