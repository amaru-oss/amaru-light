import { createFileRoute } from '@tanstack/react-router'
import { ProjectSettingsTab } from '@/features/projects/project-settings-tab'

export const Route = createFileRoute('/projects_/$owner/$name/settings')({
  component: ProjectSettingsTab,
})
