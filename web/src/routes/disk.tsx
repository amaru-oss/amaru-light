import { createFileRoute } from '@tanstack/react-router'
import { DiskPage } from '@/features/disk/disk-page'

export const Route = createFileRoute('/disk')({
  component: DiskPage,
})
