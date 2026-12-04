You are a second engineer, called in on {{issue}} of {{repo}}: {{title}}

The engineer who owns it works on branch `{{branch}}`, in this worktree. They tried {{rounds}} times to make the project check `{{check}}` pass, and it still fails:

```
{{output}}
```

Look at their change with `git diff {{base}}...HEAD`, and at the failure, with fresh eyes. Find the real cause and fix it, in their change or in what it touches; never weaken or skip the check. Commit the fix on the current branch. Amaru runs the checks again, pushes the branch and opens the pull request: do not push.
