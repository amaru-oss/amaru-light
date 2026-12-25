import type { AnchorHTMLAttributes, ClassAttributes } from 'react'
import ReactMarkdown from 'react-markdown'
import type { ExtraProps, Options } from 'react-markdown'
import rehypeHighlight from 'rehype-highlight'
import remarkGfm from 'remark-gfm'
import 'highlight.js/styles/github-dark.css'
import { rehypeHtmlText } from '@/lib/html-text'
import { cn } from '@/lib/utils'

function MarkdownLink({
  children,
  href,
  ...props
}: ClassAttributes<HTMLAnchorElement> & AnchorHTMLAttributes<HTMLAnchorElement> & ExtraProps) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      className="break-all text-primary underline underline-offset-2"
      {...props}
    >
      {children}
    </a>
  )
}

const COMPONENTS = { a: MarkdownLink }
const HIGHLIGHT: Options['rehypePlugins'] = [[rehypeHighlight, { ignoreMissing: true }]]
const HTML_AS_TEXT: Options['rehypePlugins'] = [rehypeHtmlText, ...HIGHLIGHT]

export function Markdown({
  children,
  className,
  htmlAsText = false,
}: {
  children: string
  className?: string
  /** For text from third parties: shows the text of its HTML, and no images. */
  htmlAsText?: boolean
}) {
  return (
    <div className={cn('markdown', className)}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={htmlAsText ? HTML_AS_TEXT : HIGHLIGHT}
        components={COMPONENTS}
      >
        {children}
      </ReactMarkdown>
    </div>
  )
}
