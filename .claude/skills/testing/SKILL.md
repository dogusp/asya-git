---
name: testing
description: "How Asya for Git is tested: unit, real repositories, recorded fixtures, property and fuzz tests, QML tests, live tests, the running app on three systems. Read before writing tests or claiming that anything works."
---

# Testing

Nothing is done until it ran. Report real results, with the output when something fails.

| Layer | What |
| --- | --- |
| Unit | each crate's logic; no network, no Qt |
| Repositories | the engine against the real `git` in temporary repositories (the `git-engine` skill lists the cases) |
| Remotes | push, pull, fetch and clone against a bare repository on the disk and a local HTTP server that asks for sign-in |
| Fixtures | service clients against recorded, scrubbed answers |
| Property | invariants with random input: parsing, partial staging (staged and unstaged parts make the whole again) |
| Fuzz | every parser of untrusted input |
| QML | controls and views with stand-ins |
| Live | the real services, test accounts only, `#[ignore]`d and behind `ASYA_GIT_LIVE=1` |
| App | the built app, used by mouse and by keyboard only, light and dark, on Linux, Windows and macOS |

The commands are added here with the code they run.

## Rules
- Agents write tests and run none; the main session runs them in the one build, when everything is written (`CLAUDE.md`).
- Complete: every branch, every error path; empty, huge, malformed, offline, cut off in the middle, disk full, cancelled.
- A test never touches the user's own repositories, Git configuration, SSH keys, credential store or accounts.
- Live tests create what they need under a test account, check it at the service and clean up. Without a test account, the part is **not
  done** and its task stays open.
- Tests that open the app show it on this computer's screen; CI runs them hidden.
- A test runs once; no loops, no load. Never weaken, ignore or delete one to make it pass.
