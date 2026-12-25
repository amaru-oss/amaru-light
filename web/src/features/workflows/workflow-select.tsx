import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import type { Item, Workflow } from '@/lib/api/workflow-types'

/** A published workflow for an item type. One that cannot run on it is not offered. */
export function WorkflowSelect({
  item,
  value,
  onChange,
  workflows,
  label,
  className,
}: {
  item: Item
  value: string
  onChange: (value: string) => void
  workflows: Workflow[]
  label: string
  className?: string
}) {
  const offered = workflows.filter((w) => w.id === value || !w.published || w.item === item)
  return (
    <Select value={value} onValueChange={onChange}>
      <SelectTrigger aria-label={label} className={className}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {offered.map((w) => (
          <SelectItem
            key={w.id}
            value={w.id}
            disabled={!w.published}
            description={w.published ? `v${w.published}` : 'Not published yet'}
          >
            {w.name}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}
