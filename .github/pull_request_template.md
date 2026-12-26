## What changes

<!-- What this changes for the user or the code, and why. -->

Closes #

## How it was tested

<!-- Tests added or changed, and what you ran or tried by hand. -->

## Checklist

- [ ] `make check` passes
- [ ] `make web-check` passes, if `web/` changed
- [ ] Tests cover the change
- [ ] A change to what the bot does on GitHub or with the agent has an end-to-end scenario in `tests/serve.rs`, and `make itest` passes
- [ ] It leaves no second way to do the same thing, or links the issue that removes the old one
- [ ] A change that `AGENTS.md`, "Before you build", asks a `review-architecture` decision for has it above
- [ ] `examples/*.yaml` and the README are up to date
- [ ] Knowledge base pull request, or why none is needed: 
- [ ] A new or changed screen is in `SCREENS` in `web/e2e/screenshots.spec.ts`, with its answers in `web/e2e/fixtures.ts` (no screenshots in the pull request: a reviewer takes them)
- [ ] The UI change follows the design system; `design/amaru-light.pen` is updated, or a follow-up issue is linked
