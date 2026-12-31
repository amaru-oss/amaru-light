Review the changes on branch `{{branch}}` against `{{base}}` for {{work}} of {{repo}}: {{title}}

{{body}}{{compared_with}}

When `.amaru/context/issue-comments.md` exists, it has the comments on the issue, which can clarify what is asked.

Use `git diff {{base}}...HEAD` and read the surrounding code. Look for bugs, missing tests, unmet
requirements and violations of the repository's conventions. Do not modify any file
and do not commit.{{checks}}

{{level}}

In the result file, use status "done" when the change is ready for a pull request, or "blocked"
when it needs changes; list each concrete problem in "summary". Leave "blocker" out: here "blocked"
only means that the author has more to fix.
