import { titleParts } from '@/lib/format'

/** An issue's title, with its backtick spans as inline code. */
export function IssueTitle({ title }: { title: string }) {
  return (
    <>
      {titleParts(title).map((part, i) =>
        part.code ? (
          <code key={i} className="rounded bg-muted px-1 font-mono">
            {part.text}
          </code>
        ) : (
          <span key={i}>{part.text}</span>
        ),
      )}
    </>
  )
}
