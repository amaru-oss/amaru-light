# ADR 0001: Effective Execution Context

- **Status:** Accepted
- **Date:** 2026-12-20
- **Deciders:** Ricardo Lüders (standing delegation)
- **Related:** #409, #411, #412, #413, #415, #416, #317, #342, #365

## Context

Amaru Light has several independent inputs to an agent turn: project and ticket agent selection, workflow Agent-step configuration, Agent Runtimes, Accounts, Profiles, Roles, Resources, MCP servers, and resumable CLI sessions.

These inputs do not yet form one explicit contract:

- A Profile binds an Agent Runtime, Model, Account, Role, Resources and MCP servers.
- An Agent Runtime key runs with daemon-configured Agent Runtime settings and its default sign-in; it currently has no database-managed Role/Resource/MCP composition.
- Workflow Agent steps can select an Agent Runtime or Profile, but cannot independently select a Role or narrow Resources and MCP servers.
- Session pinning preserves Agent Runtime, Account, Model, Role/Resource versions and workflow bindings. Reasoning effort is explicitly per-turn; other Profile settings do not silently change for an existing session.
- With Wanaku enabled, a shared namespace currently exposes enabled HTTP servers through one gateway entry. Role/Profile links therefore do not provide per-agent isolation in that mode.

This ADR defines the target contract and separates configuration precedence from non-overridable security policy.

## Decision

The Engine resolves one immutable **Effective Execution Context** for every agent turn. This is the sole input to agent setup, prompt/resource delivery, MCP selection, session handling and execution observability.

The context has independent dimensions:

| Dimension | Meaning |
|---|---|
| Agent Runtime | CLI/backend and its capabilities |
| Model | Model identifier and supported reasoning settings |
| Account | Provider identity and credential boundary |
| Role | Responsibility, boundaries, expected outcomes and evaluation criteria |
| Profile | Reusable configuration bundle, not an authority boundary |
| Resources | Versioned instructions, skills, playbooks and knowledge available to the turn |
| MCP servers | Tools exposed to the turn |
| Step contract | Task-specific objective, scope, constraints, outputs and completion criteria |

The resolver records requested inputs and the effective result. A component is not considered applied merely because it was selected.

### 1. Selection precedence

Resolve each dimension independently, from highest to lowest:

1. **Hard security policy** — always constrains the result and cannot be overridden. In Platform-managed mode this includes applicable Platform-issued policy; standalone mode uses Runtime-local operator/security policy and has no Platform dependency.
2. **Explicit workflow Agent-step binding** — may select Agent Runtime/Profile and Role, and narrow Resources/MCP servers.
3. **Explicit ticket-level override** — applies when the workflow step does not bind that dimension.
4. **Project defaults** — the project's configured agent and other defaults.
5. **Profile composition** — when selected, supplies Agent Runtime, Model, Account, Role and resource/MCP composition.
6. **Agent Runtime/provider defaults** — daemon configuration and CLI defaults.

A Profile is a bundle of defaults, not an indivisible execution identity. A workflow step may select a Role independently of a Profile. Selecting a Role must not silently change Agent Runtime, Model or Account.

An omitted binding means **inherit the next applicable source**. An explicit empty Resource or MCP allowlist means **none**, not inherit. This distinction must survive serialization, API validation and UI editing.

An invalid or unavailable explicit higher-precedence reference fails resolution with an actionable reason; it must not silently fall back to a less constrained configuration.

### 2. Profile and Role composition

A Profile selects an Agent Runtime, optional Model, optional Account, a Role, and project-aware Resource/MCP additions or exclusions.

The Role supplies baseline responsibilities and its declared Resource/MCP links. Profile entries may add to that baseline or turn an inherited item off, including for one project.

Role selection is independent from execution backend selection:

- An Agent Runtime can execute with a separately selected Role without requiring a Profile.
- A Profile supplies its Role unless a higher-precedence explicit Role binding overrides it.
- No Role is valid and must be represented explicitly.
- Role instructions describe responsibilities and boundaries; they do not grant permissions or authorize Engine transitions.

Profiles must not become the only way to compose a Role with an Agent Runtime/Account. This avoids creating a Profile for every role/runtime/account combination.

### 3. Resource and MCP narrowing

The Role and Profile determine the candidate set. An explicit workflow-step allowlist can only reduce it:

**effective set = candidate set ∩ step allowlist**

An explicit empty allowlist produces an empty set. A step cannot add an item that is not already available through the selected Role/Profile and project scope.

Resource availability is not equivalent to delivery. The resolver records selected Resource versions; the delivery layer records which were actually loaded or delivered. Knowledge resources may be read on demand; instruction and playbook resources may be injected according to their kind.

