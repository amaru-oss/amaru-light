import { createFileRoute } from '@tanstack/react-router'
import { ProjectTabs } from '@/features/projects/project-tabs'

export const Route = createFileRoute('/projects_/$owner/$name')({
  component: ProjectRoute,
})

function ProjectRoute() {
  const { owner, name } = Route.useParams()
  return <ProjectTabs key={`${owner}/${name}`.toLowerCase()} owner={owner} name={name} />
}
