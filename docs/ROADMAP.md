# Roadmap

**1.0.0** went out on 2027-01-02, on Linux, Windows and macOS, for GitHub; 1.0.1 on the same day. Signing in to GitLab and Bitbucket follows once it was tried there. The order below is that of the
work, not of releases. Code is written and reviewed first; it is built once, at the end. Tasks and their state are kept elsewhere.

## Waves

At most five agents at a time, reviewers included. Each part has an area; two parts never share a file at the same time. A wave starts when the public types it
uses are written and reviewed.

| Wave | Part | Area | Agent |
| --- | --- | --- | --- |
| 1 | types and errors | `crates/model`, workspace files | main session |
| 2 | running git, status, refs, log, worktrees (reading) | `crates/git` | git-engine |
| 2 | patches, words, chosen lines, colours | `crates/diff` | git-engine |
| 2 | sign-in flows, renewing | `crates/auth` | provider-api |
| 2 | credential store, trash, folders, opening, appearance | `crates/system` | platform-integration |
| 2 | Theme, fonts, controls | `app/qml/Theme.qml`, `app/qml/Controls` | qml-ui |
| 3 | writing operations and undo | `crates/git/src/operation` | git-engine |
| 3 | GitHub, GitLab, Bitbucket Cloud and Data Center | `crates/services` | provider-api |
| 3 | settings and state; watching | `crates/store`, `crates/watch` | rust-core |
| 3 | the helper for sign-in and SSH questions | `crates/helper` | platform-integration |
| 3 | window, title bar, menus, shortcuts | `app/src`, `app/qml/Window` | qml-ui |
| 4 | commands, events, workers | `crates/core` | rust-core |
| 4 | CI and packages | `.github`, `packaging` | release-engineer |
| 5 | changes, commit box, diff view | `app/qml/Changes`, `app/qml/Diff` and their bridge | qml-ui |
| 5 | history, comparing, rewriting | `app/qml/History` and its bridge | qml-ui |
| 5 | repositories, branches, worktrees, pull requests, toolbar | `app/qml/Repositories`, `app/qml/Branches` and their bridge | qml-ui |
| 5 | dialogs, settings, first start, banners | `app/qml/Start`, `app/qml/Settings` and their bridge | qml-ui |
| 6 | tests that cross parts, fuzzing, the app's tour | `tests`, `fuzz` | test-engineer |
| 6 | README, guide, changelog | `README.md`, `docs` | main session |

Every part is read by `code-reviewer`; `auth`, `services`, `helper`, `git`, `system` and the packages by `security-reviewer` too. The writer mends what
is found. The main session joins the parts and commits.

## Then

1. One build: formatting, clippy, all tests, then the app on the screen, on Linux; then on Windows and macOS.
2. The owner registers the app at the three services and signs in with test accounts; the live tests run through them.
3. The packages are installed and tried on the three systems.
4. The owner says to release.
