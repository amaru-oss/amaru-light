// Wanaku, the MCP gateway, on the MCP page (src/web/wanaku.rs).

import { queryOptions, useMutation, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { withEntry } from '@/lib/wanaku'
import { api } from './client'
import { keys } from './queries'
import type {
  Deleted,
  WanakuEntry,
  WanakuForward,
  WanakuForwardSpec,
  WanakuInventory,
  WanakuKind,
} from './types'

const enc = encodeURIComponent
const forwardPath = (name: string) => `/api/wanaku/forwards/${enc(name)}`

/** Only while Wanaku is on: the daemon refuses it else. */
export const wanakuQuery = queryOptions({
  queryKey: keys.wanaku,
  queryFn: () => api.get<WanakuInventory>('/api/wanaku'),
})

/** A forward changed, and with it what it offers and its server's status. */
function refreshForwards(client: QueryClient) {
  void client.invalidateQueries({ queryKey: keys.wanaku })
  void client.invalidateQueries({ queryKey: keys.mcpServers })
}

/** Let agents use an entry, or not. */
export function useSwitchEntry(kind: WanakuKind, entry: WanakuEntry) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (enabled: boolean) =>
      api.patch<WanakuEntry>(`/api/wanaku/${kind}/${enc(entry.name)}`, {
        namespace: entry.namespace,
        enabled,
      }),
    onSuccess: async (saved) => {
      // An answer on its way may be from before the change.
      await client.cancelQueries({ queryKey: keys.wanaku })
      client.setQueryData(wanakuQuery.queryKey, (all) => all && withEntry(all, kind, saved))
      void client.invalidateQueries({ queryKey: keys.wanaku })
    },
    // It may be gone since the page was loaded.
    onError: () => void client.invalidateQueries({ queryKey: keys.wanaku }),
  })
}

/** Add a forward, or change the one that is there. */
export function useSaveForward(existing: boolean) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ name, ...place }: WanakuForwardSpec) =>
      existing
        ? api.put<WanakuForward>(forwardPath(name), place)
        : api.post<WanakuForward>('/api/wanaku/forwards', { name, ...place }),
    onSuccess: () => refreshForwards(client),
  })
}

export function useRefreshForward(name: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.post<WanakuForward>(`${forwardPath(name)}/refreshes`),
    onSuccess: () => refreshForwards(client),
  })
}

export function useDeleteForward(name: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.delete<Deleted>(forwardPath(name)),
    onSuccess: () => refreshForwards(client),
  })
}
