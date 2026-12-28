import { useQuery } from '@tanstack/react-query'
import {
  Fingerprint,
  Globe,
  KeyRound,
  LoaderCircle,
  ShieldCheck,
  TriangleAlert,
  Workflow,
  type LucideIcon,
} from 'lucide-react'
import { useId, useState, type FormEvent, type ReactNode } from 'react'
import { Callout, ErrorState, errorText } from '@/components/app/page'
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { toast } from '@/components/ui/toast'
import { secretsQuery, useSetSecret } from '@/lib/api/config-queries'
import type { Approval, Manifest, PluginSecret, PluginVersion } from '@/lib/api/plugin-types'
import { approvalOf, firstChoice, hostOf, missingApproval, type SecretChoice } from '@/lib/plugins'

const hint = 'text-label font-normal text-muted-foreground'

function Line({
  icon: Icon,
  title,
  children,
}: {
  icon: LucideIcon
  title: string
  children: ReactNode
}) {
  return (
    <section className="flex gap-3 px-3 py-3">
      <Icon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      <div className="flex min-w-0 flex-1 flex-col gap-1.5">
        <h3 className="text-control">{title}</h3>
        {children}
      </div>
    </section>
  )
}

/** The value of the choice to enter a new secret; no secret is called so. */
const NEW = 'new value'

