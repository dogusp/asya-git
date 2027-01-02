# Guide

How to work with Asya for Git. It helps to know GitHub Desktop or the `git` program, but neither is needed.

> This version signs in to GitHub. What the guide says of signing in to GitLab and Bitbucket, and of their pull requests and checks, comes with a later version. Until then their
> repositories work with the SSH keys or the credential helper you have.

On a Mac, press `Cmd` where this guide says `Ctrl`.

## Install

The packages are on the [release page](https://github.com/dogusp/asya-git/releases/latest).

| System | Package | |
| --- | --- | --- |
| Linux | `.deb`, `.rpm`, AppImage or Flatpak | Uses the Git of your computer, 2.39 or newer. If it is missing, install your system's package `git`. |
| Windows | `.exe` | Installs for you alone, without an administrator. Git and Git LFS come with it. If the installer is not signed, Windows may stop it at first: "More info", then "Run anyway". |
| macOS | `.dmg` | Git comes with it. If the package is not signed, a text in the image says how to open it. |

Uninstalling never touches your repositories. On Windows you are asked whether settings and sign-ins go too.

## First start

Choose a service to sign in to, or "Continue without signing in". Then give the name and email address that your commits carry; everybody who sees a commit
sees them too. What Git already knows is filled in.

You need no account for work on this computer, nor for a remote that your own Git already reaches, for example with an SSH key.

## Sign in

Settings, Accounts. Signing in happens **only in your browser**:

- **GitHub** shows a code of eight characters, which is copied when you open the browser. Paste it only on the page that opens, and give it to nobody who asks for it.
- **GitLab and Bitbucket** ask you in the browser whether you allow it. Then you can go back to the app.

The app never asks for your password at a service, an API token or an app password. If something does, it is not this app. The sign-in is kept in the password store of
your system. If there is none, or it is locked, the sign-in lasts until you close the app, and the app says so.

On a Mac, macOS can ask for the password of your Mac after an update: the new version wants to use the sign-in that the old one saved. That window is from macOS, and the app never sees
what you type there. "Always Allow" ends it until the next update. If you choose "Deny", sign in again.

### Repositories of an organization at GitHub

GitHub shows the repositories of most organizations only after the organization has allowed Asya for Git. Until then they are missing in the list for cloning, the organization is missing
among the owners for publishing, and fetching, pulling and pushing with your sign-in can fail with "There is no such repository". Choose "Allow an organization" below the list. On the page that opens, press
"Grant" beside an organization you own, or "Request" to ask its owners. The list is asked for again when you come back to the app. With an SSH key you need none of this.

### With an SSH key

Remotes that begin with `git@` or `ssh://` use the SSH keys of your computer, as in a terminal. What SSH wants to know, it asks in a window:

- **"Connect to this server?"** Your computer does not know the server yet. Compare the fingerprint with the one the server's owner publishes;
  [GitHub](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/githubs-ssh-key-fingerprints), GitLab and Bitbucket have a page for it. Connect only if it is the same.
- **"Unlock your SSH key"** is for the passphrase you gave the key. "Remember it" keeps it in the password store of your system.
- A security key has to be touched or needs its PIN, and a server of your own can ask for your password there. GitHub, GitLab and Bitbucket never ask for a password or token this way.
  At a server where you are signed in, the app passes no password on either: use a key there, or the address that begins with `https`.

Such a window takes keys and clicks only after a moment without any, so that nothing you typed elsewhere ends up in it.

If you close a window that asks something, the answer is no: SSH goes on without it, mostly the push, pull or clone then ends, and your work stays as it is. "Touch your security key" and
what SSH only has to say have nothing to answer: closing them hides them, and SSH goes on waiting. To stop it, stop the push, pull or clone.

### A server of your own

For GitHub Enterprise Server, your own GitLab or Bitbucket Data Center, an administrator registers the app **once** at the server. Choose the kind
of server below the three services and type its address, which has to begin with `https`.

| Server | What the administrator registers | What you type |
| --- | --- | --- |
| GitHub Enterprise Server | an OAuth app with the device flow switched on | its id |
| GitLab | an application that is not confidential, with the callback address the form shows, and the scopes `api` and `write_repository` | its id |
| Bitbucket Data Center | an application for incoming sign-ins (OAuth 2), with the callback address the form shows, and the permissions to write repositories and to administer projects | its id and its secret |

The secret at Bitbucket Data Center belongs to the application, not to you, and is the same for everybody there. Its administrator also has to

- allow a callback address with `http`. It leads to your own computer and never leaves it;
- choose how long the secret lasts: it ends after 90 days unless a longer time is chosen. After that, everybody signs in once more with the new one.

The form says the same to the administrator, below the address. Each server has a callback address of its own, so copy the one from the form.

### Sign out

Settings, Accounts, "Sign out". The sign-in is deleted from this computer. At GitLab it is withdrawn as well; at GitHub and Bitbucket you can withdraw the
permission on the service's own page.

## Your first repository

| You want | Menu | |
| --- | --- | --- |
| one from the internet | File, Clone repository, `Ctrl+Shift+O` | Choose from your repositories or type an address. `owner/name` means GitHub. |
| a new one | File, New repository, `Ctrl+N` | It begins with a first commit. |
| one that is on this computer | File, Add local repository, `Ctrl+O` | Nothing in the folder is changed. You can also drop its folder, or a file in it, on the window. |

Clones go to the folder `Git` in your home folder unless you choose another.

Several folders that you drop together all go into the list, and the first one opens. A folder on another computer, `\\nas\boats`, can't be dropped: choose it with File, Add local
repository. One on a network drive with a letter of its own can.

**"Do you trust this repository?"** A repository can name programs that Git would start: hooks, filters and others. They are listed before any of them runs.
Your yes counts for exactly these. If one of them changes, you are asked again. Cancel if you don't know where the repository comes from.

**To publish** a repository that is only here, press "Publish repository" in the toolbar. It becomes private unless you choose otherwise.

### From the terminal

`asya-for-git` brings the window to the front, `asya-for-git <folder>` opens a repository, and `asya-for-git https://…` offers to clone one. The terminal is free again at once.

| System | The command |
| --- | --- |
| `.deb`, `.rpm` | is there |
| Flatpak | `flatpak run io.github.dogusp.asya-for-git <folder>` |
| AppImage | the file itself, with the folder after it |
| Windows | is there in every terminal that you open after the installation. The installer adds its folder to your `PATH`, and uninstalling takes it out again. If your `PATH` would then be longer than the 2047 letters that Windows' own dialog takes, it is left alone: make room and add `%LOCALAPPDATA%\Programs\asya-for-git\bin` yourself. |
| macOS | choose "Install the command asya-for-git…" in the menu File once. If it needs an administrator, the app gives you the line for the terminal instead. |

## Changes and commits

"Changes" (`Ctrl+1`) lists what differs from the last commit. Write a summary and press the button below it, or `Ctrl+Enter`.

**Only some files:** clear the check box of a file that should stay out. It stays out of the next commits too, for as long as the app runs.

**Only some lines:** in the diff,

- click or drag over the line numbers to take single lines in or out;
- click the narrow bar beside them for the whole part;
- with the keyboard, `Space` does a line and `Shift+Space` a part.

The check box of the file then shows that only some of it is included. What you leave out stays in your file.

**Files that never belong in a commit,** such as `.env`: right click the new file and choose "Ignore this file". That writes it into `.gitignore`. It works for files that
Git does not know yet; what is in a commit already stays there.

The button with the options below the message changes the last commit, leaves out hooks, signs off or allows an empty commit.

## Undo, and where discarded work goes

After most things you do, a banner has an "Undo". It is there until your next action.

| What you did | Where the work is |
| --- | --- |
| Discarded files | In the trash, on Windows the Recycle Bin. The banner can bring back what was staged of them, not the files. |
| Discarded lines | The whole file, as it was, is in the trash. |
| No trash, for example on some network drives | You are asked again before anything goes for good. |
| Undid a commit | Its changes are in your files again, its message in the box. |
| Amended, squashed, reordered, rebased | "Undo" in the banner brings the old commits back, if the branch has not moved and nothing is uncommitted. |
| Gave up a merge or rebase | Everything is as it was before it began. What you had solved goes. |
| Solved a conflict | While the same merge waits it can be taken back with "Bring something back…", the last one first. |
| Deleted a worktree | Its folder is in the trash. |

**When the banner is gone:** Repository, "Bring something back…" lists the last 20 things that were done in this repository. What nothing newer came after can be taken back. For
all others "Look at what was kept" shows the commits and files from before: a commit comes back as a new branch, a file as a copy, and neither replaces anything.

The same states can be seen in a terminal:

```
git for-each-ref refs/asya-for-git/undo
```

## Branches

Open the list with `Ctrl+B`, make a branch with `Ctrl+Shift+N`.

If you switch with changes that are not committed, you choose: leave them on this branch, where they wait under "Stashed changes", or bring them along. Each branch
holds one such stash, and before a second one replaces it you are asked.

Merge (`Ctrl+Shift+M`), squash and merge (`Ctrl+Shift+H`) and rebase (`Ctrl+Shift+E`) first show what would happen, conflicts included.

In "History" (`Ctrl+2`), right click a commit to change its message, squash, revert, cherry-pick, tag or reset. `Alt+Up` and `Alt+Down` move it.

A new tag goes to the remote with your next push of a branch that has its commit. While there is nothing else to send, the button for the remote offers the tags that are only here; if
commits come along that this remote does not have yet, you are asked first. One that was made in the terminal or long ago is sent with "Push the tag" in the menu of its commit.

The last button of the toolbar always names the next step with the remote: fetch, pull, push or publish. After you changed commits that were pushed it says "Force push". That replaces
commits at the remote; you see which ones first, and it is refused if somebody pushed since. It is not offered over commits of other people that you pulled and then undid here.

## Large files

Services refuse files over about 100 MB, and every version of a large file stays in the history. [Git LFS](https://git-lfs.com) keeps such files beside it. Right click a changed
file and choose "Keep this file in Git LFS", or all files with its ending, and commit `.gitattributes` with it. This counts from the next commit on: what was committed before stays as it is.
Other files with that ending that are in the repository already are not changed either, and you are told how many there are. Each goes to Git LFS when you change and commit it the next
time; until then Git may show one as changed after something only touched it.

Git LFS keeps files whole: if you had chosen only some lines of a file, choose it again. If you have a `pre-push` hook of your own, add the line `git lfs pre-push "$@"` to it first; until
then the app changes nothing, because the contents would never reach the server. With Husky that is the file `.husky/pre-push`. If your hooks are in a folder outside of `.git`
(`core.hooksPath`), make a `pre-push` with this line there, and make it executable. Each push from the app sends the contents of large files first, whatever your hooks do; the line is for pushes from the terminal.

"Get large files" in the menu "Repository" fetches those that are missing here. On Linux install the package `git-lfs`; on Windows and macOS it comes with the app.

## Worktrees

A worktree is a second folder of the same repository with another branch checked out, so that you can work on two things at once. All of them share commits, branches and stashes.

Make one with `Ctrl+Shift+W` and go from one to the other with the "Worktree" part of the toolbar. A branch can be in one worktree at a time. Before one is deleted you
are told how many files in it are not committed. If you don't use worktrees, Settings, Appearance hides them from the toolbar.

## Pull requests

At GitLab they are called merge requests. You have to be signed in to the service.

- **Begin one:** push your branch, then `Ctrl+R`. The service's page opens in your browser, where you finish it. `Ctrl+Alt+P` shows the commits and files first.
- **Look at one:** `Ctrl+B`, "Pull requests". A click checks its branch out. Its menu has the checks.
- **No permission to push?** The app offers a fork: a copy at the service that belongs to you.

When checks of your pull requests fail, or somebody reviews or comments, you get a notification. Settings, Notifications switches that off.

## Conflicts

If two sides changed the same lines, the merge or rebase stops and waits. Nothing is lost, also if you close the app. "Solve conflicts…" in "Changes" opens
the list again. For each file in it:

1. "Open in the editor", decide what stays, and delete the lines with `<<<<<<<`, `=======` and `>>>>>>>`. Or take one side as a whole with the buttons.
2. Save.

When all are solved, go on. "Give it up" puts everything back to before it began. You can also solve it in a terminal; the app follows.

## Settings

`Ctrl+,`. A change counts at once; only name and email have a button to save.

| Page | What is there |
| --- | --- |
| Accounts | who is signed in |
| Integrations | your editor and terminal, or a command of your own |
| Git | name, email, the first branch of new repositories, which Git is used |
| Appearance | light or dark, text size, how diffs look |
| Notifications, Prompts | what you are told and asked |
| Advanced | fetching now and then, new versions, a detailed log |
| Accessibility | underlined links, marks in the diff, motion |

Repository, Repository settings has what counts for one repository: remotes, ignored files, another name and email, and which account it uses.

## Shortcuts

`F1` shows all of them. The ones to know first:

| Keys | |
| --- | --- |
| `Ctrl+1`, `Ctrl+2` | Changes, History |
| `Ctrl+T`, `Ctrl+B`, `Ctrl+Alt+W` | repositories, branches, worktrees |
| `Ctrl+G`, `Ctrl+Enter` | go to the summary, commit |
| `Ctrl+P`, `Ctrl+Shift+P` | push, pull |
| `Ctrl+F` | search in the diff |
| ``Ctrl+` ``, `Ctrl+Shift+A` | open in the terminal, in the editor |
| `F6`, `F10` | go to the next part of the window, to the menus |

## Where settings and logs are

| | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Settings | `~/.config/asya-for-git` | `%LOCALAPPDATA%\asya-for-git\config` | `~/Library/Application Support/asya-for-git/config` |
| What it remembers | `~/.local/state/asya-for-git` | `%LOCALAPPDATA%\asya-for-git\state` | `~/Library/Application Support/asya-for-git/state` |
| Log | `~/.local/state/asya-for-git/logs` | `%LOCALAPPDATA%\asya-for-git\logs` | `~/Library/Logs/asya-for-git` |

On Linux other folders count if `XDG_CONFIG_HOME` or `XDG_STATE_HOME` say so; in a Flatpak they are below `~/.var/app`. Sign-ins are in none of these files.

## What the app reaches on its own

- the remotes of the repository that is open, about once an hour, to see new commits. Settings, Advanced switches it off;
- the services you are signed in to: pull requests, checks and pictures of people;
- once a day the page of this project at GitHub, for a newer version. Settings, Advanced switches it off, and nothing about you is sent.

Nothing else. There is no server of ours, and nobody counts what you do.

## When something fails

The message says what happened and what became of your work. "Details" has Git's own words, and "Copy details" copies them.

| What you see | What to do |
| --- | --- |
| Git is missing or too old | Install Git 2.39 or newer, then "Look again". Settings, Git can name another one. |
| You are asked to sign in again | The service ended the sign-in. Your repositories and changes are still here. |
| A hook refused the commit | Its words stand in the commit box. Mend what it names, or leave out hooks in the options of this commit. |
| The remote has commits that are not here | Pull first, then push. |
| The key of an SSH server has changed | Ask whoever runs the server. The app does not accept the new key for you, since somebody could stand in between. |
| Another program is working in the repository | Wait until it is done. If it crashed, the app shows how old its lock is and can remove it. |
| A hook, `gpg` or another program is not found, but in a terminal it is | On Linux the app has the `PATH` of your session. What stands only in `~/.bashrc`, as nvm writes it, is not in it: put the line into `~/.profile` or a file in `~/.config/environment.d`, then sign out and in. On a Mac the app asks your shell for its `PATH`, and the log says when that failed; quit the app and start it again after a change. On Windows, start the app again after you changed `PATH`. |
| The folder of a repository is missing | Find it again, clone it again, or take it from the list. |

To report a problem, use Help, Report a problem. Help, Show logs opens the folder of the log, which by default names none of your files, branches or addresses. The
detailed log (Settings, Advanced) does, so read it before you send it. It never has a password or a token in it.
