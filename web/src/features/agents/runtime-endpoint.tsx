import { Check, LoaderCircle, Lock, Trash2 } from 'lucide-react'
import { useId, useState } from 'react'
import { errorText } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input, Textarea } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { toast } from '@/components/ui/toast'
import { useSaveRuntime } from '@/lib/api/config-queries'
import type { Runtime } from '@/lib/api/types'
import {
  DEFAULT_PROVIDER,
  endpointForm,
  endpointOf,
  modelExample,
  type EndpointForm,
} from '@/lib/endpoint'

/**
 * The fields of an OpenCode runtime's self-hosted, OpenAI-compatible
 * endpoint. A blank URL means none: OpenCode uses its own providers.
 */
export function EndpointFields({
  value,
  onChange,
}: {
  value: EndpointForm
  onChange: (next: EndpointForm) => void
}) {
  const id = useId()
  const set = (key: keyof EndpointForm) => (v: string) => onChange({ ...value, [key]: v })
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col gap-1.5">
        <Label htmlFor={`${id}-url`}>Endpoint URL</Label>
        <Input
          id={`${id}-url`}
          value={value.url}
          placeholder="https://llm.example.com/v1"
          className="font-mono"
          autoComplete="off"
          onChange={(e) => set('url')(e.target.value)}
          aria-describedby={`${id}-url-hint`}
        />
        <p id={`${id}-url-hint`} className="text-caption text-muted-foreground">
          An OpenAI-compatible API, such as vLLM, LiteLLM or Ollama. Leave blank for OpenCode&apos;s
          own providers.
        </p>
      </div>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor={`${id}-models`}>Models</Label>
        <Textarea
          id={`${id}-models`}
          rows={2}
          className="font-mono"
          value={value.models}
          placeholder="qwen3-coder"
          onChange={(e) => set('models')(e.target.value)}
          aria-describedby={`${id}-models-hint`}
        />
        <p id={`${id}-models-hint`} className="text-caption text-muted-foreground">
          One id per line, as the endpoint names them. A profile picks one as{' '}
          <code className="text-code">{modelExample(value)}</code>.
        </p>
      </div>
      <div className="flex flex-col gap-4 sm:flex-row">
        <div className="flex flex-1 flex-col gap-1.5">
          <Label htmlFor={`${id}-key`}>Key secret</Label>
          <Input
            id={`${id}-key`}
            value={value.keyEnv}
            placeholder="LLM_API_KEY"
            className="font-mono"
            autoComplete="off"
            onChange={(e) => set('keyEnv')(e.target.value)}
            aria-describedby={`${id}-key-hint`}
          />
          <p id={`${id}-key-hint`} className="text-caption text-muted-foreground">
            The name of the secret that holds the key. Blank when it takes none.
          </p>
        </div>
        <div className="flex flex-1 flex-col gap-1.5">
          <Label htmlFor={`${id}-provider`}>Provider</Label>
          <Input
            id={`${id}-provider`}
            value={value.provider}
            placeholder={DEFAULT_PROVIDER}
            className="font-mono"
            autoComplete="off"
            onChange={(e) => set('provider')(e.target.value)}
            aria-describedby={`${id}-provider-hint`}
          />
          <p id={`${id}-provider-hint`} className="text-caption text-muted-foreground">
            The name before the / in a model.
          </p>
        </div>
      </div>
    </div>
  )
}

/**
 * An OpenCode runtime's endpoint on its card: editable for a runtime set
 * on the web page, shown for one the daemon file defines.
 */
export function RuntimeEndpoint({ runtime: r }: { runtime: Runtime }) {
  const save = useSaveRuntime(r.name)
  const stored = r.config.endpoint ?? null
  const [draft, setDraft] = useState<EndpointForm | null>(null)
  if (r.driver !== 'opencode') return null
  if (r.source !== 'web') {
    if (!stored) return null
    return (
      <div className="flex flex-wrap items-center gap-2 text-label font-normal text-muted-foreground">
        <span>Endpoint</span>
        <code className="text-code text-foreground">{stored.url}</code>
        <span>
          {stored.models.map((m) => `${stored.provider ?? DEFAULT_PROVIDER}/${m}`).join(', ')}
          {stored.key_env ? ` · key in ${stored.key_env}` : ''}
        </span>
        <Badge tone="muted" title="Defined in the daemon file; change it there.">
          <Lock aria-hidden="true" />
          daemon file
        </Badge>
      </div>
    )
  }
  const form = draft ?? endpointForm(stored)
  const { endpoint, error } = endpointOf(form)
  const changed =
    JSON.stringify(endpoint) !== JSON.stringify(endpointOf(endpointForm(stored)).endpoint)
  const submit = (next: typeof endpoint) =>
    save.mutate(
      { driver: r.driver, command: r.command, args: r.config.args, endpoint: next },
      {
        onSuccess: () => {
          toast.success(
            next ? `Saved the endpoint of ${r.name}` : `Removed the endpoint of ${r.name}`,
            'The next turn uses it.',
          )
          setDraft(null)
        },
        onError: (e) => toast.error(`Could not save ${r.name}`, errorText(e)),
      },
    )
  return (
    <details className="group flex flex-col gap-3" open={stored !== null || draft !== null}>
      <summary className="cursor-pointer list-none text-control">Self-hosted endpoint</summary>
      <div className="mt-3 flex flex-col gap-3">
        <EndpointFields value={form} onChange={setDraft} />
        <div className="flex flex-wrap items-center gap-2">
          <p className="flex-1 text-label font-normal text-destructive" role="alert">
            {changed && error ? error : null}
          </p>
          {stored ? (
            <Button
              size="sm"
              variant="ghost"
              disabled={save.isPending}
              onClick={() => submit(null)}
            >
              <Trash2 />
              Remove
            </Button>
          ) : null}
          {draft !== null ? (
            <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
              Discard
            </Button>
          ) : null}
          <Button
            size="sm"
            variant="primary"
            disabled={!changed || error !== null || save.isPending}
            onClick={() => submit(endpoint)}
          >
            {save.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
            Save endpoint
          </Button>
        </div>
      </div>
    </details>
  )
}
