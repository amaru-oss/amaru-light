import { AgentSelect } from '@/features/agent-select'
import { Field } from '@/features/agents/field'
import type {
  AgentOption,
  EffortLevel,
  EffortPhase,
  EffortSettings,
  PlanMode,
} from '@/lib/api/types'
import { defaultEffort, LEVELS, withPhaseAgent } from '@/lib/project-settings'
import { Choice, ListInput, Pair, SwitchRow, type FieldsProps } from './settings-fields'

const LEVEL_NAMES: Record<EffortLevel, string> = {
  lite: 'Lite',
  balanced: 'Balanced',
  max: 'Max',
}
const LEVEL_CHOICES = LEVELS.map((value) => ({ value, label: LEVEL_NAMES[value] }))

const PLANS: { value: PlanMode; label: string }[] = [
  { value: 'off', label: 'Off' },
  { value: 'on', label: 'On' },
  { value: 'adaptive', label: 'When the effort calls for it' },
]

const PHASES: { value: EffortPhase; label: string }[] = [
  { value: 'plan', label: 'Plan' },
  { value: 'implement', label: 'Implement' },
  { value: 'review', label: 'Review' },
]

/** Whether tickets plan first, and how the project scales its effort (`plan`, `effort`). */
export function EffortFields({
  value: p,
  onChange,
  disabled,
  options,
}: FieldsProps & { options: AgentOption[] }) {
  const e = { ...defaultEffort, ...p.effort }
  const set = (patch: Partial<EffortSettings>) => onChange({ ...p, effort: { ...e, ...patch } })
  const project = { repo: p.repo, ownAccountsOnly: p.own_accounts_only }
  return (
    <div className="flex flex-col gap-4">
      <Pair>
        <Field id="settings-plan" label="Plan" hint="Whether a ticket plans before it implements.">
          <Choice
            id="settings-plan"
            label="Plan"
            value={p.plan ?? 'off'}
            choices={PLANS}
            disabled={disabled}
            onChange={(plan) => onChange({ ...p, plan })}
          />
        </Field>
        <Field
          id="settings-triage"
          label="Effort judged by"
          hint="Needed when the plan or the self-review goes by the effort."
        >
          <AgentSelect
            id="settings-triage"
            label="Effort judged by"
            defaultLabel="No agent"
            options={options}
            project={project}
            value={e.triage ?? ''}
            disabled={disabled}
            onChange={(triage) => set({ triage: triage || null })}
          />
        </Field>
      </Pair>
      <Pair>
        <Field id="settings-effort" label="Usual effort" hint="When nothing else sets one.">
          <Choice
            id="settings-effort"
            label="Usual effort"
            value={e.default}
            choices={LEVEL_CHOICES}
            disabled={disabled}
            onChange={(level) => set({ default: level })}
          />
        </Field>
        <Field
          id="settings-max-effort"
          label="Highest effort"
          hint="Amaru never raises a ticket past it; you still can."
        >
          <Choice
            id="settings-max-effort"
            label="Highest effort"
            value={e.max}
            choices={LEVEL_CHOICES}
            disabled={disabled}
            onChange={(max) => set({ max })}
          />
        </Field>
      </Pair>
      <Field
        id="settings-risk-paths"
        label="Paths that need the highest effort"
        hint="Globs, comma separated: a change that touches one gets it."
      >
        <ListInput
          id="settings-risk-paths"
          value={e.risk_paths ?? []}
          disabled={disabled}
          placeholder="migrations/**, src/auth/**"
          onChange={(risk_paths) => set({ risk_paths })}
        />
      </Field>
      <SwitchRow
        id="settings-escalate"
        label="Raise the effort when a ticket struggles"
        hint="Up to the highest effort, onto a level whose implement agent is another one."
        checked={e.escalate}
        disabled={disabled}
        onChange={(escalate) => set({ escalate })}
      />
      {PHASES.map((phase) => (
        <fieldset key={phase.value} className="flex flex-col gap-2">
          <legend className="mb-2 text-control">{phase.label} agent by effort</legend>
          <Pair>
            {LEVELS.map((level) => {
              const id = `settings-${phase.value}-${level}`
              return (
                <Field key={level} id={id} label={LEVEL_NAMES[level]}>
                  <AgentSelect
                    id={id}
                    label={`${phase.label} agent, ${LEVEL_NAMES[level]}`}
                    defaultLabel="The ticket's agent"
                    options={options}
                    project={project}
                    value={e.agents?.[phase.value]?.[level] ?? ''}
                    disabled={disabled}
                    onChange={(agent) =>
                      set({ agents: withPhaseAgent(e.agents, phase.value, level, agent) })
                    }
                  />
                </Field>
              )
            })}
          </Pair>
        </fieldset>
      ))}
    </div>
  )
}
