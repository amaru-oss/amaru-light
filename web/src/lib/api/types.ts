// Shapes of the daemon's JSON API (src/web/*.rs). Field names follow the
// Rust structs; keep them in step.

export const TICKET_STATES = [
  'QUEUED',
  'PREPARING',
  'ANALYZING',
  'IMPLEMENTING',
  'CHECKING',
  'SELF_REVIEW',
  'PUBLISHING',
  'AWAITING_REVIEW',
  'ADDRESSING_REVIEW',
  'DONE',
  'BLOCKED',
  'CANCELLED',
] as const

export type TicketState = (typeof TICKET_STATES)[number]
export type Goal = 'implement' | 'analyze'
export type Origin = 'manual' | 'milestone' | 'autonomous'
export type FeedbackKind = 'review' | 'line_comment' | 'comment' | 'failed_check' | 'conflict'

export interface Feedback {
  id: string
  kind: FeedbackKind
  author: string
  body: string
  path: string | null
  line: number | null
  node_id?: string | null
}

export interface Reply {
  thread_id: string
  body: string
}

export interface ReviewRound {
  feedback: Feedback[]
  replies: Reply[]
}

/** A ticket with links, as `TicketView` in src/web/api.rs. */
export interface Ticket {
  id: number
  repo: string
  number: number
  key: string | null
  title: string
  body: string
  origin: Origin
  goal: Goal
  state: TicketState
  reason: string | null
  branch: string | null
  base: string | null
  stacked_on: number | null
  worktree: string | null
  session_id: string | null
  session_agent: string | null
  pr_number: number | null
  fix_rounds: number
  review_rounds: number
  blocked_at: string | null
  blocked_from: TicketState | null
  summary: string | null
  complete: boolean
  self_reviewed: boolean
  labels: string[]
  guard_rejected: string | null
  guard_allowed: string[]
  review: ReviewRound | null
  checks_skipped_by: string | null
  created_at: string
  updated_at: string
  reference: string
  issue_url: string
  pr_url: string | null
  branch_url: string | null
  agent: string | null
}

export interface TicketEvent {
  id: number
  at: string
  kind: string
  payload: Record<string, unknown>
}

export interface Guidance {
  id: number
  at: string
  by: string
  text: string
  stopped: string | null
}

export interface CheckSkip {
  id: number
  at: string
  by: string
}

/** What the ticket's agent has not received yet. */
export interface Pending {
  guidance: Guidance[]
  check_skips: CheckSkip[]
}

export interface Project {
  repo: string
  fork: string | null
  jira: string | null
  tickets_from: string | null
  base_branch: string
  agent: string
  configured_agent: string
  labels: string[]
  analyze_label: string | null
  assignee: string | null
  checks: string[]
  /** Rust Debug form: `Off`, `SameAgent` or `OtherAgent`. */
  self_review: string
  reviewers: string[]
  waiting_for_sign_in: string[]
}

export interface Readiness {
  ready: boolean
  detail: string
  checked_at: string
}

export interface StateInfo {
  name: TicketState
  active: boolean
  terminal: boolean
}

export interface Info {
  version: string
  poll_interval_seconds: number
  max_parallel: number
  bot_login: string | null
  projects: Project[]
  agents: Record<string, Readiness>
  agent_names: string[]
  states: StateInfo[]
}

export interface Claimed {
  outcome: 'queued' | 'exists'
  ticket: Ticket
}

export interface DefaultAgentResult {
  agent: string
  project: Project | null
}

/** A sign-in or install command run by the daemon. */
export interface LoginView {
  running: boolean
  output: string
  exit: string | null
  started_at: string
}

export interface LoginStatus {
  signed_in: boolean | null
  detail: string
}

export interface AgentCard {
  name: string
  driver: string
  command: string
  login_command: string | null
  key_login_command: string | null
  status_command: string | null
  used_by: string[]
  login: LoginView | null
  installed: boolean
  install_command: string | null
  install: LoginView | null
  install_notice: string | null
}

export type WorktreeUsage = 'active' | 'blocked' | 'leftover'

export interface Worktree {
  repo: string
  path: string
  bytes: number
  ticket: number | null
  reference: string | null
  state: TicketState | null
  usage: WorktreeUsage
}

export interface Worktrees {
  worktrees: Worktree[]
  total_bytes: number
  disk: { size_bytes: number; free_bytes: number } | null
}

export interface Removed {
  repo: string
  path: string
  bytes: number
  error: string | null
}

export interface Cleaned {
  deleted: Removed[]
  failed: Removed[]
  freed_bytes: number
}
