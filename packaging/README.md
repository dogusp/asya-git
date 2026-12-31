# Packages of Asya for Git

`pins/` names every download with its checksum, `fetch.sh` fetches and checks them. Nothing here publishes anything.

| Package | Made by | State |
| --- | --- | --- |
| `.deb`, `.rpm`, AppImage | `build-linux.sh <folder>`, tested by `test-linux.sh <folder>/packages` | written |
| Flatpak, Windows `.exe`, macOS `.dmg` | | not written; `git.sh`, `qt.sh` and the pins for them are |

What all packages for Linux have is in `share/`. Tests that need no build: `python3 -I -m unittest discover -s packaging/tests`.

## The icon

It is not here yet, and `build-linux.sh` stops without it: `share/io.github.dogusp.asya-for-git.svg`, square, drawn for 128 × 128, with only plain SVG
(no text, no linked pictures). It has to be readable at 16 pixels.

| Package | File | Sizes |
| --- | --- | --- |
| Linux | `share/io.github.dogusp.asya-for-git.svg` | any |
| Windows | `windows/asya-for-git.ico` | 16, 20, 24, 32, 40, 48, 64, 256 |
| macOS | `macos/asya-for-git.icns` | 16, 32, 128, 256, 512, each also at twice the size |

## Linux

One folder with the programs, Qt and the few libraries that not every computer has is built once on Rocky Linux 9 and wrapped three times. The window
uses private parts of Qt, which tie a build to one minor version, so no package uses the distribution's Qt. Git is always the one of the computer, 2.39
or newer. The program finds its libraries by a path inside of itself and no variable is set, so Git, hooks and editors never see one of ours.

`<program>/../share/asya-for-git/package` has one word, `deb`, `rpm` or `appimage`: which package it is, for the notice of a new version.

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
