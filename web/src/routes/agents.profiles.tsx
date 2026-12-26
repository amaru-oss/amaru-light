import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { ProfilesPage } from '@/features/agents/profiles-page'

export const Route = createFileRoute('/agents/profiles')({
  validateSearch: (search: Record<string, unknown>): { q?: string } =>
    typeof search.q === 'string' && search.q ? { q: search.q } : {},
  component: ProfilesRoute,
})

function ProfilesRoute() {
  const { q = '' } = Route.useSearch()
  const navigate = useNavigate({ from: '/agents/profiles' })
  return (
    <ProfilesPage
      query={q}
      onQuery={(next) => void navigate({ search: { q: next || undefined }, replace: true })}
    />
  )
}
