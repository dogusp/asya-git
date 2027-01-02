---
name: release
description: "How Asya for Git is versioned, built in CI, packaged and released for Linux, Windows and macOS. Read before changing CI or preparing a release."
---

# CI and releases

`packaging/README.md`, "Releasing", has the steps; 1.0.0 and 1.0.1 went out by them on 2027-01-02.

## CI
- On every push to `main`, never for a pull request: formatting, clippy with `-D warnings`, all tests, `cargo deny`, on all three systems.
- A red CI is mended before anything else.

## Who releases
Only the owner decides. Without their word: no tag, no GitHub release, nothing published. Everything else can be prepared.

## Trying a release
The very files that will go out are installed as a user does, started, used, updated over the version before and removed: on this computer,
in a Windows virtual machine of this project's own, and on the owner's Mac. Then once more with what the release page gives. What could not
be tried is named in the release notes.

## Versions
Semantic Versioning, one version for the workspace; `CHANGELOG.md` in the form of Keep a Changelog, in words for users.

## Packages
- Linux: `.rpm`, `.deb`, AppImage, Flatpak (never submitted to Flathub). Windows: `.exe`. macOS: `.dmg`. All on GitHub, with SHA-256
  checksums and the licences of what they carry.
- Git comes with the Windows and macOS packages, and Git LFS with it; on Linux it is a dependency. How the AppImage and the Flatpak reach
  Git, the user's SSH agent and editor is decided in ARCHITECTURE.
