import { useQuery } from '@tanstack/react-query'
import {
  ArrowLeft,
  ArrowRight,
  Bot,
  ChevronRight,
  CircleCheck,
  Download,
  LoaderCircle,
  Plus,
  TriangleAlert,
  UserPlus,
} from 'lucide-react'
import { useState } from 'react'
import { Linkified } from '@/components/app/linkified'
import { Callout, errorText } from '@/components/app/page'
import { ChoiceTile, Stepper } from '@/components/app/stepper'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input, Textarea } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { toast } from '@/components/ui/toast'
import { DRIVERS } from '@/features/setup/dialogs'
import { useSaveRuntime } from '@/lib/api/config-queries'
import { installQuery, runtimesQuery, useInstall } from '@/lib/api/queries'
import type { Driver, Runtime } from '@/lib/api/types'
import { diagnosisTitle } from '@/lib/agents'
import { emptyRuntime, isRuntimeName, runtimeOf, type RuntimeForm } from '@/lib/setup'
import { emptyEndpoint } from '@/lib/endpoint'
import { useRefreshWhenDone } from './runtime-card'
import { EndpointFields } from './runtime-endpoint'
import { Session } from './session'

const STEPS = ['CLI', 'Configure', 'Install']

const label = (d: Driver) => DRIVERS.find((x) => x.value === d)?.label ?? d

function where(r: Runtime | undefined): string {
  if (!r) return 'Not on the PATH the daemon uses, install by hand'
  return r.installed
    ? `${r.provider} · ${r.command}${r.version ? ` · ${r.version}` : ''} found on PATH`
    : `${r.provider} · ${r.command} · not on PATH${r.install_command ? ', can be installed' : ', install by hand'}`
}

function CliStep({
  known,
  taken,
  driver,
  onDriver,
}: {
  known: Map<Driver, Runtime>
  taken: Set<Driver>
  driver: Driver
  onDriver: (d: Driver) => void
}) {
  return (
    <fieldset className="flex flex-col gap-1.5">
      <legend className="sr-only">CLI</legend>
      {DRIVERS.map(({ value }) => {
        const r = known.get(value)
        const added = taken.has(value)
        return (
          <ChoiceTile
            key={value}
            name="runtime-cli"
            value={value}
            checked={driver === value}
            disabled={added}
            onSelect={() => onDriver(value)}
            icon={<Bot />}
            title={label(value)}
            hint={added ? `${r?.provider ?? ''} · already a runtime` : where(r)}
            badge={
              added ? (
                <Badge tone="muted">added</Badge>
              ) : r?.installed ? (
                <Badge tone="success">installed</Badge>
              ) : (
                <Badge tone="muted">not installed</Badge>
              )
            }
          />
        )
      })}
    </fieldset>
  )
}

function ConfigureStep({
  form,
  onChange,
}: {
  form: RuntimeForm
  onChange: (f: RuntimeForm) => void
}) {
  const set = (key: Exclude<keyof RuntimeForm, 'endpoint'>) => (v: string) =>
    onChange({ ...form, [key]: v })
  return (
    <>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="runtime-name">Name</Label>
        <Input
          id="runtime-name"
          value={form.name}
          autoComplete="off"
          onChange={(e) => set('name')(e.target.value)}
          aria-describedby="runtime-name-hint"
        />
        <p id="runtime-name-hint" className="text-caption text-muted-foreground">
          Projects and profiles use it. Lowercase letters, digits, - and _.
        </p>
      </div>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="runtime-command">Command</Label>
        <Input
          id="runtime-command"
          value={form.command}
          placeholder={form.driver}
          className="font-mono"
          onChange={(e) => set('command')(e.target.value)}
          aria-describedby="runtime-command-hint"
        />
        <p id="runtime-command-hint" className="text-caption text-muted-foreground">
          Leave as is for the usual one, or give a full path.
        </p>
      </div>
      <details className="group flex flex-col gap-3">
        <summary className="flex cursor-pointer list-none items-center gap-1.5 text-body-sm text-muted-foreground">
          <ChevronRight className="size-3.5 transition-transform group-open:rotate-90" />
          <span className="font-medium">Arguments and environment</span>
          <span className="text-caption">· unattended defaults</span>
        </summary>
        <div className="mt-3 flex flex-col gap-3">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="runtime-args">Arguments</Label>
            <Textarea
              id="runtime-args"
              rows={2}
              className="font-mono"
              value={form.args}
              onChange={(e) => set('args')(e.target.value)}
            />
            <p className="text-caption text-muted-foreground">One per line.</p>
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="runtime-env">Environment</Label>
            <Textarea
              id="runtime-env"
              rows={2}
              className="font-mono"
              value={form.env}
              onChange={(e) => set('env')(e.target.value)}
            />
            <p className="text-caption text-muted-foreground">
              NAME=value per line. Put keys in Secrets, not here.
            </p>
          </div>
        </div>
      </details>
      {form.driver === 'opencode' ? (
        <details className="group flex flex-col gap-3">
          <summary className="flex cursor-pointer list-none items-center gap-1.5 text-body-sm text-muted-foreground">
            <ChevronRight className="size-3.5 transition-transform group-open:rotate-90" />
            <span className="font-medium">Self-hosted endpoint</span>
            <span className="text-caption">· optional</span>
          </summary>
          <div className="mt-3">
            <EndpointFields
              value={form.endpoint ?? emptyEndpoint}
              onChange={(endpoint) => onChange({ ...form, endpoint })}
            />
          </div>
        </details>
      ) : null}
    </>
  )
}

