// Page arithmetic shared by every paged table.

export function pageCount(total: number, perPage: number): number {
  return Math.max(1, Math.ceil(total / Math.max(1, perPage)))
}

/** "Showing 26–50 of 112", or the count alone when one page holds everything. */
export function rangeText(page: number, perPage: number, total: number, noun = 'tickets'): string {
  if (total === 0) return `No ${noun}`
  const first = (page - 1) * perPage + 1
  const last = Math.min(total, page * perPage)
  if (first === 1 && last === total)
    return `${total} ${total === 1 ? noun.replace(/s$/, '') : noun}`
  return `Showing ${first}–${last} of ${total}`
}
