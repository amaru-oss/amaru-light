// Plugins and marketplaces, on the Plugins page and in the workflow designer.

import { queryOptions, useMutation, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { api } from './client'
import type { Approval, Marketplace, MarketplacePreview, Offer, Plugin } from './plugin-types'
import type { Deleted } from './types'
import { wfKeys } from './workflow-queries'

const enc = encodeURIComponent
const pluginPath = (id: string) => `/api/plugins/${enc(id)}`
const marketPath = (repo: string) => `/api/marketplaces/${repo.split('/').map(enc).join('/')}`

export const pluginKeys = {
  plugins: ['plugins'] as const,
  marketplaces: ['marketplaces'] as const,
}

export const pluginsQuery = queryOptions({
  queryKey: pluginKeys.plugins,
  queryFn: () => api.get<Plugin[]>('/api/plugins'),
})

export const marketplacesQuery = queryOptions({
  queryKey: pluginKeys.marketplaces,
  queryFn: () => api.get<Marketplace[]>('/api/marketplaces'),
})

/** A plugin changed, and with it what its workflow steps can do. */
function refreshPlugins(client: QueryClient) {
  void client.invalidateQueries({ queryKey: wfKeys.all })
  return client.invalidateQueries({ queryKey: pluginKeys.plugins })
}

const refreshMarkets = (client: QueryClient) =>
  client.invalidateQueries({ queryKey: pluginKeys.marketplaces })

/** Install the file a person chose. It can do nothing until it is approved. */
export function useUploadPlugin() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (file: File) => api.upload<Plugin>('/api/plugins', file),
    onSuccess: () => refreshPlugins(client),
  })
}

/** Install the version `offer` shows, from the marketplace `repo`. */
export function useInstallOffer(repo: string, offer: Offer) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (approval: Approval) =>
      api.post<Plugin>(`${marketPath(repo)}/plugins/${enc(offer.manifest.id)}`, {
        digest: offer.digest,
        approval,
      }),
    onSuccess: () => refreshPlugins(client),
  })
}

export function useApprovePlugin(id: string, version: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (approval: Approval) =>
      api.put<Plugin>(`${pluginPath(id)}/versions/${enc(version)}/approval`, approval),
    onSuccess: () => refreshPlugins(client),
  })
}

export function useSwitchPlugin(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (enabled: boolean) => api.patch<Plugin>(pluginPath(id), { enabled }),
    onSettled: () => refreshPlugins(client),
  })
}

/** Remove one version of a plugin, or the whole plugin. */
export function useRemovePlugin(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (version?: string) =>
      api.delete<Deleted>(version ? `${pluginPath(id)}/versions/${enc(version)}` : pluginPath(id)),
    onSettled: () => refreshPlugins(client),
  })
}

/** What a repository would offer, before it is added. */
export function usePreviewMarketplace() {
  return useMutation({
    mutationFn: (repo: string) =>
      api.post<MarketplacePreview>('/api/marketplace-previews', { repo }),
  })
}

export function useAddMarketplace() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (repo: string) => api.post<Marketplace>('/api/marketplaces', { repo }),
    onSuccess: () => refreshMarkets(client),
  })
}

export function useRefreshMarketplace(repo: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.post<Marketplace>(`${marketPath(repo)}/refreshes`),
    onSettled: () => refreshMarkets(client),
  })
}

export function useRemoveMarketplace(repo: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.delete<Deleted>(marketPath(repo)),
    onSettled: () => refreshMarkets(client),
  })
}