MCP narrowing must be enforced at the actual tool boundary. Filtering only gateway configuration is insufficient when a shared gateway exposes a broader namespace. Until Wanaku supports enforceable per-profile/per-turn namespaces or tool allowlists, Amaru must report this limitation explicitly and must not claim that Role/Profile or step-level MCP narrowing is enforced through the shared gateway. This is a capability limitation, not a reason to weaken policy silently.

### 4. Session pinning and reproducibility

A resumable CLI session must continue in the execution environment in which it was created. Pin at least:

- Agent Runtime identity and relevant driver configuration identity;
- Account identity, including the Agent Runtime's default sign-in identity;
- Model identity;
- Profile identity (session-pinned), plus the exact source revision for the per-turn reasoning_effort value;
- Role and Resource version references used to construct the session context;
- Workflow version and Agent-step binding snapshot for workflow sessions.

A later change to project defaults or Profile configuration must not move an existing session to another Agent Runtime, Account or Model, nor silently replace the Role/Resource versions defining its context. A new session uses newly resolved identity and context configuration.

**Reasoning effort is intentionally per-turn, not session-pinned.** At the start of each new turn, resolve the current Profile's reasoning_effort (or an explicit `driver_default` marker), and persist the exact value, Profile revision and driver capability/result in that turn's Effective Execution Context. A Profile edit takes effect on the next turn, never changes an in-flight turn, and does not replace the existing Agent Runtime, Account, Model or resumable CLI session. This preserves the behavior approved in PR #419 while keeping every turn auditable and reproducible. Other Profile changes do not inherit this exception unless explicitly defined by an ADR.

If a pinned reference is unavailable, explain that the session cannot be resumed reproducibly and use the existing fresh-session/context-pack recovery path where safe. Never silently substitute a different identity or newer version.

### 5. Legacy engineer prompt

The legacy prompts/role.md engineer prompt is a built-in lifecycle prompt, not a database Role and not a permission system.

It remains a compatibility layer for the classic lifecycle until an explicit migration decision is made. It must not be merged implicitly into database Roles or create competing Role definitions. The resolver/event record identifies whether a database Role, the legacy engineer prompt, both under an explicitly documented composition rule, or neither was used.

The preferred long-term direction is to express reusable responsibilities through database Roles and keep lifecycle prompts focused on the operation being performed. Removing the legacy prompt is a separate compatibility change and is not implied by this ADR.

### 6. Security invariants

These are hard constraints and are never overridden by project, ticket, workflow, Profile or Role configuration:

- Account/project authorization, including account project allowlists and own_accounts_only, enforced by Runtime-local authority in standalone mode and additionally constrained by validated Platform authority in managed mode.
- Project/repository scope and configured source-control identity.
- Secret access and secret-name restrictions.
- Prompt-guard screening of untrusted external content.
- Agent Runtime/driver capability constraints.
- MCP server and tool authorization enforced at the actual execution boundary.
- Engine ownership of ticket lifecycle, retries, approvals, workflow transitions, publishing and other side effects.

A Role may say that an agent should request approval; it cannot grant approval authority. A workflow contract may describe intended work; it cannot expand account permissions or bypass Engine validation.

A resolution or enforcement failure fails closed for the affected capability. The Engine may continue without an optional Resource/MCP server only when policy explicitly allows omission and the omission is recorded.

### 7. Observability contract

Every agent turn, including Agent Runtime-only turns, emits a structured effective-context record. For each dimension/component, distinguish:

- requested;
- selected;
- applied/delivered;
- excluded (with reason);
- unavailable (with reason);
- denied by policy (with reason).

Record stable identifiers and versions, never secret values or credential material. The record must explain why a turn used a particular Agent Runtime, Account, Role, Resource set and MCP set, and support reproduction where version pinning permits it.

## Worked examples

### Example A: Agent Runtime-only classic ticket

- Project default agent is the Claude Agent Runtime.
- No ticket override or workflow Agent-step binding exists.
- The Engine selects that Agent Runtime and its default sign-in.
- No database Profile or Role is selected; database-managed Resources/MCP composition is absent unless an explicit supported binding is added later.
- Hard account/project, repository and prompt-guard policies still apply.
- The context record explicitly states that Profile, Role, database Resources and database MCP composition were not selected.

### Example B: Profile-backed classic ticket

- Project default agent is a Senior Engineer Profile.
- The Profile selects Agent Runtime, Model, Account and Role.
- Role Resources/MCP servers form the baseline; Profile project-specific entries add or exclude items.
- Account authorization is checked before the agent starts.
- The session pins Agent Runtime, Account, Model, Role/Resource versions and workflow bindings.
- A Profile reasoning_effort edit applies only at the next turn boundary and is recorded in that turn's context; it does not change the current turn or session identity.
- Other Profile changes require a new session unless explicitly defined otherwise.

