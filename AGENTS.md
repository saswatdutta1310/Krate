# StackCrate engineering rules

Read docs/SPEC.md before any task.

## Scope
- Do only the task given. Stop when it is done.
- agy 1 edits crates/, migrations/, api/, load/, deploy/, .github/, root build files.
- agy 2 edits apps/web/, README.md, docs/ (not SPEC.md).
- If you need a change outside your area, or the spec is unclear, stop and ask.

## Shared main branch
- Everything is committed directly to main. Never create or switch branches.
- Another agent works in this same folder at the same time. Uncommitted changes
  outside your area are theirs. Do not edit, stage, format or delete them.
- Run format, lint and tests only for your own area.
- Stage new files by explicit path, then commit only your paths:
  git add <paths> && git commit -m "<message>" -- <paths>
- Never use git add -A, git add ., or git commit -a.
- Never use merge, pull, rebase, reset, restore, checkout, switch, stash, clean,
  revert or commit --amend. Never push.
- If git reports index.lock, wait and retry. Do not delete the lock file.
- To fix an earlier commit of yours, add a new fix commit.

## Commits
- Use the commit list in the task, in order. One logical change per commit.
- Conventional Commits: type(scope): imperative summary. Max 72 characters.
- Add a body only to explain why. Plain, factual English.
- No emojis, no filler words, no tool or assistant attribution, no trailers.
- Every commit builds and passes its tests. Tests go with the code they cover.
- No WIP commits, no history rewrite, no backdating.
- Never use --no-verify.
- If a planned commit would be empty or wrong, say so instead of padding.

## Code
- Money is i64 minor units plus a currency code. Never floats.
- No secrets in the repo. Provide .env.example.
- No unwrap or expect on request paths.
- No external call while a database transaction is open.
- Comments explain reasons, not what the line does.
- No dead code, placeholder TODOs or unused dependencies.

## Done means
Format, lint and tests pass for your area. Report: commands run with results,
commits made, anything not done, and any risk. Never claim a test passed without
running it.
