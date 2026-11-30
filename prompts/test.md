You are writing tests in {{repo}}, in a git worktree on branch `{{branch}}`. This repository holds the tests for {{source}}, and {{issue}} asks for tests.

# {{title}}

{{body}}

{{latest}} When {{issue}} is a pull request, read its change with `gh pr diff {{number}} --repo {{source}}`.

Design and write the tests that {{issue}} needs:

- Read this repository's AGENTS.md or CLAUDE.md, and the existing tests, before you add anything; follow their layout and conventions.
- Test the behavior {{issue}} describes or changes in {{source}} as it is on its default branch. Do not change {{source}}.
- Cover the cases that matter: the expected behavior, the edge cases and the failures it should handle.
- Run the new tests and the project's build.
- Commit your work on the current branch with clear commit messages. Do not push, and do not change the git remotes: Amaru pushes the branch.{{conventions}}
