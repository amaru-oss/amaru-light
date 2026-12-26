import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { Bot, Search, SearchX, X } from 'lucide-react'
import { EmptyState, ErrorState } from '@/components/app/page'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { findProfiles, nameWithIdentity } from '@/lib/agents'
import { profilesQuery, useAccountStatuses } from '@/lib/api/queries'
import type { Profile } from '@/lib/api/types'

/** How many users a row names; the role's page has them all. */
const USERS_SHOWN = 3

function UsedBy({ users }: { users: string[] }) {
  if (!users.length) return <Badge tone="muted">Unused</Badge>
  const more = users.length - USERS_SHOWN
  return (
    <ul className="text-label font-normal text-muted-foreground">
      {users.slice(0, USERS_SHOWN).map((user, i) => (
        // Two workflows may have the same name.
        <li key={`${i} ${user}`} className="wrap-anywhere">
          {user}
        </li>
      ))}
      {more > 0 ? <li>and {more} more</li> : null}
    </ul>
  )
}

function ProfileRow({ profile: p }: { profile: Profile }) {
  const role = p.role_name ?? p.role
  const model = p.model ?? 'CLI default'
  const statuses = useAccountStatuses()
  const account = nameWithIdentity(
    p.account_name ?? p.account ?? 'Default sign-in',
    statuses[p.account ?? `default:${p.runtime}`],
  )
  return (
    <TableRow className="relative">
      <TableCell>
        <Link
          to="/agents/roles/$id"
          params={{ id: p.role }}
          search={{ tab: 'profiles' }}
          className="text-control after:absolute after:inset-0 hover:underline"
        >
          {p.name}
        </Link>
        {/* Above the row's link, so that the key can be selected and copied. */}
        <code className="relative z-10 block w-fit text-code break-all text-muted-foreground">
          {p.key}
        </code>
        {/* On a narrow screen the row says here what its hidden columns do. */}
        <span className="block text-label font-normal wrap-anywhere text-muted-foreground lg:hidden">
          {[role, p.runtime, model, account].join(' · ')}
        </span>
      </TableCell>
      <TableCell className="hidden lg:table-cell">{role}</TableCell>
      <TableCell className="hidden lg:table-cell">{p.runtime}</TableCell>
      <TableCell className="hidden lg:table-cell">{model}</TableCell>
      <TableCell className="hidden wrap-anywhere lg:table-cell">{account}</TableCell>
      <TableCell>
        <UsedBy users={p.used_by} />
      </TableCell>
    </TableRow>
  )
}

function ProfilesTable({ profiles }: { profiles: Profile[] }) {
  return (
    <Card className="overflow-hidden p-0">
      <Table>
        <TableHeader>
          <TableRow className="hover:bg-transparent">
            <TableHead>Profile</TableHead>
            <TableHead className="hidden lg:table-cell">Role</TableHead>
            <TableHead className="hidden lg:table-cell">Runtime</TableHead>
            <TableHead className="hidden lg:table-cell">Model</TableHead>
            <TableHead className="hidden lg:table-cell">Account</TableHead>
            <TableHead>Used by</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {profiles.map((p) => (
            <ProfileRow key={p.id} profile={p} />
          ))}
        </TableBody>
      </Table>
    </Card>
  )
}

/** Every profile of every role, to look one up by its key and to find those nothing uses. */
export function ProfilesPage({
  query,
  onQuery,
}: {
  query: string
  onQuery: (query: string) => void
}) {
  const profiles = useQuery(profilesQuery)
  if (profiles.isPending) return <Skeleton className="h-48" />
  if (!profiles.data) {
    return <ErrorState error={profiles.error} retry={() => void profiles.refetch()} />
  }
  if (!profiles.data.length) {
    return (
      <Card>
        <EmptyState icon={Bot} title="No profiles yet">
          <p>A profile runs a role on a runtime. Open a role to create one.</p>
          <Button asChild variant="outline">
            <Link to="/agents">Open the roles</Link>
          </Button>
        </EmptyState>
      </Card>
    )
  }
  const shown = findProfiles(profiles.data, query)
  return (
    <div className="flex flex-col gap-4">
      <div className="relative sm:w-80">
        <Search
          className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"
          aria-hidden="true"
        />
        <Input
          type="search"
          className="pl-8"
          value={query}
          placeholder="Search by name, key or role"
          aria-label="Search profiles by name, key or role"
          onChange={(e) => onQuery(e.target.value)}
        />
      </div>
      {shown.length ? (
        <ProfilesTable profiles={shown} />
      ) : (
        <Card>
          <EmptyState icon={SearchX} title={`No profile matches “${query.trim()}”`}>
            <Button variant="outline" onClick={() => onQuery('')}>
              <X />
              Clear search
            </Button>
          </EmptyState>
        </Card>
      )}
    </div>
  )
}
