`{{base}}` moved on since your branch was last based on it, and `{{branch}}` no longer applies cleanly on top of it. Rebase it now: run `git rebase {{base}}`, resolve every conflict keeping the intent of both sides, and `git rebase --continue` until the rebase is done. Then build and run the tests that cover the code that conflicted.

Never merge `{{base}}` into the branch, and never leave the rebase unfinished. Amaru pushes the rebased branch for you.
