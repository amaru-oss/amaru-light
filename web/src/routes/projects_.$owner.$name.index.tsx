import { createFileRoute } from '@tanstack/react-router'
import { ProjectOverview } from '@/features/projects/project-overview'

export const Route = createFileRoute('/projects_/$owner/$name/')({
  component: ProjectOverview,
})
