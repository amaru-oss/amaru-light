import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { PluginsPage, isPluginTab, type PluginTab } from '@/features/plugins/plugins-page'

export const Route = createFileRoute('/plugins')({
  validateSearch: (search: Record<string, unknown>): { tab?: PluginTab } =>
    isPluginTab(search.tab) ? { tab: search.tab } : {},
  component: PluginsRoute,
})

function PluginsRoute() {
  const { tab } = Route.useSearch()
  const navigate = useNavigate({ from: '/plugins' })
  return <PluginsPage tab={tab} onTab={(next) => void navigate({ search: { tab: next } })} />
}
