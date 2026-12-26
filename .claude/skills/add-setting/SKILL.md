---
name: add-setting
description: Add or change a typed setting in Amaru Light, for how the daemon starts, a runtime, a project or the policy (src/settings.rs — DaemonSettings, ProjectSettings, AgentSettings, IntakeSettings, CheckSettings, ReviewSettings, WorkspaceSettings, GuardSettings, WebSettings, JiraSettings) with serde defaults, deny_unknown_fields, validation, the example YAML files the tests load, and where the web Settings page shows it. Use when behaviour needs to become configurable. Not for data edited from the web page and stored in the database (use create-database-change).
---

# Add a setting

## Purpose

Settings are typed and strict: an unknown or misspelled key fails at
startup, so operators find mistakes at once. A new setting must keep that,
have a safe default, and be documented by example.

## Context and prerequisites

- `src/settings.rs`: the settings structs, `Span` for durations,
  validation (`validate_repos` and the checks near `Settings`), loading,
  and its tests. `src/app.rs` tests apply `examples/daemon.yaml` and
  `examples/project.yaml`.
- Where a value lives: the daemon file holds only what is needed before the
  database opens. Runtimes, projects and the policy are stored
  (`src/db/config.rs`): each field of a runtime or a project is a column, so a
  new one needs a migration (create-database-change). See
  `amaru-docs/08 Engineering/amaru-light/configuration-architecture.md`.
- Where settings are shown: `web/src/features/settings/` and
  `features/projects/project-settings-tab.tsx`, types in
  `web/src/lib/api/types.ts`, logic in `web/src/lib/settings.ts`.

## Procedure

1. **Decide the scope**: how the daemon starts (`DaemonSettings`),
   daemon-wide behaviour (`Policy` in `src/settings/stored.rs`),
   per project (`ProjectSettings`), or per runtime (`AgentSettings`).
   Prefer the narrowest.
2. **Add the field** with a doc comment, `#[serde(default)]` or a
   `default = "fn"` that keeps today's behaviour, and the right type
   (`Span` for durations, enums with `rename_all = "snake_case"`, never a
   free string for a closed set).
3. **Validate** what types cannot express (ranges, combinations) where the
   file is loaded, with a message naming the key.
4. **Use it** where the behaviour lives; pass the value down rather than
   reading settings deep inside unrelated code. What a tracker setting
   means goes in its issue provider (`forge/src/provider.rs`).
5. **Examples** — add the key, commented, to `examples/amaru.yaml`,
   `examples/daemon.yaml` (runtimes, policy) or `examples/project.yaml`, with
   its default.
6. **Web** — every project and policy key can be edited on the page: add it
   to the TS type, the form and `web/src/lib/project-settings.ts`.
7. **Docs** — `amaru-docs/08 Engineering/amaru-light/architecture.md` or `amaru-docs/08 Engineering/amaru-light/development.md` when it
   changes how the daemon behaves; note for the website's reference page.

## Architectural constraints

- Keep `deny_unknown_fields` on every settings struct.
- Renaming or removing a key breaks existing files: avoid it, or accept it
  explicitly and put it in the release notes.
- No settings for things the operator does not need to change.
- Secrets come from environment variables (`GH_TOKEN`, `JIRA_TOKEN`...),
  never from the YAML files.

## Validation

- Tests in `src/settings.rs`: default when absent, parsed when present,
  rejected when invalid, unknown key still rejected; examples load.
- A behaviour test where the setting is used.
- `make check`, `make web-check` if the page changed.

## Deliverables

The field, validation, example entry, use site, tests, docs/web updates.

## References

- `amaru-docs/08 Engineering/amaru-light/architecture.md` principle 6 "Typed configuration"
- Skills: document-feature, prepare-release
