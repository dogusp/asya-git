# Packages of Asya for Git

`pins/` names every download with its checksum, `fetch.sh` fetches and checks them. Nothing here publishes anything.

| Package | Made by | Tested by |
| --- | --- | --- |
| `.deb`, `.rpm`, AppImage | `build-linux.sh <folder>` | `test-linux.sh <folder>/packages` |
| Flatpak | `build-flatpak.sh <folder>` | `test-flatpak.sh <folder>/packages` |
| Windows `.exe` | `windows/build.sh <folder>` | `windows/test.sh <folder> <logs>` |
| macOS `.dmg` | `macos/build.sh lay-out <folder>`, then `macos/build.sh pack <folder>/app.tar <other folder>` | `macos/test.sh <other folder> <logs>` |

The tests of the last three use the folders of whoever runs them, so they only run on a machine that is thrown away. All of it runs on GitHub with the
workflow `packages.yml`, by hand. What all packages for Linux have is in `share/`. Tests that need no build:
`python3 -I -m unittest discover -s packaging/tests`.

## A Mac of our own

The package for macOS can be built on the owner's Mac in place of GitHub's (2027-01-01), where a job may wait for long or end before a machine is free.
The variable `OWN_MACHINES` of the repository says so:

```bash
gh variable set OWN_MACHINES --body '{"macos-26": "asya-git-mac"}'
gh variable delete OWN_MACHINES   # everything at GitHub again
```

- Only the job that builds goes there, and only when `packages.yml` is started by hand. **A release is built at GitHub**, on a machine where nothing was before:
  what is signed can't come from a machine that lasts.
