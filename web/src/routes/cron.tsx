import { createFileRoute } from '@tanstack/react-router'
import { CronPage } from '@/features/cron/cron-page'

export const Route = createFileRoute('/cron')({
  component: CronPage,
})