/** The last step: the runtime ready, or its install. */
function InstallStep({ name }: { name: string }) {
  const runtime = useQuery(runtimesQuery).data?.configured.find((r) => r.name === name)
  const result = useQuery(installQuery(name, null)).data
  const install = useInstall(name)
  useRefreshWhenDone(result?.view.running)
  if (!runtime) return <LoaderCircle className="mx-auto animate-spin text-muted-foreground" />
  if (runtime.installed && !result?.view.running) {
    return (
      <div className="flex flex-col items-center gap-1.5 rounded-md bg-secondary p-4 text-center">
        <CircleCheck className="size-7 text-success" aria-hidden="true" />
        <p className="text-control font-semibold">{name} is ready</p>
        <p className="font-mono text-caption text-muted-foreground">
          {runtime.version ?? 'version unknown'} · {runtime.path ?? runtime.command}
        </p>
        <p className="text-body-sm text-muted-foreground">
          Sign an account in so profiles can use it.
        </p>
      </div>
    )
  }
  return (
    <div className="flex flex-col gap-3">
      {runtime.install_notice ? (
        <p className="text-body-sm text-muted-foreground">
          <Linkified text={runtime.install_notice} />
        </p>
      ) : null}
      {result ? (
        <Session
          title="Installing"
          view={result.view}
          stopping={install.isPending}
          onStop={() => install.mutate('/cancel')}
        />
      ) : null}
      {result?.diagnosis ? (
        <Callout tone="warning" icon={TriangleAlert} title={diagnosisTitle(result.diagnosis)}>
          {result.diagnosis.summary} {result.diagnosis.hint}
        </Callout>
      ) : null}
      {runtime.install_command && !result?.view.running ? (
        <div className="flex flex-col gap-1.5">
          <Button
            variant="primary"
            className="self-start"
            disabled={install.isPending}
            onClick={() =>
              install.mutate('', {
                onError: (e) => toast.error('Could not start the install', errorText(e)),
              })
            }
          >
            <Download />
            {result ? 'Try again' : 'Install'}
          </Button>
          <p className="text-caption break-words text-muted-foreground">
            Runs <code className="text-code">{runtime.install_command}</code>
          </p>
        </div>
      ) : null}
      {!runtime.install_command ? (
        <p className="text-body-sm text-muted-foreground">
          Install <code className="text-code">{runtime.command}</code> on the daemon host by hand,
          then check it again on its card.
        </p>
      ) : null}
      <p className="text-caption text-muted-foreground">
        Added. It runs no agent until it is installed and an account is signed in.
      </p>
    </div>
  )
}

/** Add a runtime: pick the CLI, configure it, install it. */
export function RuntimeWizard({
  open,
  onOpenChange,
  onAddAccount,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  onAddAccount: (runtime: string) => void
}) {
  const runtimes = useQuery(runtimesQuery).data
  const known = new Map<Driver, Runtime>()
  for (const r of [...(runtimes?.available ?? []), ...(runtimes?.configured ?? [])])
    known.set(r.driver, r)
  const taken = new Set((runtimes?.configured ?? []).map((r) => r.driver))
  const firstFree = DRIVERS.find((d) => !taken.has(d.value))?.value ?? 'claude'
  const [step, setStep] = useState(0)
  const [form, setForm] = useState<RuntimeForm>(() => emptyRuntime(firstFree))
  const [saved, setSaved] = useState<string | null>(null)
  const save = useSaveRuntime()
  const ready = runtimes?.configured.find((r) => r.name === saved)?.installed ?? false

  const add = () => {
    const { spec, error } = runtimeOf(form)
    if (error) return toast.error('Check the runtime', error)
    if (!isRuntimeName(form.name))
      return toast.error(
        'Check the name',
        'A name is lowercase letters, digits, - and _, starting with a letter.',
      )
    save.mutate(spec, {
      onSuccess: () => {
        toast.success(`Added ${spec.name ?? form.name}`)
        setSaved(form.name)
        setStep(2)
      },
      onError: (e) => toast.error('Could not add the runtime', errorText(e)),
    })
  }

  const description =
    step === 0
      ? 'A runtime is one agent CLI Amaru can drive. Pick the CLI.'
      : `${step === 1 ? label(form.driver) : (saved ?? form.name)} · ${known.get(form.driver)?.provider ?? ''}`

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90dvh] max-w-lg overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Add runtime</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <Stepper steps={STEPS} current={ready ? 3 : step} />
        <div className="flex flex-col gap-3">
          {step === 0 ? (
            <CliStep
              known={known}
              taken={taken}
              driver={form.driver}
              onDriver={(d) => setForm(emptyRuntime(d))}
            />
          ) : step === 1 ? (
            <ConfigureStep form={form} onChange={setForm} />
          ) : saved ? (
            <InstallStep name={saved} />
          ) : null}
        </div>
        <DialogFooter className="sm:justify-between">
          {step === 0 ? (
            <Button variant="ghost" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
          ) : step === 1 ? (
            <Button variant="ghost" onClick={() => setStep(0)}>
              <ArrowLeft />
              Back
            </Button>
          ) : (
            <Button variant="ghost" onClick={() => onOpenChange(false)}>
              {ready ? 'Done' : 'Install later'}
            </Button>
          )}
          {step === 0 ? (
            <Button variant="primary" disabled={taken.has(form.driver)} onClick={() => setStep(1)}>
              <ArrowRight />
              Next
            </Button>
          ) : step === 1 ? (
            <Button variant="primary" disabled={save.isPending} onClick={add}>
              {save.isPending ? <LoaderCircle className="animate-spin" /> : <Plus />}
              Add runtime
            </Button>
          ) : (
            <Button
              variant="primary"
              disabled={!ready}
              onClick={() => saved && onAddAccount(saved)}
            >
              <UserPlus />
              Add an account
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
