# Architecture Decision Records

This directory contains accepted architecture decisions for Amaru Light. A proposed ADR is not a binding implementation contract until its status is explicitly changed to Accepted.

| ADR | Decision | Status |
|---|---|---|
| [0001 — Effective Execution Context](0001-effective-execution-context.md) | Canonical per-turn context resolution, precedence, session identity pinning, Profile reasoning-effort semantics, Role/Profile composition, Resource/MCP narrowing and mode-aware security invariants | Accepted |

Implementation tasks remain tracked in the linked issues and Epics. When an ADR is accepted or superseded, update this index and its cross-references in the same reviewable change. Changing an accepted ADR requires an explicit successor ADR or documented amendment; do not silently change persisted/API semantics.

## Cross-product architecture

Amaru Light's Runtime boundary and its integration with Platform, Brain, Contracts and Environment Host follow the [Amaru ecosystem ADR reconciliation](https://github.com/amaru-oss/amaru/blob/main/docs/architecture/ecosystem/ADR_RECONCILIATION.md) and the [ecosystem reconciliation tracker](https://github.com/amaru-oss/amaru/issues/579). Runtime remains independently operable; cross-product authority and data ownership are enforced through versioned contracts, not shared persistence.
