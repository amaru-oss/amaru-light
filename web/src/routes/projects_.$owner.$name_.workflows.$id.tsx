import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { DesignerPage } from '@/features/workflows/designer-page'
import { EditorLayout } from '@/features/workflows/editor-layout'

interface DesignerSearch {
  v?: number
  node?: string
}

export const Route = createFileRoute('/projects_/$owner/$name_/workflows/$id')({
  staticData: { fullScreen: true },
  validateSearch: (search: Record<string, unknown>): DesignerSearch => {
    const v = Number(search.v)
    return {
      ...(Number.isInteger(v) && v > 0 ? { v } : {}),
      ...(typeof search.node === 'string' && search.node ? { node: search.node } : {}),
    }
  },
  component: DesignerRoute,
})

function DesignerRoute() {
  const { owner, name, id } = Route.useParams()
  const search = Route.useSearch()
  const navigate = useNavigate({ from: '/projects/$owner/$name/workflows/$id' })
  return (
    <EditorLayout owner={owner} name={name} id={id} tab="design">
      <DesignerPage
        key={id}
        id={id}
        version={search.v}
        node={search.node}
        onSearch={(next, saved) =>
          void navigate({ search: next, replace: true, ignoreBlocker: saved })
        }
      />
    </EditorLayout>
  )
}
