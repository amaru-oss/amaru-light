import { Link } from '@tanstack/react-router'
import { PauseCircle } from 'lucide-react'
import { Callout } from '@/components/app/page'
import type { Info } from '@/lib/api/types'

/** Projects whose agent is signed out: the daemon takes no work for them. */
export function PausedProjects({ info, repo }: { info: Info | undefined; repo?: string }) {
  const waiting =
    info?.projects.filter(
      (p) => p.waiting_for_sign_in.length && (!repo || p.repo.toLowerCase() === repo.toLowerCase()),
    ) ?? []
  if (!waiting.length) return null
  return (
    <div className="flex flex-col gap-2">
      {waiting.map((p) => {
        const names = p.waiting_for_sign_in.join(' and ')
        const verb = p.waiting_for_sign_in.length === 1 ? 'is' : 'are'
        return (
          <Callout
            key={p.repo}
            tone="destructive"
            icon={PauseCircle}
            title={`Not taking work for ${p.repo}`}
          >
            Agent {names} {verb} not signed in. Sign in on the{' '}
            <Link to="/agents" className="text-primary underline">
              Agents
            </Link>{' '}
            page; the daemon picks work up again on its next poll.
          </Callout>
        )
      })}
    </div>
  )
}