- The Mac runs [GitHub's agent](https://github.com/actions/runner) with that one label and none of the default ones. **It runs only while a package is
  built**, and is stopped afterwards. A job for an agent that is off waits for a day, so the variable goes at the same time.
- The agent has a home folder of its own, and its own Rust in it. It needs Xcode's command line tools, rustup, and Python 3.11 or newer first in the `PATH`
  (that of macOS is older).
- **A stranger must not get code onto it.** That no workflow of ours starts for a pull request is no protection: a pull request can bring a workflow of its
  own that names the label. What protects is GitHub's setting "Require approval for all external contributors" (Settings, Actions, General), which stays on,
  and that the agent is off. Never press "Approve and run" for a pull request that touches `.github/` while it runs. Look before starting it:

  ```bash
  gh api repos/dogusp/asya-git/actions/permissions/fork-pr-contributor-approval   # all_external_contributors
  ```

## The icon

A branch leaving the main line (the owner, 2027-01-01). The drawing is `share/io.github.dogusp.asya-for-git.svg`, square, drawn for 128 × 128, with only plain SVG.
`packaging/icons.py` makes the files of Windows and macOS from it, with thicker lines at 24 pixels and below, and they are committed: no build needs its tools.

| Package | File | Sizes |
| --- | --- | --- |
| Linux | `share/io.github.dogusp.asya-for-git.svg` | any |
| Windows | `windows/asya-for-git.ico` | 16, 20, 24, 32, 40, 48, 64, 256 |
| Windows, in notifications | `windows/asya-for-git.png` | 256 |
| macOS | `macos/asya-for-git.icns` | 16, 32, 128, 256, 512, each also at twice the size |

## Linux

One folder with the programs, Qt and the few libraries that not every computer has is built once on Rocky Linux 9 and wrapped three times. The window
uses private parts of Qt, which tie a build to one minor version, so no package uses the distribution's Qt. Git is always the one of the computer, 2.39
or newer. The program finds its libraries by a path inside of itself and no variable is set, so Git, hooks and editors never see one of ours.

Which package it is, for the notice of a new version, says one word in a file:

| System | File | Words |
| --- | --- | --- |
| Linux | `<program>/../share/asya-for-git/package` | `deb`, `rpm`, `appimage`, `flatpak` |
| Windows | `package.txt` beside the program | `windows` |
| macOS | `Contents/Resources/package.txt` | `macos` |

## Flatpak

Git, editors and terminals run at the host; the manifest says why, and each permission has its reason there. `flatpak/permissions.txt` is what the test
expects of the finished package: a permission more or less fails it. The list of the crates is made from `Cargo.lock` at each build. What the app does for it:

- **Git** is started as `flatpak-spawn --host --watch-bus --env-fd=8 --forward-fd=9 --unset-env=... --directory=<folder> /bin/sh -c <script> sh <count> [<name=value>...] <git> ...`
  (flatpak-xdg-utils 1.0.5 or newer; `crates/git/src/run/host.rs`). The environment goes through descriptor 8, each variable as `NAME=value` with a zero byte at its end, and
  not by `--env=`, which every user of the computer could read in the list of processes. Only a value that is not Unicode, a path, goes as an argument: the bus can't carry it.
- **The end of a run** is when the script closes descriptor 9, which Git does not get. `flatpak-spawn` itself can end, even with 0, while Git still writes at the host.
- **Variables that Git must not see** are taken out with `--unset-env=<name>`: the session at the host can have some, and an empty value is not the same as none.
- **To stop Git,** SIGINT: `flatpak-spawn` hands it to the whole group at the host, hooks included, and SIGTERM to Git alone. After five seconds the host is asked to kill
  the group, and its end is still awaited. Only if the app itself is killed nobody waits: with `--watch-bus` the group gets SIGINT then.
- **The helper** is named to Git by its path at the host: `app-path` in `/.flatpak-info`, then `/bin/asya-for-git-helper`. That path changes with each update, so
  it is read at every start. Its socket is in `$XDG_RUNTIME_DIR/app/<id>`, which is the same place on both sides.
- **Files for Git** (messages, lists, an index of our own) have to be where both sides see the same: in the repository, in `/tmp`, in `$XDG_RUNTIME_DIR/app/<id>` or in
  the app's own folder in `~/.var/app`.
- **Looking for Git** in `PATH` says nothing in here: `git --version` at the host does.

## Windows

`windows/build.sh` makes the program's resource (icon, version, `program.manifest`) and names it to `app/build.rs` in `ASYA_FOR_GIT_WINDOWS_RESOURCE`. The installer
is for one user, without an administrator, into `%LOCALAPPDATA%\Programs\asya-for-git`. An update removes what only the old version had, and refuses a folder with
other files. Removing it asks whether settings and sign-ins go too (`/REMOVEDATA` without a window); repositories are never touched. Nothing is signed.

**The command `asya-for-git`** is `bin\asya-for-git.exe` (`crates/launcher`), and the installer adds `bin` to the user's `PATH` in the registry. Only the command is in that folder: with
`{app}` itself in the `PATH`, other programs would find our Qt and our Git. `App Paths` is no way, since neither `cmd` nor PowerShell looks there. The
app belongs to no console, so the command starts it apart from the terminal, without any handle of it, and ends; `--version` it waits for and prints. It can be started in a stranger's
folder, so Microsoft's runtime is linked into it and Windows looks for its libraries in System32 only; `test.sh` reads both from the file. What the installer keeps to:

- The type of the value and every other entry stay letter by letter. A value that is no text, or that can't be read, is left alone, and so is one that would be longer than 2047
  letters, which Windows' dialog for it does not take. The log of the installer says so.
- It is added once. `HKCU\Software\asya-for-git`, `FolderInPath`, says that it was: who took it out does not find it there again after an update, and an installation that was
  interrupted is made good by the next one.
- Removing takes out this one entry, and a value that held nothing else. Windows is told both times (`ChangesEnvironment`), so a terminal that is opened afterwards knows it.

## macOS

One app for both kinds of Mac. `lay-out` builds, `pack` signs, so a certificate is never where code of others is built. Everything is in the hardened runtime. With
`IDENTITY` and `NOTARY_KEY` Apple checks it; without them it is signed "ad hoc" and needs one exception (`without-certificate.entitlements`), and the image has a text
that says how to open it. An app from the Mac's Finder has a short `PATH`, so the app asks the user's shell for theirs (`crates/system/src/login.rs`, docs/ARCHITECTURE.md §5).

**The command `asya-for-git`** is the script `macos/asya-for-git`, in the app under `Contents/Resources/bin`. The user installs it from the menu: the app links it into the first of
`/usr/local/bin`, `~/.local/bin`, `~/bin` and `/opt/homebrew/bin` that is in their `PATH` and can be written to. It asks for no password: where every one of them needs an
administrator, as on a new Mac, it gives the line with `sudo` to copy. What is there and not ours stays. An app that still runs from the disk image says to move it first.
Dragging the app to the trash leaves the link, which then leads nowhere.

## Licences

`licences.py` collects the texts anew for each package, into the folder `licences` in it (Flatpak: `share/licenses/<id>`), so no list can be out of date and none is in the
repository. Each part stops the package when a text is missing:

| What | Where its text is from | It stops when |
| --- | --- | --- |
| Rust crates | `cargo metadata --locked` for the targets of the package, and the files in each crate | a crate brings no text and is not in `licences/crates-without-text.txt`, or `deny.toml` doesn't allow its licence |
| Rust's own library | `COPYRIGHT-library.html` of the Rust that builds | that file is not there |
| Qt | its own lists (SPDX) and its source; under the LGPL 3, as shared libraries | a licence that the lists name has no text |
| Git on Windows | `licences/mingit.txt`: every part of MinGit with its text and its source | a part is new or gone, or a text is |
| Git on macOS, Git LFS | their source, with what Git LFS has of others, and Go's library | the texts are not where they were |
| Libraries from Rocky Linux | their packages (`linux/lay_out.py`) | one has no text |
| Start of the AppImage | `licences/linux/runtime` | by hand, with a new version in `pins/appimage-tools.txt` |
| Fonts, icons | `app/resources/fonts/LICENCE.txt`; the icons are our own | |

Under the GPL and LGPL the source is offered as well: on the release page, beside the packages (`release.py`, `pins/*-sources.txt`), and `licences/SOURCES.txt`, which every
package has, says where.

A small script and not `cargo-about`: the texts of crates are the smaller half of it, it needs nothing to be installed in the four places where packages are made, it works without
a network, and it never puts a general text, without the names of the authors, in the place of one that is missing.

The list for all systems, as CI makes it at each run, once there is a `Cargo.lock`:

```
python3 -I packaging/licences.py crates target/licences x86_64-unknown-linux-gnu x86_64-pc-windows-msvc aarch64-apple-darwin x86_64-apple-darwin
```

The About window (`app/src/bridge/about.rs`) reads the files beside the program when somebody chooses one. A build from source has only our licence and that of the fonts
inside, and says how the list is made.

## Releasing

Only on the owner's word. What the owner makes once, on GitHub, in this order: first the environment `release`, only for tags `v*`, with the owner as its reviewer;
then the variable `RELEASES_ENABLED` = `true`. GitHub makes an environment that is missing by itself, without any rule and without a word. In that environment, and only there, these secrets, all optional:

| Secret | What |
| --- | --- |
| `MACOS_CERTIFICATE` | the "Developer ID Application" certificate with its key, a `.p12` in base64 |
| `MACOS_CERTIFICATE_PASSWORD` | the password of that file |
| `MACOS_IDENTITY` | its name, as `security find-identity` shows it |
| `NOTARY_KEY`, `NOTARY_KEY_ID`, `NOTARY_ISSUER` | a key of App Store Connect: the text of the `.p8`, its id, its issuer |

Then for each release:

1. `newer.py` says nothing of security, and `ci.yml` and `ports.yml` passed for the commit; the second may have to be started by hand.
2. `Cargo.toml`, `Cargo.lock`, a section `## [X.Y.Z] - <day>` in `CHANGELOG.md` and the newest entry of the AppStream data name the version:
   `release.py check vX.Y.Z`.
3. The owner makes the tag `vX.Y.Z` and starts `release.yml` on it. It builds and tests everything and leaves a draft with the packages, the source of what they
   carry and `SHA256SUMS`.
4. The files of the draft are installed and tried on Linux, Windows and a Mac. Then the owner publishes it.

The app's own look for a new version can rely on `https://api.github.com/repos/dogusp/asya-git/releases/latest`, which never shows a draft, on tags of the form
`vX.Y.Z`, and on the names of the files in `release.py`.

## The Git we ship

On Windows and macOS only (`git.sh`). Both are of the same version, and `pins/git-sources.txt` is what a release offers as their source.

| | Windows | macOS |
| --- | --- | --- |
| From | MinGit of Git for Windows, whole, and Git LFS | dugite-native for both kinds of Mac in one, without Git Credential Manager |
| In the package | `git\` beside the program | `Contents/Resources/git/` |
| Program | `git\cmd\git.exe`, which finds the rest itself | `bin/git` |
| `GIT_EXEC_PATH` | not set | `libexec/git-core` |
| `GIT_TEMPLATE_DIR` | not set | `share/git-core/templates` |
| `GIT_CONFIG_SYSTEM` | not set | `etc/gitconfig` |

A new version: change `git-windows.txt`, `git-macos.txt` and `git-sources.txt` together, copy MinGit's `etc/package-versions.txt` to
`pins/mingit-parts.txt`, and look for parts under the GPL whose version changed. A security release of Git is followed by one of ours.

`newer.py` says when one of Git for Windows, dugite-native, Git LFS, Qt or Rust is out (Rust: `rust-toolchain.toml` and `linux/Containerfile` together). It ends with 3 when a security hole is known that ours may have, and the release
workflow stops at that. Nobody starts it by itself between releases.
