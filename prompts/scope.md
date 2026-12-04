Before Amaru pushes `{{branch}}`, the pull request must hold only your change. These files are not in the "files" you reported, so Amaru does not know whether they belong to it.

Files the branch adds, changes or deletes compared with `{{base}}`:

{{committed}}

New files in the worktree that are not committed:

{{untracked}}

Look at each one:

- When it belongs to the change, keep it (commit a new file that belongs) and list it in "files".
- When it does not, such as build output, logs, caches, scratch notes, or a file a tool changed on its own, take it out of the branch: rewrite your own commits so that the branch no longer changes it compared with `{{base}}` (for example: `git rm --cached <file>` for a new file, or `git checkout $(git merge-base {{base}} HEAD) -- <file>` for a changed one, then `git commit --fixup=<the commit that brought it in>` and `GIT_SEQUENCE_EDITOR=: git rebase -i --autosquash {{base}}`). Leave an uncommitted file where it is, or delete it when you no longer need it. Never commit it, and do not edit `.gitignore` only to hide it.

Keep the history linear on top of `{{base}}`, and finish every rebase you start. Report "files" again with every file of the change. Amaru takes out of the branch, itself, the files you still leave on it without listing them.
