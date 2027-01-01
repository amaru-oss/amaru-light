import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ArrowLeft,
  ArrowRight,
  Bot,
  Check,
  CircleCheck,
  Globe,
  KeyRound,
  LoaderCircle,
  LogIn,
  Pencil,
  RotateCcw,
  Send,
  ShieldCheck,
} from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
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
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { toast } from '@/components/ui/toast'
import {
  accountStatusQuery,
  infoQuery,
  keys,
  loginQuery,
  useCreateAccount,
  useLogin,
  useRenameAccount,
} from '@/lib/api/queries'
import type { Account, LoginStatus, Runtime, SignInMethod } from '@/lib/api/types'
import { identityLine } from '@/lib/agents'
import { ProjectScopePicker, scopeReady } from './project-scope-picker'
import { Session } from './session'

export function CodeInput({ id }: { id: string }) {
  const login = useLogin(id)
  const [text, setText] = useState('')
  return (
    <form
      className="flex gap-2"
      onSubmit={(e) => {
        e.preventDefault()
        login.mutate(
          { path: '/input', body: { text } },
          {
            onSuccess: () => setText(''),
            onError: (err) => toast.error('Could not send the input', errorText(err)),
          },
        )
      }}
    >
      <Input
        value={text}
        onChange={(e) => setText(e.target.value)}
        placeholder="Paste the code here if the CLI asks for one"
        aria-label="Input for the sign-in"
        autoComplete="off"
        className="font-mono"
      />
      <Button type="submit" disabled={login.isPending || !text}>
        <Send />
        Send
      </Button>
    </form>
  )
}

/** Reload every account's status, as two runtimes can share one sign-in, and
 *  the page when a sign-in ends. */
export function useRefreshWhenDone(running: boolean | undefined) {
  const client = useQueryClient()
  const was = useRef(running)
  useEffect(() => {
    if (was.current && !running) {
      void client.invalidateQueries({ queryKey: keys.accountStatuses })
      void client.invalidateQueries({ queryKey: keys.info })
    }
    was.current = running
  }, [running, client])
}

const STEPS = ['Runtime', 'Sign-in method', 'Sign in']

const METHODS: { value: SignInMethod; label: string; hint: string; icon: typeof Globe }[] = [
  {
    value: 'browser',
    label: 'Browser',
    hint: "Opens the provider's sign-in page; paste a code back if the CLI asks.",
    icon: Globe,
  },
  {
    value: 'api_key',
    label: 'API key',
    hint: 'Sent to the CLI once, never stored.',
    icon: KeyRound,
  },
]

function RuntimeStep({
  runtimes,
  runtime,
  name,
  onRuntime,
  onName,
}: {
  runtimes: Runtime[]
  runtime: string
  name: string
  onRuntime: (r: string) => void
  onName: (n: string) => void
}) {
  return (
    <>
      <fieldset className="flex flex-col gap-1.5">
        <legend className="mb-1.5 text-label">Runtime</legend>
        {runtimes.map((r) => (
          <ChoiceTile
            key={r.name}
            name="account-runtime"
            value={r.name}
            checked={runtime === r.name}
            disabled={!r.installed}
            onSelect={() => onRuntime(r.name)}
            icon={<Bot />}
            title={r.name}
            hint={
              r.installed
                ? `${r.provider}${r.version ? ` · ${r.version}` : ''}`
                : r.install_command
                  ? 'Not installed: install it on Runtimes first'
                  : 'Not installed: install it by hand on the daemon host'
            }
            badge={
              <Badge tone={r.installed ? 'success' : 'muted'}>
                {r.installed ? 'installed' : 'not installed'}
              </Badge>
            }
          />
        ))}
      </fieldset>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="account-name">Name</Label>
        <Input
          id="account-name"
          value={name}
          placeholder="Claude Work"
          maxLength={80}
          onChange={(e) => onName(e.target.value)}
          aria-describedby="account-name-hint"
        />
        <p id="account-name-hint" className="text-caption text-muted-foreground">
          Shown on profiles and in the agents list.
        </p>
      </div>
    </>
  )
}

function MethodStep({
  method,
  onMethod,
}: {
  method: SignInMethod
  onMethod: (m: SignInMethod) => void
}) {
  return (
    <>
      <fieldset className="flex flex-col gap-1.5">
        <legend className="mb-1.5 text-label">Sign-in method</legend>
        {METHODS.map((m) => (
          <ChoiceTile
            key={m.value}
            name="account-method"
            value={m.value}
            checked={method === m.value}
            onSelect={() => onMethod(m.value)}
            icon={<m.icon />}
            title={m.label}
            hint={m.hint}
          />
        ))}
      </fieldset>
      <Callout tone="info" icon={ShieldCheck} title="Credentials stay with the CLI">
        They live in the daemon's state directory under accounts/&lt;id&gt;. Amaru keeps only the
        name, runtime and method.
      </Callout>
    </>
  )
}

