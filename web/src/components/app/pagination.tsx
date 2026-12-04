import { ChevronLeft, ChevronRight } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { pageCount, rangeText } from '@/lib/pagination'
import { cn } from '@/lib/utils'

/** Previous, next and the page size of a paged list; nothing to page shows the count only. */
export function Pagination({
  page,
  perPage,
  total,
  sizes,
  noun,
  busy,
  onPage,
  onPerPage,
  className,
}: {
  page: number
  perPage: number
  total: number
  sizes?: readonly number[]
  noun?: string
  busy?: boolean
  onPage: (page: number) => void
  onPerPage?: (perPage: number) => void
  className?: string
}) {
  const pages = pageCount(total, perPage)
  return (
    <nav
      aria-label="Pagination"
      className={cn(
        'flex flex-wrap items-center justify-between gap-3 border-t border-border px-5 py-3 text-label text-muted-foreground',
        className,
      )}
    >
      <p aria-live="polite">{rangeText(page, perPage, total, noun)}</p>
      <div className="flex flex-wrap items-center gap-2">
        {sizes && onPerPage && total > (sizes[0] ?? 0) ? (
          <Select value={String(perPage)} onValueChange={(v) => onPerPage(Number(v))}>
            <SelectTrigger aria-label="Rows per page" className="h-8 w-auto min-w-28">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {sizes.map((n) => (
                <SelectItem key={n} value={String(n)}>
                  {n} per page
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : null}
        {pages > 1 ? (
          <>
            <Button
              size="sm"
              variant="outline"
              disabled={page <= 1 || busy}
              onClick={() => onPage(page - 1)}
            >
              <ChevronLeft />
              Previous
            </Button>
            <span className="tabular-nums">
              Page {page} of {pages}
            </span>
            <Button
              size="sm"
              variant="outline"
              disabled={page >= pages || busy}
              onClick={() => onPage(page + 1)}
            >
              Next
              <ChevronRight />
            </Button>
          </>
        ) : null}
      </div>
    </nav>
  )
}
