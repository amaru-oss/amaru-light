import { useQuery } from '@tanstack/react-query'
import { CircleArrowUp } from 'lucide-react'
import { ErrorState } from '@/components/app/page'
import { Button } from '@/components/ui/button'
import { pluginsQuery } from '@/lib/api/plugin-queries'
import type { Plugin, PluginVersion } from '@/lib/api/plugin-types'
import type { Field, PluginNode } from '@/lib/api/workflow-types'
import { newerFor, otherSource, reachText, sourceText, withVersion } from '@/lib/plugins'
import { ChoiceField, NumberField, Row, TextField } from './form-bits'

/** The value of the choice to give no value, which no setting can have. */
const UNSET = '\0'

function SettingField({
  field,
  value,
  onChange,
  disabled,
}: {
  field: Field
  value: string
  onChange: (value: string) => void
  disabled: boolean
}) {
  const label = `${field.name}${field.required ? '' : ' (optional)'}`
  const common = { label, hint: field.description || undefined, disabled }
  if (field.type === 'text' || field.type === 'number') {
    const multiline = field.type === 'text'
    return <TextField {...common} multiline={multiline} value={value} onChange={onChange} />
  }
  const known = field.type === 'boolean' ? ['true', 'false'] : field.options
  // An earlier step's output, or what another version allowed.
  const options = value && !known.includes(value) ? [...known, value] : known
  return (
    <ChoiceField
      {...common}
      value={value || UNSET}
      onChange={(v) => onChange(v === UNSET ? '' : v)}
      options={[
        { value: UNSET, label: 'Not set' },
        ...options.map((o) => ({ value: o, label: o })),
      ]}
    />
  )
}

/** The plugin a step runs: its version, where it came from and what it reaches. */
function PluginCard({
  node,
  plugin,
  version,
  onUpdate,
}: {
  node: PluginNode
  plugin: Plugin | undefined
  version: PluginVersion | undefined
  /** Take a newer version; not when nothing can change. */
  onUpdate?: (version: PluginVersion) => void
}) {
  const newer = newerFor(node, plugin)
  const from = newer && otherSource(newer, version)
  return (
    <div className="flex flex-col gap-1 rounded-md border border-border p-3">
      <span className="flex items-center justify-between gap-2">
        <span className="text-control">{version?.manifest.name ?? node.plugin}</span>
        <span className="font-mono text-label font-normal text-muted-foreground">
          {node.version}
        </span>
      </span>
      {version ? (
        <>
          <span className="font-mono text-label font-normal text-muted-foreground">
            {sourceText(version.source)}
          </span>
          <span className="text-label font-normal text-muted-foreground">{reachText(version)}</span>
        </>
      ) : (
        <span className="text-label font-normal text-warning">This version is not installed.</span>
      )}
      {newer && onUpdate ? (
        <>
          <Button size="sm" className="mt-1 self-start" onClick={() => onUpdate(newer)}>
            <CircleArrowUp />
            Use version {newer.version}
          </Button>
          {from ? (
            <span className="text-label font-normal text-warning">
              Version {newer.version} is from another place: {from}
            </span>
          ) : null}
        </>
      ) : null}
    </div>
  )
}

/** The settings as the plugin declares them; as they are when it is not installed. */
const fieldsOf = (node: PluginNode, version: PluginVersion | undefined): Field[] =>
  version?.manifest.config ??
  Object.keys(node.config ?? {}).map((name) => ({
    name,
    type: 'text',
    description: '',
    required: true,
    options: [],
  }))

/** The fields of a plugin step: which settings there are is the plugin's to say. */
export function PluginFields({
  node,
  onChange,
  readOnly,
}: {
  node: PluginNode
  onChange: (node: PluginNode) => void
  readOnly: boolean
}) {
  const { data, error, isPending, refetch } = useQuery(pluginsQuery)
  const plugin = data?.find((p) => p.id === node.plugin)
  const version = plugin?.versions.find((v) => v.digest === node.digest)
  const config = node.config ?? {}
  if (isPending) return null
  if (!data) return <ErrorState error={error} retry={() => void refetch()} />
  const fields = fieldsOf(node, version)
  const set = (name: string, value: string) => {
    const { [name]: _, ...rest } = config
    onChange({ ...node, config: value ? { ...rest, [name]: value } : rest })
  }
  return (
    <>
      <PluginCard
        node={node}
        plugin={plugin}
        version={version}
        onUpdate={readOnly ? undefined : (v) => onChange(withVersion(node, v))}
      />
      {fields.map((field) => (
        <SettingField
          key={field.name}
          field={field}
          value={config[field.name] ?? ''}
          onChange={(value) => set(field.name, value)}
          disabled={readOnly}
        />
      ))}
      {fields.length ? (
        <p className="text-label text-muted-foreground">
          A setting can hold the ticket, as {'{{ticket.title}}'}, and what an earlier step reported,
          as {'{{step.output}}'}.
        </p>
      ) : null}
      <NumberField
        label="Seconds it may take"
        min={1}
        max={600}
        value={node.timeout_seconds ?? 60}
        onChange={(seconds) => onChange({ ...node, timeout_seconds: seconds ?? 60 })}
        disabled={readOnly}
      />
      <NumberField
        label="Visits"
        optional
        min={1}
        value={node.max_visits}
        onChange={(max_visits) => onChange({ ...node, max_visits })}
        disabled={readOnly}
        hint="How often a loop may come back here."
      />
      {node.outputs?.length ? (
        <Row label="Outputs" id="plugin-outputs">
          <ul id="plugin-outputs" className="flex flex-col gap-1">
            {node.outputs.map((o) => (
              <li key={o.name} className="text-label font-normal text-muted-foreground">
                <span className="font-mono text-code text-foreground">{o.name}</span>
                {o.description ? ` ${o.description}` : ''}
              </li>
            ))}
          </ul>
        </Row>
      ) : null}
    </>
  )
}
