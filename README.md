# Asya for Git

A desktop client for Git repositories, for Linux, Windows and macOS. Its layout and flows are those of GitHub Desktop, and it works with GitHub, GitLab and
Bitbucket alike, and with every other Git remote.

**Status:** 1.0.0 is not released yet, so there is nothing to install. It runs on Linux, Windows and macOS, and is being tried with the three services.

![The changes of a repository, with two lines chosen for the next commit](docs/pictures/changes-dark.png)

## What it is made for

- Committing whole files, parts of them or single lines
- Branches, merging, rebasing, cherry-picking, squashing and reordering, each with a look at what would happen
- Stashed changes, tags, conflicts, and several worktrees side by side
- Pull requests and their checks at GitHub, GitLab and Bitbucket, company servers included
- Signing in only in the browser: it never asks for a token or a password
- Not losing work: what is discarded goes to the trash, and rewritten commits can be brought back
- Keyboard and screen reader, light and dark

It runs the real `git`, so your hooks, signing, LFS and SSH keys are used as in a terminal. No account is needed for work on your own computer. There is no telemetry, no
ads and no server of ours.

![The history, with the files and lines that a commit changed](docs/pictures/history-dark.png)

The [guide](docs/GUIDE.md) says how to work with it.

## Packages

Planned for the first release: Flatpak, AppImage, `.deb` and `.rpm` for Linux, `.exe` for Windows, `.dmg` for macOS. On Linux, Git 2.39 or newer has to be
installed; on Windows and macOS it comes along.

## Building from source

It takes a stable Rust (the version stands in `Cargo.toml`), a C++ compiler, Git 2.39 or newer and Qt 6.12 with Qt Declarative, Qt SVG and its private headers. On Linux the headers of
Wayland and XCB are needed too. `.github/workflows/ci.yml` names the packages for Fedora.

```
cargo build --release
cargo test --workspace
```

The crates below `crates/` need no Qt. How the packages are made stands in [packaging/README.md](packaging/README.md), how the code is laid out in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Licence

[GPL-3.0-or-later](LICENSE).

Git and the Git logo are either registered trademarks or trademarks of Software Freedom Conservancy, Inc., corporate home of the Git Project, in the United States and/or other
countries. Asya for Git is not affiliated with or endorsed by Software Freedom Conservancy, the Git project, GitHub, GitLab or Atlassian. All other names belong to their owners.