function SecretField({
  secret,
  address,
  known,
  choice,
  onChange,
}: {
  secret: PluginSecret
  /** The address it is sent to, as filled in. */
  address: string
  known: string[]
  choice: SecretChoice
  onChange: (choice: SecretChoice) => void
}) {
  const id = useId()
  return (
    <div className="flex flex-col gap-1.5">
      {known.length ? (
        <Select
          value={choice.existing || NEW}
          onValueChange={(v) => onChange({ ...choice, existing: v === NEW ? '' : v })}
        >
          <SelectTrigger aria-label={`Secret for ${secret.name}`} aria-describedby={id}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={NEW}>Enter a new value</SelectItem>
            {known.map((name) => (
              <SelectItem key={name} value={name}>
                Use {name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      ) : null}
      {choice.existing ? null : (
        <Input
          type="password"
          autoComplete="off"
          className="font-mono"
          aria-label={secret.name}
          aria-describedby={id}
          value={choice.value}
          onChange={(e) => onChange({ ...choice, value: e.target.value })}
        />
      )}
      <p id={id} className={hint}>
        <span className="font-mono">{secret.name}</span>
        {secret.required ? '' : ' (optional)'}
        {secret.description ? `: ${secret.description}` : ''}
      </p>
      <p className={hint}>
        Sent only to <span className="font-mono">{secret.host}</span>
        {address ? `, ${hostOf(address)}` : ''}
      </p>
    </div>
  )
}

const count = (n: number, one: string, many: string) => (n === 1 ? `one ${one}` : `${n} ${many}`)

interface Props {
  title: string
  manifest: Manifest
  digest: string
  /** Where the file is from. */
  from: string
  /** The version whose approval to begin with. */
  before: PluginVersion | undefined
  warning?: string
  submit: string
  /** Send what the person approved. */
  onApprove: (approval: Approval) => Promise<unknown>
  done: string
  onClose: () => void
}

function ApprovalForm({
  manifest,
  digest,
  from,
  before,
  warning,
  submit,
  onApprove,
  done,
  onClose,
  stored,
}: Props & { stored: string[] }) {
  const id = useId()
  const setSecret = useSetSecret()
  const [hosts, setHosts] = useState<Record<string, string>>(() =>
    Object.fromEntries(
      manifest.hosts.map((h) => [h.name, before?.approval?.hosts[h.name] ?? h.address]),
    ),
  )
  const first = manifest.secrets.map((s) => [s.name, firstChoice(s, before, stored)] as const)
  const [choices, setChoices] = useState<Record<string, SecretChoice>>(() =>
    Object.fromEntries(first),
  )
  // An approved secret may be in the daemon's environment only.
  const approved = first.map(([, choice]) => choice.existing).filter(Boolean)
  const known = [...new Set([...stored, ...approved])]
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const { approval, secrets } = approvalOf(manifest, hosts, choices, known)
  const missing = missingApproval(manifest, approval)

  const send = async (e: FormEvent) => {
    e.preventDefault()
    if (missing || pending) return
    setPending(true)
    setError(null)
    try {
      await onApprove(approval)
    } catch (refused) {
      setError(refused)
      setPending(false)
      return
    }
    try {
      for (const secret of secrets) await setSecret.mutateAsync(secret)
      toast.success(done)
    } catch (refused) {
      toast.error(`${done}, but could not save its secret`, errorText(refused))
    }
    onClose()
  }

  return (
    <form className="flex flex-col gap-4" onSubmit={(e) => void send(e)}>
      <div className="divide-y divide-border rounded-md border border-border">
        <Line icon={Workflow} title="Adds a workflow step">
          <p className="text-body-sm text-muted-foreground">
            You choose where it runs. It reads the ticket and the settings you give the step, which
            can hold what earlier steps reported.
          </p>
        </Line>
        {manifest.hosts.length ? (
          <Line
            icon={Globe}
            title={`Reaches ${count(manifest.hosts.length, 'address', 'addresses')}`}
          >
            {manifest.hosts.map((h) => (
              <div key={h.name} className="flex flex-col gap-1.5">
                <Label className="font-mono" htmlFor={`${id}-${h.name}`}>
                  {h.name}
                </Label>
                <Input
                  id={`${id}-${h.name}`}
                  aria-label={`Address of ${h.name}`}
                  className="font-mono"
                  autoComplete="off"
                  placeholder="https://example.com"
                  value={hosts[h.name] ?? ''}
                  onChange={(e) => setHosts({ ...hosts, [h.name]: e.target.value })}
                />
                {h.description ? <p className={hint}>{h.description}</p> : null}
              </div>
            ))}
            <p className={hint}>Suggested by the plugin. Change it if you host your own server.</p>
          </Line>
        ) : (
          <Line icon={ShieldCheck} title="Reaches no network">
            <p className="text-body-sm text-muted-foreground">It needs no secrets either.</p>
          </Line>
        )}
        {manifest.secrets.length ? (
          <Line
            icon={KeyRound}
            title={`Needs ${count(manifest.secrets.length, 'secret', 'secrets')}`}
          >
            {manifest.secrets.map((s) => (
              <SecretField
                key={s.name}
                secret={s}
                address={(hosts[s.host] ?? '').trim()}
                known={known}
                choice={choices[s.name] ?? { existing: '', value: '' }}
                onChange={(choice) => setChoices({ ...choices, [s.name]: choice })}
              />
            ))}
            <p className={hint}>
              The plugin never sees a secret. A new value is saved with Amaru's secrets, which
              agents get too.
            </p>
          </Line>
        ) : null}
        <Line icon={Fingerprint} title={`Version ${manifest.version}`}>
          <p className={`${hint} font-mono break-all`}>
            {from} · {digest.replace(':', ' ')}
          </p>
        </Line>
      </div>
      {warning ? (
        <Callout tone="warning" icon={TriangleAlert}>
          {warning}
        </Callout>
      ) : null}
      {error ? (
        <p role="alert" className="text-label text-destructive">
          {errorText(error)}
        </p>
      ) : null}
      <DialogFooter>
        <Button variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button
          type="submit"
          variant="primary"
          disabled={Boolean(missing) || pending}
          title={missing ?? undefined}
        >
          {pending ? <LoaderCircle className="animate-spin" /> : <ShieldCheck />}
          {submit}
        </Button>
      </DialogFooter>
    </form>
  )
}

/** Shows what a version of a plugin asks for, and takes the person's approval. */
export function ApprovalDialog(props: Props) {
  const secrets = useQuery(secretsQuery)
  const { title, manifest, onClose } = props
  return (
    <Dialog open onOpenChange={(open) => (open ? null : onClose())}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>
            {manifest.description || `The plugin ${manifest.id}.`}
          </DialogDescription>
        </DialogHeader>
        {secrets.isPending ? (
          <Skeleton className="h-64" />
        ) : secrets.data ? (
          <ApprovalForm {...props} stored={secrets.data.secrets.map((s) => s.name)} />
        ) : (
          <ErrorState error={secrets.error} retry={() => void secrets.refetch()} />
        )}
      </DialogContent>
    </Dialog>
  )
}
