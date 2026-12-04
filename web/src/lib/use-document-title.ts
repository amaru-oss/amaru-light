import { useEffect } from 'react'

/** "Tickets · Amaru Light" in the browser tab. */
export function useDocumentTitle(title: string | null | undefined) {
  useEffect(() => {
    document.title = title ? `${title} · Amaru Light` : 'Amaru Light'
  }, [title])
}
