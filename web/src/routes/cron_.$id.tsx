import { createFileRoute, notFound } from '@tanstack/react-router'
import { CronJobPage } from '@/features/cron/cron-job-page'

interface JobSearch {
  run?: number
}

export const Route = createFileRoute('/cron_/$id')({
  params: {
    parse: ({ id }) => {
      const n = Number(id)
      if (!Number.isInteger(n) || n < 1) throw notFound()
      return { id: n }
    },
    stringify: ({ id }) => ({ id: String(id) }),
  },
  validateSearch: (search: Record<string, unknown>): JobSearch => {
    const run = Number(search.run)
    return Number.isInteger(run) && run > 0 ? { run } : {}
  },
  component: CronJobRoute,
})

function CronJobRoute() {
  const { id } = Route.useParams()
  const { run } = Route.useSearch()
  const navigate = Route.useNavigate()
  return (
    <CronJobPage
      key={id}
      id={id}
      run={run}
      onRun={(next) => void navigate({ search: { run: next }, replace: true })}
    />
  )
}
