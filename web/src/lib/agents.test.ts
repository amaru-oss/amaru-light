import { describe, expect, it } from 'vitest'
import type {
  Account,
  AgentOption,
  LoginStatus,
  Profile,
  ProfileResource,
  Resource,
} from './api/types'
import {
  accountRefusal,
  cleanList,
  firstAllowed,
  goneRepos,
  limitedTo,
  diagnosisTitle,
  emptyRole,
  extraResources,
  groupOptions,
  identityLine,
  inPrompt,
  isResourceKind,
  isRoleTab,
  kindPlural,
  nameWithIdentity,
  scopeLabel,
  ROLE_TABS,
  TAB_KIND,
  filterLinked,
  findProfiles,
  searchUnlinked,
  optionLabel,
  optionSummary,
  reviewerOptions,
  roleResourceOn,
  roleSpec,
  setRoleResource,
  sharedSignIns,
  signedInAs,
  sourceProblem,
} from './agents'

const profile: AgentOption = {
  key: 'profile:rev',
  label: 'Rev',
  kind: 'profile',
  role: 'Code Reviewer',
  runtime: 'claude',
  model: 'opus',
  account: 'Work',
}
const runtime: AgentOption = { key: 'codex', label: 'codex', kind: 'runtime', runtime: 'codex' }

describe('agent options', () => {
  it('groups profiles before runtimes', () => {
    const groups = groupOptions([runtime, profile])
    expect(groups.profiles).toEqual([profile])
    expect(groups.runtimes).toEqual([runtime])
  })

  it('summarises role, runtime, model and account', () => {
    expect(optionSummary(profile)).toBe('Code Reviewer · claude · opus · Work')
    expect(optionSummary({ ...profile, model: null, account: null })).toBe(
      'Code Reviewer · claude · CLI default model · default sign-in',
    )
    expect(optionSummary(runtime)).toBe('codex · default sign-in')
  })

  it('says who the account is signed in as, once', () => {
    const who = 'person@example.com'
    expect(optionSummary(profile, who)).toBe(`Code Reviewer · claude · opus · Work (${who})`)
    expect(optionSummary({ ...profile, account: who }, who)).toBe(
      `Code Reviewer · claude · opus · ${who}`,
    )
    expect(optionSummary(runtime, who)).toBe(`codex · default sign-in (${who})`)
  })

  it('labels a key, or shows it when unknown', () => {
    expect(optionLabel([profile], 'profile:rev')).toBe('Rev')
    expect(optionLabel([profile], 'gone')).toBe('gone')
  })
})

describe('who an account is signed in as', () => {
  const status = (s: Partial<LoginStatus>): LoginStatus => ({ signed_in: true, detail: '', ...s })
  const person = status({ email: 'person@example.com', organization: 'Example Org', plan: 'team' })

  it('shows email, organization and plan, as far as they are known', () => {
    expect(identityLine(person)).toBe('person@example.com · Example Org · Team')
    expect(identityLine(status({ email: 'person@example.com', plan: 'plus' }))).toBe(
      'person@example.com · Plus',
    )
    const own = { ...person, organization: "person@example.com's Organization", plan: 'max' }
    expect(identityLine(own)).toBe('person@example.com · Max')
    expect(identityLine(status({ api_key: true, key_end: 'wxyz' }))).toBe('API key …wxyz')
    expect(identityLine(status({ api_key: true }))).toBe('API key')
  })

  it('shows nothing when the CLI does not tell', () => {
    for (const unknown of [undefined, status({}), status({ signed_in: false })]) {
      expect(identityLine(unknown)).toBeNull()
      expect(signedInAs(unknown)).toBeNull()
      expect(nameWithIdentity('Work', unknown)).toBe('Work')
    }
  })

  it('puts the email beside the name, unless it is the name', () => {
    expect(nameWithIdentity('Work', person)).toBe('Work · person@example.com')
    expect(nameWithIdentity('person@example.com', person)).toBe('person@example.com')
  })

  it('finds the accounts that share a person and organization', () => {
    const account = (id: string, driver = 'claude') =>
      ({ id, driver, builtin: id.startsWith('default:') }) as Account
    const [work, home, codex] = [account('work'), account('home'), account('codex', 'codex')]
    const [first, second] = [account('default:claude'), account('default:other')]
    const all = [work, home, codex, first, second]
    expect(sharedSignIns(all, { work: person, home: person, codex: person })).toEqual([
      [work, home],
    ])
    expect(sharedSignIns(all, { work: person, 'default:claude': person })).toEqual([[work, first]])
    const elsewhere = { ...person, organization: 'Other Org' }
    expect(sharedSignIns(all, { work: person, home: elsewhere })).toEqual([])
    // Two runtimes of one CLI share its default sign-in on purpose.
    expect(sharedSignIns(all, { 'default:claude': person, 'default:other': person })).toEqual([])
    const key = status({ api_key: true, key_end: 'wxyz' })
    expect(sharedSignIns(all, { work: key, home: key })).toEqual([])
  })
})