function KeyStep({ account, onSent }: { account: Account; onSent: () => void }) {
  const login = useLogin(account.id)
  const [key, setKey] = useState('')
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault()
        login.mutate(
          { path: '', body: { key: key.trim() } },
          {
            onSuccess: () => {
              setKey('')
              onSent()
            },
            onError: (err) => toast.error('Could not sign in with the key', errorText(err)),
          },
        )
      }}
    >
      <Label htmlFor="account-key">API key</Label>
      <div className="flex gap-2">
        <Input
          id="account-key"
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={key}
          onChange={(e) => setKey(e.target.value)}
        />
        <Button type="submit" variant="primary" disabled={!key.trim() || login.isPending}>
          <LogIn />
          Sign in
        </Button>
      </div>
      {account.key_login_command ? (
        <p className="text-caption text-muted-foreground">
          Runs <code className="text-code">{account.key_login_command}</code> with the key on its
          input. Amaru does not store the key, log it or show it again.
        </p>
      ) : null}
    </form>
  )
}

/** Whether the sign-in is over and worked. With a key, only once a key was
 *  sent from this step: a signed-in account opened for a new key keeps the
 *  key field until the new one is in. */
function signInDone(
  signedIn: boolean | null | undefined,
  running: boolean | undefined,
  mode: SignInMethod,
  sent: boolean,
) {
  return signedIn === true && !running && (mode !== 'api_key' || sent)
}

/** The sign-in worked: as whom, and the email offered as the account's name. */
function SignedIn({ account, status }: { account: Account; status: LoginStatus | undefined }) {
  const rename = useRenameAccount(account.id)
  const name = rename.data?.name ?? account.name
  const who = identityLine(status)
  // The daemon takes names of up to 80 characters.
  const email = !account.builtin && (status?.email?.length ?? 81) <= 80 ? status?.email : undefined
  return (
    <div className="flex flex-col items-center gap-1.5 rounded-md bg-secondary p-4 text-center">
      <CircleCheck className="size-7 text-success" aria-hidden="true" />
      <p className="text-control font-semibold wrap-anywhere">{name} is signed in</p>
      {who ? <p className="text-body-sm wrap-anywhere">{who}</p> : null}
      <p className="text-body-sm text-muted-foreground">
        Pick it on a profile to run agents with it.
      </p>
      {email && email !== name ? (
        <Button
          size="sm"
          disabled={rename.isPending}
          onClick={() =>
            rename.mutate(email, {
              onError: (e) => toast.error('Could not rename the account', errorText(e)),
            })
          }
        >
          <Pencil />
          Use the email as its name
        </Button>
      ) : null}
    </div>
  )
}

/** The last step: the sign-in running, then whether it worked. */
function SignInStep({
  account,
  mode = account.method ?? 'browser',
  sent,
  onSent,
  later = 'Close this and sign it in later from its row if you need to.',
}: {
  account: Account
  mode?: SignInMethod
  sent: boolean
  onSent: () => void
  later?: string
}) {
  const view = useQuery(loginQuery(account.id, account.login)).data
  const login = useLogin(account.id)
  const status = useQuery(accountStatusQuery(account.id, !view?.running))
  useRefreshWhenDone(view?.running)
  const restart = () =>
    login.mutate(
      { path: '' },
      { onError: (e) => toast.error('Could not start the sign-in', errorText(e)) },
    )

  if (signInDone(status.data?.signed_in, view?.running, mode, sent)) {
    return <SignedIn account={account} status={status.data} />
  }
  return (
    <div className="flex flex-col gap-3">
      {mode === 'api_key' && !view?.running && status.data?.signed_in === true ? (
        <p className="text-body-sm text-muted-foreground">
          {account.name} is signed in. A new key replaces the one it uses.
        </p>
      ) : null}
      {mode === 'api_key' && !view?.running ? <KeyStep account={account} onSent={onSent} /> : null}
      {view ? (
        <Session
          title={mode === 'api_key' ? 'Signing in with the key' : 'Signing in'}
          view={view}
          onStop={() => login.mutate({ path: '/cancel' })}
          stopping={login.isPending}
        >
          {view.running ? <CodeInput id={account.id} /> : null}
        </Session>
      ) : null}
      {!view?.running && status.data?.signed_in === false && mode !== 'api_key' ? (
        <Button className="self-start" onClick={restart} disabled={login.isPending}>
          <RotateCcw />
          Try again
        </Button>
      ) : null}
      <p className="text-caption text-muted-foreground">{later}</p>
    </div>
  )
}

