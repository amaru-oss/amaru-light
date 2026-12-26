import { ChevronRight } from 'lucide-react'
import { Markdown } from '@/components/app/markdown'
import { Card } from '@/components/ui/card'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'

/** The description of a ticket's issue; people outside the project may have written it. */
export function Description({ body }: { body: string }) {
  if (body.trim()) return <Markdown htmlAsText>{body}</Markdown>
  return (
    <p className="text-body-sm text-muted-foreground">
      No description: the issue has none, or Amaru has not read it yet.
    </p>
  )
}

/** The same on the ticket's page, on demand: for touch screens and screen readers, which get no hover card. */
export function DescriptionPanel({ body }: { body: string }) {
  if (!body.trim()) return null
  return (
    <Card>
      <Collapsible className="group/description">
        <h2 className="text-control">
          <CollapsibleTrigger className="flex w-full items-center gap-2 rounded-lg px-4 py-3 text-left focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none">
            <ChevronRight
              className="size-4 text-muted-foreground transition-transform group-data-[state=open]/description:rotate-90"
              aria-hidden="true"
            />
            Description
          </CollapsibleTrigger>
        </h2>
        <CollapsibleContent className="px-4 pb-4">
          <Description body={body} />
        </CollapsibleContent>
      </Collapsible>
    </Card>
  )
}