describe('roles', () => {
  it('cleans list items', () => {
    expect(cleanList([' a ', '', '  ', 'b'])).toEqual(['a', 'b'])
  })

  it('copies a role spec without the stored fields', () => {
    const role = { ...emptyRole('X'), id: 'x', builtin: true, resources: [], created_at: '' }
    const spec = roleSpec(role)
    expect(spec).toEqual(emptyRole('X'))
    expect('id' in spec).toBe(false)
  })
})

describe('resources', () => {
  it('knows the kinds and which go into the prompt', () => {
    expect(isResourceKind('playbook')).toBe(true)
    expect(isResourceKind('nope')).toBe(false)
    expect(inPrompt('instructions')).toBe(true)
    expect(inPrompt('skill')).toBe(false)
  })

  it('turns role resources off and back on for every project', () => {
    const extra: ProfileResource = { resource: 'adr', project: 'me/app', active: true }
    let links = setRoleResource([extra], 'review', false)
    expect(roleResourceOn(links, 'review')).toBe(false)
    expect(extraResources(links)).toEqual([extra])
    links = setRoleResource(links, 'review', true)
    expect(links).toEqual([extra])
  })
})

describe('install diagnoses', () => {
  it('names each kind', () => {
    expect(diagnosisTitle({ kind: 'permission', summary: '', hint: '' })).toMatch(/permission/)
    expect(diagnosisTitle({ kind: 'not_on_path', summary: '', hint: '' })).toMatch(/PATH/)
  })
})

describe('knowledge sources', () => {
  it('takes repository paths and https addresses only', () => {
    for (const ok of ['', 'docs/adr', 'https://example.com/x']) expect(sourceProblem(ok)).toBeNull()
    for (const bad of ['/etc/passwd', '../x', 'docs/../../x', 'http://x', 'C:/x'])
      expect(sourceProblem(bad)).not.toBeNull()
  })
})

describe('isRoleTab', () => {
  it('accepts the nine sections of a role page only', () => {
    expect(ROLE_TABS).toEqual([
      'overview',
      'instructions',
      'skills',
      'playbooks',
      'knowledge',
      'mcp',
      'permissions',
      'evaluation',
      'profiles',
    ])
    for (const tab of ROLE_TABS) expect(isRoleTab(tab)).toBe(true)
    expect(isRoleTab('resources')).toBe(false)
    expect(isRoleTab(undefined)).toBe(false)
  })

  it('links each resource kind from one tab', () => {
    expect(TAB_KIND).toEqual({
      instructions: 'instructions',
      skills: 'skill',
      playbooks: 'playbook',
      knowledge: 'knowledge',
    })
    expect(kindPlural('knowledge')).toBe('Knowledge bases')
  })
})

const res = (id: string, name: string, kind: Resource['kind']): Resource => ({
  id,
  kind,
  name,
  description: '',
  version: 1,
  content: '',
  source: null,
  used_by: [],
  created_at: '',
  updated_at: '',
})
const pool = [
  res('review', 'Code Review', 'skill'),
  res('release', 'Release Checklist', 'playbook'),
  res('rust', 'Rust Style', 'instructions'),
  res('adr', 'Architecture decisions', 'knowledge'),
]

describe('searchUnlinked', () => {
  it('offers unlinked resources whose name has the query', () => {
    expect(searchUnlinked(pool, ['review'], 're').map((r) => r.id)).toEqual(['adr', 'release'])
    expect(searchUnlinked(pool, [], 'RUST').map((r) => r.id)).toEqual(['rust'])
  })
  it('offers nothing for a blank query', () => {
    expect(searchUnlinked(pool, [], '  ')).toEqual([])
  })
})

describe('filterLinked', () => {
  it('keeps linked resources by name and kind, ordered by kind', () => {
    const linked = ['review', 'rust', 'adr']
    expect(filterLinked(pool, linked, { name: '' }).map((r) => r.id)).toEqual([
      'review',
      'rust',
      'adr',
    ])
    expect(filterLinked(pool, linked, { name: 'style' }).map((r) => r.id)).toEqual(['rust'])
    expect(filterLinked(pool, linked, { name: '', kind: 'knowledge' }).map((r) => r.id)).toEqual([
      'adr',
    ])
  })
})

