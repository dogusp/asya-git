---
name: git-engine
description: "How Asya for Git runs the git program without losing work: commands, output formats, environment, partial staging, undo, locks, tests. Read before writing anything that reads or changes a repository."
---

# The Git engine

The engine runs the real `git` program (decision of 2026-12-31). Check every command, flag and format below in Git's documentation for the
oldest version we support before using it.

## Never lose work
- Before an operation, know what it can overwrite: changes in the working tree, untracked files, commits no branch holds, stashes.
- Discarded files go to the system's trash, as in GitHub Desktop; if that fails, the user is asked again, never passed over.
- Undoing a commit keeps its changes in the working tree. A rewrite of history leaves the old commits reachable by the reflog.
- Changing branch with open changes asks: leave them here (stash) or bring them along.
- Force push only as `--force-with-lease`, with the expected commit named, and only after a question.
- A merge, rebase, cherry-pick or revert that stops on a conflict is a state that is shown, continued or aborted, also when it was
  started in a terminal or before the app was closed.
- Git's own files under `.git` are changed by `git` alone, never by us. A lock is never removed without the user's word, with one
  exception: git of ours was ended hard and the lock bears its number (`crates/git/src/run/left.rs`).

## Running it
- An argument list, never a shell. `--` before paths, `--end-of-options` before revisions from outside where the command has it.
- `GIT_TERMINAL_PROMPT=0`, so that nothing waits for a terminal; credentials through a helper of ours, never in URLs or arguments.
- `LC_ALL=C` for output that is read; no pager, no colour. Reads in the background use `--no-optional-locks`.
- One writing operation at a time per repository. Everything can be cancelled; the end of `git` is awaited, its error output kept.
- Hooks, LFS, signing and the user's configuration work as in the terminal; `--no-verify` only when the user chose it.

## Reading its output
- Only formats made for programs: `status --porcelain=v2 -z`, `for-each-ref --format`, `log -z --format`, `diff --raw -z`,
  `cat-file --batch`. Never sentences meant for people, except to explain a failure, and then with the full text at hand.
- Paths are bytes and may not be UTF-8; file contents have encodings and line endings of their own. Both survive a round trip.
- Partial staging makes a patch for `git apply --cached`: a file without a last newline, CRLF, renames, mode changes and new or
  deleted files each have a test.
- Huge things are limited and said so: long lines, big diffs, binary files, long histories.

## Tests
Real repositories in a temporary folder, with `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_NOSYSTEM` shutting out the user's configuration, fixed
names and dates. Cases: empty repository, detached HEAD, submodules, worktrees, sparse and shallow clones, LFS, SHA-256, names with spaces,
newlines and other scripts, names that differ only in case.
