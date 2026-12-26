import { createFileRoute } from '@tanstack/react-router'
import { ProfilesPage } from '@/features/agents/profiles-page'

export const Route = createFileRoute('/agents/profiles')({
  component: ProfilesPage,
})