describe('findProfiles', () => {
  const profileOf = (
    id: string,
    name: string,
    role: string,
    role_name: string | null,
  ): Profile => ({
    id,
    key: `profile:${id}`,
    name,
    role,
    role_name,
    runtime: 'claude',
    model: null,
    reasoning_effort: null,
    account: null,
    account_name: null,
    resources: [],
    mcp_servers: [],
    used_by: [],
    created_at: '',
    updated_at: '',
  })
  const planner = profileOf('p-1', 'Planner', 'software-architect', 'Software Architect')
  const coder = profileOf('coder', 'Fast hands', 'engineer', null)
  const found = (query: string) => findProfiles([planner, coder], query).map((p) => p.id)

  it('finds a profile by its name, its key or its role', () => {
    expect(found(' planner ')).toEqual(['p-1'])
    expect(found('profile:coder')).toEqual(['coder'])
    expect(found('architect')).toEqual(['p-1'])
    expect(found('Engineer')).toEqual(['coder'])
    expect(found('reviewer')).toEqual([])
  })

  it('finds every profile without a query', () => {
    expect(found('  ')).toEqual(['p-1', 'coder'])
  })
})

describe('accountRefusal', () => {
  const project = { repo: 'acme/web' }
  it('lets an account open to any project run on a project that allows it', () => {
    expect(accountRefusal([], project)).toBeNull()
    expect(accountRefusal(undefined, project)).toBeNull()
  })
  it('refuses an open account on a project that takes only its own', () => {
    expect(accountRefusal([], { ...project, ownAccountsOnly: true })).toMatch(/only its own/)
  })
  it('lets a limited account run only on its projects, in any case', () => {
    expect(accountRefusal(['ACME/Web'], project)).toBeNull()
    expect(accountRefusal(['acme/web'], { ...project, ownAccountsOnly: true })).toBeNull()
    expect(accountRefusal(['acme/x'], project)).toBe('Only acme/x · not allowed on this project')
  })
})

describe('reviewerOptions', () => {
  const option = (key: string, kind: AgentOption['kind'], projects: string[]): AgentOption => ({
    key,
    label: key,
    kind,
    account_id: `account-${key}`,
    projects,
  })
  const scope = { repo: 'acme/web' }
  const open = option('profile:a', 'profile', [])
  const elsewhere = option('profile:b', 'profile', ['acme/x'])
  const runtime = option('claude', 'runtime', [])

  it('offers only the profiles whose account may run on the project', () => {
    expect(reviewerOptions([open, elsewhere, runtime], scope)).toEqual([open])
    const own = { ...scope, ownAccountsOnly: true }
    expect(reviewerOptions([open, elsewhere, runtime], own)).toEqual([])
  })

  it('offers the runtimes while there is no such profile', () => {
    expect(reviewerOptions([elsewhere, runtime], scope)).toEqual([runtime])
  })

  it('takes accounts about to be assigned into account', () => {
    const options = limitedTo([open, elsewhere], ['account-profile:b'], 'acme/web')
    expect(options[1]?.projects).toEqual(['acme/x', 'acme/web'])
    const own = { ...scope, ownAccountsOnly: true }
    expect(reviewerOptions(options, own).map((o) => o.key)).toEqual(['profile:b'])
  })
})

describe('scopeLabel', () => {
  it('names where an account may run', () => {
    expect(scopeLabel([])).toBe('any project')
    expect(scopeLabel(['acme/x'])).toBe('only acme/x')
    expect(scopeLabel(['a/b', 'c/d'])).toBe('only 2 projects')
  })
})

describe('goneRepos', () => {
  it('names the repos of a list that are no longer configured, in any case', () => {
    expect(goneRepos(['acme/x', 'ACME/Web'], ['acme/web'])).toEqual(['acme/x'])
    expect(goneRepos(undefined, ['acme/web'])).toEqual([])
  })
})

const scoped = (key: string, projects: string[]) => ({ key, projects }) as unknown as AgentOption

describe('firstAllowed', () => {
  it('skips an agent whose account is limited to other projects', () => {
    const options = [scoped('profile:work', ['acme/x']), scoped('claude', [])]
    expect(firstAllowed(options, { repo: '' })?.key).toBe('claude')
  })
  it('falls back to the first when none may run', () => {
    const options = [scoped('profile:work', ['acme/x'])]
    expect(firstAllowed(options, { repo: '' })?.key).toBe('profile:work')
    expect(firstAllowed([], { repo: '' })).toBeUndefined()
  })
})
