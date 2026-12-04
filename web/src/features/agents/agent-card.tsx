import { useForm } from '@tanstack/react-form'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ChevronDown,
  CircleCheck,
  CircleHelp,
  CircleX,
  Download,
  KeyRound,
  LoaderCircle,
  LogIn,
  RefreshCw,
  Send,
  Square,
  Terminal,
} from 'lucide-react'
import { useEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react'
import { Confirm } from '@/components/app/confirm-button'
import { errorText } from '@/components/app/page'
import { Linkified } from '@/components/app/linkified'
import { StreamOutput } from '@/components/app/stream-output'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import {
  agentStatusQuery,
  installQuery,
  keys,
  loginQuery,
  useInstall,
  useLogin,
} from '@/lib/api/queries'
import type { AgentCard as Agent, LoginView } from '@/lib/api/types'
import { relative } from '@/lib/format'

function StatusBadge({ agent }: { agent: Agent }) {
  const status = useQuery(agentStatusQuery(agent.name, agent.installed))
  if (!agent.installed) {
    return (
      <Badge tone="warning">
        <CircleX aria-hidden="true" />
        not installed
      </Badge>
    )
  }
  if (status.isFetching) {
    return (
      <Badge tone="muted">
        <LoaderCircle className="animate-spin" aria-hidden="true" />
        checking…
      </Badge>
    )
  }
  const signed = status.data?.signed_in
  if (signed === true) {
    return (
      <Badge tone="success">
        <CircleCheck aria-hidden="true" />
        signed in
      </Badge>
    )
  }
  if (signed === false) {
    return (
      <Badge tone="warning">
        <CircleX aria-hidden="true" />
        not signed in
      </Badge>
    )
  }
  return (
    <Badge tone="muted">
      <CircleHelp aria-hidden="true" />
      unknown
    </Badge>
  )
}

function StatusDetail({ agent }: { agent: Agent }) {
  const status = useQuery(agentStatusQuery(agent.name, agent.installed))
  const text = !agent.installed
    ? `$ ${agent.command}: not found on PATH${agent.install_command ? `\nInstall runs: ${agent.install_command}` : ''}`
    : status.error
      ? errorText(status.error)
      : status.data
        ? `$ ${agent.status_command ?? '(none)'}\n${status.data.detail || '(no output)'}`
        : 'Checking…'
  return (
    <Collapsible>
      <CollapsibleTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          className="group -ml-2 h-7 gap-1.5 px-2 text-label text-muted-foreground hover:text-foreground"
        >
          <Terminal className="size-3.5" aria-hidden="true" />
          Status output
          <ChevronDown
            className="size-3.5 transition-transform group-data-[state=open]:rotate-180"
            aria-hidden="true"
          />
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <pre className="mt-2 max-h-60 overflow-auto rounded-md border border-border bg-canvas p-3 text-code break-words whitespace-pre-wrap">
          {text}
        </pre>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** A command the daemon runs for the agent, with its output as it comes. */
function Session({
  title,
  view,
  onStop,
  stopping,
  children,
}: {
  title: string
  view: LoginView
  onStop: () => void
  stopping: boolean
  children?: ReactNode
}) {
  return (
    <div className="flex flex-col gap-2 rounded-md border border-border bg-muted/40 p-3">
      <div className="flex items-center justify-between gap-2 text-label">
        <span className="flex items-center gap-2">
          {view.running ? (
            <LoaderCircle className="size-3.5 animate-spin text-info" aria-hidden="true" />
          ) : null}
          <strong className="text-control">
            {view.running ? title : `${title}: ${view.exit ?? 'ended'}`}
          </strong>
          <span className="text-muted-foreground">· started {relative(view.started_at)}</span>
        </span>
        {view.running ? (
          <Button size="sm" variant="destructive" onClick={onStop} disabled={stopping}>
            <Square />
            Stop
          </Button>
        ) : null}
      </div>
      <StreamOutput text={view.output || (view.running ? '' : '(no output)')} />
      {children}
    </div>
  )
}

function SignInInput({ name }: { name: string }) {
  const login = useLogin(name)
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
      <Button type="submit" disabled={login.isPending}>
        <Send />
        Send
      </Button>
    </form>
  )
}

function KeyForm({ agent, onClose }: { agent: Agent; onClose: () => void }) {
  const login = useLogin(agent.name)
  const form = useForm({
    defaultValues: { key: '' },
    onSubmit: async ({ value, formApi }) => {
      formApi.reset()
      onClose()
      try {
        await login.mutateAsync({ path: '', body: { key: value.key.trim() } })
      } catch (err) {
        toast.error('Could not sign in with the key', errorText(err))
      }
    },
  })
  return (
    <form
      className="flex flex-col gap-2 rounded-md border border-border p-3"
      onSubmit={(e) => {
        e.preventDefault()
        void form.handleSubmit()
      }}
    >
      <p className="text-label font-normal text-muted-foreground">
        Runs <code className="text-code">{agent.key_login_command}</code> with the key on its input.
        Amaru does not store the key or show it again; the CLI keeps its own login.
      </p>
      <form.Field
        name="key"
        validators={{ onSubmit: ({ value }) => (value.trim() ? undefined : 'Enter the key.') }}
      >
        {(field) => (
          <div className="flex flex-col gap-1">
            <div className="flex flex-col gap-2 sm:flex-row">
              <Input
                type="password"
                autoComplete="off"
                spellCheck={false}
                placeholder="API key"
                aria-label={`API key for ${agent.name}`}
                value={field.state.value}
                onChange={(e) => field.handleChange(e.target.value)}
                aria-invalid={field.state.meta.errors.length > 0}
              />
              <div className="flex gap-2">
                <Button type="submit" variant="primary">
                  Sign in with key
                </Button>
                <Button variant="ghost" onClick={onClose}>
                  Close
                </Button>
              </div>
            </div>
            <p role="alert" className="text-label text-destructive">
              {field.state.meta.errors.join(' ')}
            </p>
          </div>
        )}
      </form.Field>
    </form>
  )
}

export function AgentCard({ agent }: { agent: Agent }) {
  const client = useQueryClient()
  const loginView = useQuery(loginQuery(agent.name, agent.login)).data
  const installView = useQuery(installQuery(agent.name, agent.install)).data
  const login = useLogin(agent.name)
  const install = useInstall(agent.name)
  const [keyOpen, setKeyOpen] = useState(false)
  const status = useQuery(agentStatusQuery(agent.name, agent.installed))

  // A sign-in or install that ends changes what the CLI reports.
  const wasLogin = useRef(loginView?.running)
  const wasInstall = useRef(installView?.running)
  useEffect(() => {
    if (wasLogin.current && !loginView?.running) {
      void client.invalidateQueries({ queryKey: keys.agentStatus(agent.name) })
      void client.invalidateQueries({ queryKey: keys.info })
    }
    wasLogin.current = loginView?.running
  }, [loginView?.running, agent.name, client])
  useEffect(() => {
    if (wasInstall.current && !installView?.running) {
      // The command may be on PATH now.
      const timer = setTimeout(() => void client.invalidateQueries({ queryKey: keys.agents }), 2000)
      wasInstall.current = installView?.running
      return () => clearTimeout(timer)
    }
    wasInstall.current = installView?.running
    return undefined
  }, [installView?.running, client])

  const startInstall = () =>
    install.mutate('', { onError: (e) => toast.error('Could not start the install', errorText(e)) })
  const installButton = (props: ComponentProps<typeof Button>) => (
    <Button
      variant={agent.installed ? 'outline' : 'primary'}
      disabled={install.isPending || installView?.running}
      {...props}
    >
      <Download />
      {agent.installed ? 'Update' : 'Install'}
    </Button>
  )

  return (
    <Card className="flex flex-col gap-4 p-5">
      <div className="flex flex-col gap-3 md:flex-row md:items-start md:justify-between">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 className="flex flex-wrap items-center gap-2 text-subheading">
            {agent.name}
            <StatusBadge agent={agent} />
          </h2>
          <p className="text-body-sm text-muted-foreground">
            {agent.driver} driver · <code className="text-code">{agent.command}</code> ·{' '}
            {agent.used_by.length ? `used by ${agent.used_by.join(', ')}` : 'not used by a project'}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          {agent.install_command ? (
            agent.install_notice ? (
              <Confirm
                title={`${agent.installed ? 'Update' : 'Install'} ${agent.name}?`}
                description={
                  <>
                    <Linkified text={agent.install_notice} />
                    {'\n\n'}Runs <code className="text-code">{agent.install_command}</code>.
                  </>
                }
                confirm="Run it"
                cancel="Not now"
                onConfirm={startInstall}
                trigger={installButton({})}
              />
            ) : (
              installButton({ onClick: startInstall })
            )
          ) : null}
          <Button
            variant="ghost"
            disabled={!agent.installed || status.isFetching}
            onClick={() => void status.refetch()}
          >
            <RefreshCw className={status.isFetching ? 'animate-spin' : undefined} />
            Check again
          </Button>
          {agent.key_login_command ? (
            <Button variant="ghost" aria-expanded={keyOpen} onClick={() => setKeyOpen((o) => !o)}>
              <KeyRound />
              Use an API key
            </Button>
          ) : null}
          {agent.login_command ? (
            <Button
              variant="primary"
              disabled={login.isPending || loginView?.running}
              onClick={() =>
                login.mutate(
                  { path: '' },
                  { onError: (e) => toast.error('Could not start the sign-in', errorText(e)) },
                )
              }
            >
              <LogIn />
              {status.data?.signed_in ? 'Sign in again' : 'Sign in'}
            </Button>
          ) : null}
        </div>
      </div>
      {agent.install_command && agent.install_notice ? (
        <p className="text-label font-normal text-muted-foreground">
          <Linkified text={agent.install_notice} />
        </p>
      ) : null}
      {keyOpen && agent.key_login_command ? (
        <KeyForm agent={agent} onClose={() => setKeyOpen(false)} />
      ) : null}
      <StatusDetail agent={agent} />
      {installView ? (
        <Session
          title="Installing"
          view={installView}
          stopping={install.isPending}
          onStop={() => install.mutate('/cancel')}
        />
      ) : null}
      {loginView ? (
        <Session
          title="Signing in"
          view={loginView}
          stopping={login.isPending}
          onStop={() => login.mutate({ path: '/cancel' })}
        >
          {loginView.running ? <SignInInput name={agent.name} /> : null}
        </Session>
      ) : null}
    </Card>
  )
}
