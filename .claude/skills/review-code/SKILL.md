---
name: review-code
description: Review an Amaru Light diff or pull request for correctness, security, architecture fit, tests, performance and maintainability against this repository's rules (lint limits, typed config, store-before-side-effect, engine authority, API guard, Pencil-first UI, docs in step), reporting verified findings by severity. Use when asked to review a branch, a PR number or local changes. Not for designing a change (use review-architecture) or fixing found bugs (use debug-issue).
---

# Review code

## Purpose

Find what is wrong or risky in a change, with evidence, before it merges.
Each finding is something the author can act on.

## Context and prerequisites

- The diff: `git diff main...HEAD` or `gh pr diff <n>`; the PR description
  and linked issue.
- [conventions.md](../_reference/conventions.md),
  [engine-model.md](../_reference/engine-model.md),
  [validation.md](../_reference/validation.md).

## Procedure

1. **Understand intent** — the issue, the acceptance criteria, the PR
   body. Note what the change should and should not do.
2. **Read the whole change**, then the code around it that it relies on.
3. **Check, in order:**
   - *Correctness*: edge cases, error paths, restart mid-way, concurrent
     tickets, cancellation, off-by-one in rounds/attempts/visits, serde
     defaults on stored JSON.
   - *Security*: token handling, `guard` untouched, untrusted text screened,
     no secrets in logs or API responses, commands built without a shell
     where input is untrusted, pushes only to daemon branches.
   - *Architecture*: authority stays with the engine; handlers thin;
     shared actions in `actions.rs`; no new abstraction without need; no
     check of `project.jira` or `tickets_from` where the issue provider or
     the ticket's `Subject` should answer; no second way to do something
     without removing the first or linking the issue that will; the
     review-architecture decision is in the pull request when `AGENTS.md`,
     "Before you build", asks for it.
   - *Rust rules*: no `unwrap`/`expect`/`panic` outside tests, function
     size, `Box::pin` for large futures, `deny_unknown_fields`,
     migrations append-only.
   - *Web*: TS types match Rust; tokens only; every control works;
     Pencil frame exists for new UI; no inline scripts/styles.
   - *Tests*: each behaviour change has a test that would fail without it;
     tests assert behaviour.
   - *Docs*: `examples/` updated; for architecture, development and
     design-system documents, the linked `amaru-docs` pull request says what
     the change does, or the description says why none is needed.
   - *Performance*: polling frequency, queries in loops, worker slot use.
4. **Verify each finding** by reading the code path or running a test;
   drop anything you cannot support.
5. **Run the gates** if you can and report results.

## Architectural constraints

- Review the change, not the author; no style nits the formatter or lints
  already enforce.
- Separate findings the change introduced from pre-existing ones.

## Validation

- Every finding has a file and line, a concrete failure scenario, and a
  suggested fix.

## Deliverables

Findings ranked: **important** (bug or risk the change adds), **pre-existing**,
**nit**; plus gates run and their results. When the harness offers a
findings-report tool, use it.

## References

- Skills: review-architecture, implement-feature-tests, debug-issue
