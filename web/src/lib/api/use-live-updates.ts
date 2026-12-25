import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { followNotices, type View } from './live'
import { followStatus, pollAll, refresher } from './notices'

/** Keep the queries in step with the daemon until the returned function is
 *  called: by its notices, or by slow polling while they do not come. */
export function followDaemon(client: QueryClient, view?: View) {
  const refresh = refresher(client)
  const unfollow = followStatus(client)
  const stop = followNotices(refresh.add, () => pollAll(client), view)
  return () => {
    unfollow()
    stop()
    refresh.stop()
  }
}

/** {@link followDaemon} for the whole app. Call it once. */
export function useLiveUpdates() {
  const client = useQueryClient()
  useEffect(() => followDaemon(client), [client])
}