/** Add an account and sign it in: runtime and name, method, sign-in. */
export function AccountWizard({
  open,
  onOpenChange,
  runtimes,
  runtime: preset,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  runtimes: Runtime[]
  runtime?: string
}) {
  const first =
    runtimes.find((r) => r.name === preset && r.installed) ?? runtimes.find((r) => r.installed)
  const [step, setStep] = useState(0)
  const [runtime, setRuntime] = useState(first?.name ?? '')
  const [name, setName] = useState('')
  const [method, setMethod] = useState<SignInMethod>('browser')
  const [scope, setScope] = useState<string[] | null>(null)
  const repos = (useQuery(infoQuery).data?.projects ?? []).map((p) => p.repo)
  const [account, setAccount] = useState<Account | null>(null)
  const [sent, setSent] = useState(false)
  const create = useCreateAccount()
  const login = useLogin(account?.id ?? '')
  const status = useQuery({
    ...accountStatusQuery(account?.id ?? '', false),
    enabled: false,
  }).data?.signed_in
  const signedIn = signInDone(status, false, method, sent)
  const picked = runtimes.find((r) => r.name === runtime)

  const createAndSignIn = async () => {
    if (!picked) return
    try {
      const made = await create.mutateAsync({
        name: name.trim(),
        driver: picked.driver,
        method,
        projects: scope ?? [],
      })
      setAccount(made)
      setStep(2)
      if (method === 'browser' && made.login_command) {
        // `login` was made before `made` existed: name the account here.
        login.mutate(
          { account: made.id, path: '' },
          { onError: (e) => toast.error('Could not start the sign-in', errorText(e)) },
        )
      }
    } catch (err) {
      toast.error('Could not add the account', errorText(err))
    }
  }

  const description =
    step === 0
      ? 'An account signs one runtime in, in its own directory, so two accounts of one provider never share credentials.'
      : step === 1
        ? `How ${runtime} signs this account in.`
        : `${account?.name ?? name} · ${runtime} · ${method === 'browser' ? 'Browser' : 'API key'}`

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90dvh] max-w-lg overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Add account</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <Stepper steps={STEPS} current={signedIn ? 3 : step} />
        <div className="flex flex-col gap-3">
          {step === 0 ? (
            <RuntimeStep
              runtimes={runtimes}
              runtime={runtime}
              name={name}
              onRuntime={setRuntime}
              onName={setName}
            />
          ) : null}
          {step === 0 && repos.length ? (
            <ProjectScopePicker repos={repos} value={scope} onChange={setScope} />
          ) : null}
          {step === 0 ? null : step === 1 ? (
            <MethodStep method={method} onMethod={setMethod} />
          ) : account ? (
            <SignInStep
              account={account}
              mode={method}
              sent={sent}
              onSent={() => setSent(true)}
              later="The account is saved. Close this and sign it in later from its row if you need to."
            />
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
          ) : signedIn ? (
            <span />
          ) : (
            <Button variant="ghost" onClick={() => onOpenChange(false)}>
              Sign in later
            </Button>
          )}
          {step === 0 ? (
            <Button
              variant="primary"
              disabled={!picked?.installed || !name.trim() || !scopeReady(scope)}
              onClick={() => setStep(1)}
            >
              <ArrowRight />
              Next
            </Button>
          ) : step === 1 ? (
            <Button
              variant="primary"
              disabled={create.isPending}
              onClick={() => void createAndSignIn()}
            >
              {create.isPending ? <LoaderCircle className="animate-spin" /> : <LogIn />}
              Create and sign in
            </Button>
          ) : (
            <Button variant="primary" disabled={!signedIn} onClick={() => onOpenChange(false)}>
              <Check />
              Done
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/**
 * Sign an existing account in: the wizard's last step on its own. Opened by
 * Sign in, Sign in again and API key on the account's row.
 */
export function SignInDialog({
  account,
  mode,
  onOpenChange,
}: {
  account: Account
  mode: SignInMethod
  onOpenChange: (open: boolean) => void
}) {
  const view = useQuery(loginQuery(account.id, account.login)).data
  const signedIn = useQuery({ ...accountStatusQuery(account.id, false), enabled: false }).data
    ?.signed_in
  const [sent, setSent] = useState(false)
  const done = signInDone(signedIn, view?.running, mode, sent)
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90dvh] max-w-lg overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Sign in {account.name}</DialogTitle>
          <DialogDescription>
            {account.runtime} · {mode === 'browser' ? 'Browser' : 'API key'}
          </DialogDescription>
        </DialogHeader>
        <SignInStep
          account={account}
          mode={mode}
          sent={sent}
          onSent={() => setSent(true)}
          later="Closing stops nothing: a running sign-in goes on, and its row shows “signing in…” with Continue sign-in."
        />
        <DialogFooter className="sm:justify-between">
          {done ? (
            <span />
          ) : (
            <Button variant="ghost" onClick={() => onOpenChange(false)}>
              Close
            </Button>
          )}
          <Button variant="primary" disabled={!done} onClick={() => onOpenChange(false)}>
            <Check />
            Done
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
