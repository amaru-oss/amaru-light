import { useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { followNotices } from './live'
import { pollAll, refresher } from './notices'

/** Keep the queries of the whole app in step with the daemon: by its notices,
 *  or by slow polling while they do not come. Call it once. */
export function useLiveUpdates() {
  const client = useQueryClient()
  useEffect(() => {
    const refresh = refresher(client)
    const stop = followNotices(refresh.add, () => pollAll(client))
    return () => {
      stop()
      refresh.stop()
    }
  }, [client])
}