### Example C: Role-aware workflow step

- The ticket's selected agent is a general-engineering Profile.
- A workflow Agent step explicitly selects the Code Reviewer Role and allows only the review playbook and repository-specific review instructions.
- The step inherits Profile Agent Runtime, Model and Account; it does not need a new Profile.
- The Resource allowlist intersects with the Role/Profile candidate set and cannot introduce an out-of-scope Resource.
- The MCP allowlist is enforced by the gateway/transport, not merely represented in the UI. If the gateway cannot enforce it, the system reports the limitation and refuses to claim isolation.
- The run pins workflow and context artifact versions.

## Consequences

### Positive

- Agent Runtime, identity, responsibility and task scope become independent concepts.
- Workflow steps can be narrowly scoped without Profile proliferation.
- Agent Runtime-only execution remains supported and auditable.
- Session behavior becomes explainable and reproducible.
- Security boundaries remain outside the agent's authority.

### Costs and migration

- The Engine needs one resolver shared by classic and workflow execution.
- Profile, Role and Resource version references need persistence and migration work.
- Workflow Agent-step schema and UI need explicit inherit/none/allowlist semantics.
- MCP narrowing requires enforcement support in Wanaku or an equivalent per-turn tool boundary.
- Existing Agent Runtime-only projects and workflow JSON must retain current behavior when new bindings are absent.

## Implementation sequence

1. Land this ADR and use it as the source of truth for #411, #412, #413 and #416.
2. Define the persisted Effective Execution Context and session snapshot/version references.
3. Implement one resolver for classic and workflow agent turns, including Agent Runtime-only turns.
4. Add backwards-compatible Agent-step bindings with explicit omission versus empty semantics.
5. Enforce Resource/MCP narrowing at delivery and tool-execution boundaries; document unsupported gateway modes.
6. Expose resolved/applied context and omission reasons in run monitoring.
7. Update architecture and user documentation; assess migration/removal of the legacy engineer prompt separately.

## Resolved design decisions

The following defaults are selected for the first implementation. They are deliberate compatibility and security choices, not open-ended implementation options:

1. **Resolve reasoning effort per turn from the current Profile.** Preserve the behavior approved in Amaru Light PR #419: a Profile edit applies at the next turn boundary without replacing the resumable Agent Runtime/Account/Model session. Persist the exact resolved value (or an explicit `driver_default` marker), Profile revision and driver applicability in each immutable turn context. An in-flight turn never changes.
2. **Retain `prompts/role.md` as a lifecycle prompt during the compatibility period.** Database Roles remain a separate reusable responsibility model. Do not merge the prompt into Roles or remove it as part of this ADR. Any eventual deprecation requires a separate migration decision, parity evidence and a documented rollout.
3. **Enforce MCP narrowing through a per-turn tool allowlist at the actual execution boundary.** Prefer a direct per-turn enforcement path that works with the current gateway architecture; do not make a shared Wanaku namespace appear isolated through metadata alone. Until the selected gateway/transport can enforce the exact allowlist, a turn requiring narrowing must fail closed for that MCP capability. A future Wanaku namespace implementation may satisfy the same contract, but is not a prerequisite for defining it.
4. **Persist immutable version references plus content hashes as the canonical context snapshot.** Every referenced Profile, Role, Resource, workflow and driver configuration version must be immutable and retained/retrievable for the supported session/audit retention period. If a component cannot provide that guarantee, persist its resolved content snapshot instead. Never accept a dangling reference or silently substitute a newer version.

These decisions close the design questions for implementation planning. The ADR is **Accepted** under the product owner's standing delegation recorded in the 2026-12-20 project conversation: the reviewer was instructed to analyze and resolve open decisions without waiting for further approval. This ADR establishes the architecture contract; implementation remains tracked by #411–#416.


## References

- #409 — Make effective execution context explicit and composable
- #411 — Resolve and record effective context for every agent turn
- #412 — Enforce per-step Resource and MCP narrowing
- #413 — Configure and inspect role-aware workflow steps
- #415 — Define effective execution context and resolution precedence
- #416 — Add backwards-compatible execution-context bindings to Agent steps
- #317 — MCP server project/tool restrictions
- #342 — Semantic role and capability selection
- #365 — MCP gateway behavior
- src/agents.rs, src/lifecycle/resolve.rs, src/lifecycle/turn.rs, src/lifecycle/mcp.rs, src/workflow/model.rs
- docs/architecture.md and docs/configuration-architecture.md
