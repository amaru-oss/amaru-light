import { createFileRoute } from '@tanstack/react-router'
import { WorkflowsTab } from '@/features/workflows/workflows-tab'

export const Route = createFileRoute('/projects_/$owner/$name/workflows/')({
  component: WorkflowsTab,
})
