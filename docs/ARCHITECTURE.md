# Architecture

The plan the code follows. When the code and this file disagree, one of them is wrong: mend it in the same change. "To verify" marks what
was not yet read at its source or tried; whoever builds that part verifies it, and replaces the mark with the finding and its address.

## 1. Goals that shape every decision

1. **The user's work is never lost** (§5). This wins over every other goal.
2. **A native client for Linux, Windows and macOS**, the same product everywhere, all three in 1.0.0.
3. **Fast.** Targets, measured before the release: the window with the last repository within 1 second; a status of 100 000 files stays usable;
   100 000 commits and a diff of 50 000 lines scroll at the display's rate; no work at all while nothing changes.
4. **Safe with strangers' repositories** (§6).
5. **Works without any account.** Services add to it; nothing local waits for the network.

## 2. Languages and the boundary

| Layer | Language | Owns |
| --- | --- | --- |
| Core | Rust, edition 2024, stable | every rule and every piece of state |
| Bridge | Rust with `cxx-qt` | Qt objects and list models that show the core to QML |
| Interface | QML (Qt Quick) | drawing and input |
| Shims | C++ | only what Qt offers no other way to reach: window frame, system menu bar |

QML decides nothing. The core knows nothing of pixels.

## 3. The workspace

Package names are `asya-for-git-<crate>`; the program is `asya-for-git`.

| Path | Owns | May use |
| --- | --- | --- |
| `crates/model` | plain types, no I/O: repository, branch, commit, change, diff, stash, worktree, remote address, operation, pull request, check, account id, errors | nothing of ours |
| `crates/diff` | pure functions: reading patches, changed words, building the patch of chosen lines, hidden characters, language colours | model |
| `crates/git` | the engine: finding and running `git`, reading its output, every operation on a repository | model, diff |
| `crates/auth` | the browser flows, renewing, who is signed in where | model, system |
| `crates/services` | one interface and its clients: GitHub, GitLab, Bitbucket Cloud, Bitbucket Data Center | model, auth |
| `crates/system` | what each system does its own way: credential store, trash, opening links, editors, terminals, file managers, notifications, light and dark, folders, one running program, the `PATH` of the user's shell, the command for the terminal | model |
| `crates/watch` | watching a working tree and its Git folder, as calm "something changed" events | model |
| `crates/store` | settings and state on disk (§9) | model |
| `crates/helper` | the small program `asya-for-git-helper` that `git` and `ssh` ask for a sign-in or an answer (§7) | model |
| `crates/launcher` | the command `asya-for-git` in a terminal of Windows: a small program that starts the app and gives the prompt back. Only the package for Windows has it | nothing of ours |
| `crates/core` | the facade: commands in, events out; the only way from the app to a repository or a service | all of them |
| `app` | window, bridge, QML, fonts, icons | core, model; `store` and `system` for what exists before a repository is open: window, look, start and end |

`crates/` builds and tests without Qt. Only `core` joins `git` and `services`; those two never know each other. A crate reaches another
only through its public types, and no crate offers a "raw" way around its rules.

`core` is the only way from the interface to a repository or a service. It has no Qt. Everything that reaches outside comes in through `Parts`, so tests can replace it.
`crates/core/README.md` says for each screen what it calls and hears.

## 4. Threads, commands and events

- Qt's main thread draws. Tokio runs everything else on its own threads.
- Status, history, diffs, services and watching never wait for each other.
- Long lists are windows onto the core: the model asks for the rows near the viewport.
- Leaving a repository cancels its reads, never a write.
- **What writes** goes through `asking::work`, or `running::begin` without an object of the interface. A window over such work does not close but says what runs; stopping is by
  the token and is awaited. Only after the window is gone, at the end of a session, there is a limit of 10 s. The dialog promises that changes and commits stay, so every write
  has to stop in an orderly way.
- What changes a repository is a `Command` with `words()`. Each open repository runs one at a time, to its end even if the asker is gone; only its stop token ends it early.
- Reads are async methods beside it. One that was on its way when a command ended is asked again. Looks at the status are numbered, and an older one never replaces a newer one.
- What the user must decide comes back as data, and the command runs again with the answer. What was kept or not replaced comes as a note that is always shown.
- News is one `Event` through one callback and says what changed, not its value. Background work opens no dialog and stops when the repository is left.

## 5. The Git engine

**The program.** `git` 2.39 or newer (`merge-tree --write-tree` needs 2.38; Debian 12 has 2.39). Order: the user's choice in the settings,
the one shipped with the app on Windows and macOS, `PATH`. An older one is told plainly, with what to do. What each system and package has:
to verify by `release-engineer`.

**One way to run it.** `git::run` is the only place that starts `git`: an argument list, never a shell; a fixed environment
(`GIT_TERMINAL_PROMPT=0`, Git's words in English by `LC_MESSAGES`, the letters the user's own, no pager, no colour, our helper as `GIT_ASKPASS` and `SSH_ASKPASS`), the user's
own environment otherwise. Values from outside have types of their own (`RefName`, `Revision`, `RepoPath`, `RemoteName`) that can only be made
by checking them, so an unchecked string can't become an argument. `--` before paths, `--end-of-options` where the command takes it.

**Where the user's programs are** (2027-01-02, `crates/system/src/login.rs`). What Finder and the Dock start has only `/usr/bin:/bin:/usr/sbin:/sbin`, so hooks, `gpg`, filters
and credential helpers of Homebrew or nvm would not be found. On a Mac the app asks the user's shell, once in each start, as GitHub Desktop and VS Code do:

- the shell of the account database, then `SHELL`, then zsh; as a login shell and an interactive one, since people write their `PATH` into the start files of either;
- without input and without a terminal, in a group of its own; the answer stands between two marks, so what start files print does no harm. After 10 seconds the shell is ended,
  with what it waits for; a job that a start file left in the background, in a group of its own, goes on;
- not if the app was started from a terminal (`TERM` is set): then it has that `PATH` already;
- the window doesn't wait. Whoever first needs `git` does. Without an answer the `PATH` stays as it is, and the log says why;
- only `PATH` is taken. `GIT_DIR` or `SSH_AUTH_SOCK` of a start file would do harm. Our own `git` is started by its whole path and finds its parts by
  `GIT_EXEC_PATH`, which Git puts before `PATH`, so another Git in there changes nothing.

**No `fork` on a Mac** (2027-01-02, `crates/system/src/tty.rs`). `fork` takes every lock of `malloc` first, and in a program with several threads it stood still there for ever at some starts
on macOS 15, with every other thread behind it. So `git` and the shell are started by `posix_spawn`, in a group and not in a session of their own, since Rust's library makes a session only
by `fork`. What the session was for, that nothing can ask in the terminal the app was started from, the app does itself: it lets go of that terminal when it starts. A test counts the forks.

On Linux nobody is asked: display managers run `~/.profile` and systemd reads `environment.d` for the whole session, a Flatpak's `git` has that same one at the host, and an interactive
shell at each start would hold up the first status. What stands only in `~/.bashrc` is not found then; the guide says where it belongs. On Windows `PATH` is in the registry.

On every system `git` gets only the whole paths of that `PATH` (`Git::find`; in a Flatpak the host's own session stays as it is). It runs in a stranger's repository, and `.`, `bin` or an empty entry would mean a folder in there:
a filter, hook or credential helper is named without a path, and the repository could bring one of that name.

**Reading and writing are two kinds of run.** A read takes no optional lock, takes paths literally and fetches nothing: `GIT_NO_LAZY_FETCH=1`, and for a Git that does not
know it no protocol is allowed. A content that a partial clone left out is told and fetched only when the user asks. A run that writes sets none of this, so that a hook sees
what it sees in a terminal; its paths are written as `:(literal)`.

**Paths are bytes.** `RepoPath` holds what Git said; what is shown is made from it, never the other way round. Its place on the disk comes from `git::in_folder` alone: none if it
leads over a link, or if this system reads a part of it as something else: `.git`, `..`, a drive, a device or another file (`.GIT`, `git~1`, `aux.c` and `bow. ` on Windows, which
are refused as Git for Windows does; `.git` with invisible characters in it on macOS). What is missing counts as deleted, what has no place or can't be looked at never does: whoever
commits such a file gets a failure with its name, and takes it out of the index themselves if it is to go (2027-01-02). In a merge or the like such a name is left to the index alone:
what is staged of it goes into the commit or is kept, and a conflict is solved by choosing a side. Git for Windows takes these names into no index (`core.protectNTFS`), so that is
off for a run that writes an index or a tree with such a name in it, and for no other. Names that could be another file are never let in that way, on no system (`bytes::entering`): `git~1`, `..\x`, a
drive. Git looks at a name only when it enters an index, not when a file is written out of it, and a hook of a commit sees our index.

**Reading.** Only formats made for programs, `-z` wherever it exists: `status --porcelain=v2`, `for-each-ref`, `log --format`, `diff --raw` and
`--patch`, `cat-file --batch`, `worktree list --porcelain`. Diffs with `--no-ext-diff --no-textconv`.

**Lines can be chosen** only in a diff of the working tree without hidden whitespace, of an ordinary file without a filter, that was not renamed and then rewritten. The diff
carries two marks, the id Git would store and the SHA-256 of the bytes on the disk. Both have to be the same before a patch is applied.

**An empty history** means that `HEAD` names a branch and nothing stands under that name. A damaged branch is a failure, never an empty repository. A merge preview is judged by
the exit code; a conflict may name no file.

**Words of the other side** (`remote:`) are never read as something about this computer. A lock is told only if it is a `.lock` in this repository's own folders, a foreign
owner only for the folder that was opened.

**Cancelling.** First the polite signal, so that `git` removes its lock files, then after a pause the hard one; the end is always awaited.
What `git` started, often another `git` with a lock of its own, has two seconds more than `git` itself. The whole group ends, a waiting
askpass included; on Windows it stands in one job object. After a normal end, what `git` started may write for five more seconds. Windows
knows no polite signal: `git` is ended at once there and can't remove its locks. So `git` writes its number beside each lock it takes
(`core.lockfilePid`), and a lock that bears the number of a `git` of this very run, which has ended, is removed. Any other lock that is
left is told, with its age, and removed only on the user's word. That includes one of ours that was ended in the instant between taking a
lock and writing the number, or whose `git` is too old to write one: nothing tells it from the lock of a `git` in a terminal, so it is not
guessed. A fetch takes its locks only at its end, when it writes what it knows of the remote.

**Writing: before, during, after.** Every writing operation is one type with the same course:

1. *Look*: what it could overwrite, from a fresh status, not from what the window shows.
2. *Keep*: what would be lost is put where it can be taken back: files to the trash, commits by a ref `refs/asya-for-git/undo/<number>`, so
   that `gc` can't take them. The last 20 are kept for each repository.
3. *Do*, with progress.
4. *Read again*: the result is what the repository says, not what we expected.

| Operation | How work is kept |
| --- | --- |
| Commit chosen lines | the user's index is saved as a tree first; the commit is made from an index of its own (`GIT_INDEX_FILE`); a failing hook leaves everything as it was |
| Discard | files to the trash first; no trash: asked again, never passed over. Lines and hunks: the whole file goes to the trash as a copy |
| Switch branch | open changes come along or are stashed, as the user chose; Git's own refusal is never overridden |
| Undo a commit | `reset --soft` to its parent; the first commit by deleting the branch's ref |
| Amend, squash, reorder, rebase | the old tip gets an undo ref; undo needs an unchanged branch and a clean tree, else it says so |
| Merge, cherry-pick, revert | look ahead with `merge-tree`; a conflict is a state that is shown, continued or aborted |
| Force push | `--force-with-lease=<ref>:<commit we saw>`, only after a question |
| Stash | ours carry the branch in their message; one for each branch; those made elsewhere are never touched. Replacing one keeps the old by an undo ref |
| Keep files in Git LFS | only the end of `.gitattributes` is written, by us and not by `git lfs track`, which goes through links, can't tie a name to its folder and touches committed files. Git is asked whether it counts; if not, or if a hook of the user's own does not send the contents, all of it is taken back. Hooks are only made in the repository's own folder. The very hooks that Git LFS writes are not asked about, as its filters are not: it makes them by itself with the first file |
| Delete a worktree | says how many files are uncommitted, then the folder goes to the trash and `worktree prune` tidies |
| Clone | into a new folder beside the wanted one, renamed when whole; cut off: only the folder we made is removed |

**Ignored files** that stand in the way of a switch, merge, rebase, pick or reset are never written over, though Git itself does that silently: the operation is refused and names
them.

**Undo records** are commits below `refs/asya-for-git/undo/`; tag objects are held below `refs/asya-for-git/kept/`. Taking back is refused if the branch or the index has moved
since. A solved conflict can be taken back, the last one first, as long as the same merge, rebase or pick waits at the same step. After that, and after a forced
push, an operation given up and a removed worktree, the old contents are only kept: there is no way back in one step.
`Repository::kept` tells what a record has: commits nothing else leads to, and files with what they belong to; `save_kept` writes one beside what is there, never over it.

**A commit takes what was seen at the press** (`Repo::seen`): branch, commit, chosen lines with their diff, and how the files chosen whole stood on the disk. If one of these is
another when it is made, for instance after a question, nothing is committed.

**One writing operation at a time** for each repository, across all its worktrees. What the user asks for goes in the order it was asked for.

**The fetch in the background gives way** (2027-01-02, `crates/core/src/turns.rs`). It takes its turn only while nobody wants one. As soon as the user asks for something it is stopped, its
end is awaited; so a commit waits for the end of a program, never for the network. It does not run beside instead, since every operation looks, keeps
and then writes, and refs or locks that move in between would break that; two fetches of one remote would meet too. Stopping it loses nothing: Git writes what it knows of a
remote once all has come, and each ref is right by itself. Git's own tidying (`git maintenance run --auto`), which would go on by itself after it, is left to the user's fetches and commits
(`--no-auto-maintenance`). But what was half received stays as `objects/pack/tmp_pack_*` until Git tidies up and it is two weeks old, and it can be large. We don't remove it, as no such
file says which `git` writes it. So few are made: it begins only after a minute without anything from the user, and after it was stopped it stays away for 1, 5, 15 and then 60 minutes and
waits for as long a rest, 15 minutes at most. The first fetch that goes through, whoever asked for it, ends that. Until then the watch goes on, and `Repo::running` says nothing of it.

**A running operation** (merge, rebase, cherry-pick, revert, bisect) is read from the repository at every refresh, so one that began in a terminal
or before a restart is taken up. Bisect is shown, not driven.

**Errors.** Each has a kind for the interface (rejected, sign-in needed, conflict, hook failed, disk full, locked, offline…), a sentence, a way
out and Git's full text behind "Details". An unknown failure shows the text; it is never guessed at.

**Folder renames.** Copying, taking back, rebasing and rewriting commits and bringing back a stash run with `merge.directoryRenames=false`, also when they go on or skip: a
new file comes back under the name its commit has and is never carried into a folder that was renamed here, where an ignored file could stand. A merge keeps Git's behaviour,
since `merge-tree` shows its whole result first.

**Partial clones.** An operation first fetches the contents it will need, in a command of its own that may ask for a sign-in and starts no hook; without a connection nothing begins.

**In a Flatpak** a run at the host is over only when the script around `git` closes its pipe, never because `flatpak-spawn` ended: that can end while `git` still writes. What a
repository would start is looked for where `git` runs: its hooks are listed and hashed at the host (with the files that those of Husky in `.husky/_` start), and a repository whose folders are not the same on both sides is not opened.

**A fetch starts no hooks**, neither those of the repository nor those of its submodules: it has the way to the sign-in in its environment, and `reference-transaction` would see
it there. This holds for the fetch of a pull and for the contents of a partial clone too. The merge or rebase after it runs hooks as always, without that way, and a push keeps `pre-push`.
A clone starts none either, its checkout included, since LFS and submodules fetch there; `post-checkout` of the user's own template runs afterwards, without that way.

## 6. Strangers' repositories

- Before anything of a repository runs, the user agrees to what its own configuration, its includes (also of files that don't exist yet), its hooks and its submodules would
  start (`core.fsmonitor`, `core.sshCommand`, filters, `gpg.program`…), with the contents of the scripts they name; to `exec` lines of a waiting rebase; to settings that loosen
  a check or lead a connection elsewhere; and to files that lie in an unexpected folder (`core.worktree`). Reading this starts nothing. The agreement is a hash over the exact
  bytes. The list is made again after each change and before each run that may sign in; anything new needs a new yes. What a script calls in turn is not followed.
- Two walls for submodules (our own review broke the first one in five ways on 2027-01-01, before any release; each has a test):
  - What git keeps of them in `.git/modules` is looked through as well, whether or not the index or a folder names it: git uses it, with its configuration and hooks, as soon as a
    commit from the remote names it, and a folder from a stranger can bring it. Every folder below is looked into, links and `gitdir:` files are followed, and git itself says what is a
    repository.
  - Git goes into no submodule by itself: every run has `submodule.recurse=false`, every fetch and push `--recurse-submodules=no`. After a fetch that the user asked for, we fetch in those
    that are checked out and whose next commit is not here. So `push.recurseSubmodules` of the user has no effect in the app.
  - A repository that lies where a submodule is to come is in the way, like a file git does not know. The folder that a submodule of ours left there is not.
- A push that goes to more than one address, because the repository's own configuration names several, is part of that question.
- **Our sign-in is never sent** while the repository decides whose certificates are believed, even after a yes: with a proxy or a fixed address beside it, a false server would
  get the token.
- Git's owner check (`safe.directory`) stays on; the app explains it and adds one folder only on the user's word. Bare repositories inside
  a working tree are not entered (`safe.bareRepository=explicit`).
- Protocols: `https`, `ssh`, `http` after a warning, and local paths the user chose: when cloning, as an address in the settings, or in the dialog that says that the remote is a folder. `ext::` and the like are refused, for submodules too.
- Text from a repository is shown as plain text. Bidirectional and invisible characters are made visible in diffs, names and messages.
- Links in messages open only as `https`, after the address was taken apart; other schemes are not links.
- Pictures are decoded with limits on bytes and pixels; SVG is shown as text.
- "Open" never runs a file of a repository without asking: programs and scripts are shown in the file manager instead.

## 7. Sign-in and tokens

Only in the system's browser. No field for a token, password or key of a service exists; `app/tests/typed_fields.rs` looks for one. What SSH asks for is no sign-in (`app/src/asked.rs`).

Read at the services' own documentation on 2026-12-31:

| Service | Flow | Secret | Life of the tokens |
| --- | --- | --- | --- |
| GitHub, Enterprise Server (docs.github.com, Authorizing OAuth apps) | device flow: the browser opens, the user confirms the short code the app shows and has copied | none; the web flow would need one | 8 h and 6 months; an Enterprise Server may give one without an end |
| GitLab, own servers (docs.gitlab.com/api/oauth2, /integration/oauth_provider) | authorization code with PKCE (S256), loopback redirect | none | 2 h |
| Bitbucket Cloud (developer.atlassian.com/cloud/bitbucket/oauth-2) | authorization code, loopback redirect | in the app: every token request carries one | about 1 h and 3 months unused |
| Bitbucket Data Center (confluence.atlassian.com/bitbucketserver, 1108483661, 1108483660) | authorization code with PKCE, loopback redirect | the server's own: it is checked by default | 1 h and 90 days |

**Bitbucket's secret is public** and protects nothing, so nothing relies on it. Its client credentials grant gives a token for the *owner* of
the registration, so that owner is an account and workspace that hold nothing. `state` and PKCE are sent to both Bitbuckets; their documentation
names neither for the Cloud, Git Credential Manager does the same. An answer without our `state` is refused.

**The loopback listener** is `http://127.0.0.1:28417/callback`, since Bitbucket takes only the registered address. An own server has an address of its own,
`http://127.0.0.1:28417/server/<host[:port][/folder]>/callback`, which the form shows to its administrator: with one address for all, a hostile server could pass the
browser on to gitlab.com and be handed the answer (mix-up, RFC 9700 §4.4). It does not lie below `/callback`, as Bitbucket takes every address below the registered one.
An `iss` that names another server is refused (RFC 9207). One sign-in waits for the browser at a time. The listener binds that address only, takes one
answer with the right `state`, answers with a static page and closes at success, on cancel or after 10 minutes. A taken port is told.

**Own servers** know no application of ours. Their administrator registers one, and the user types the server's address and that application's **id**.
Data Center checks the application's secret too, so its form, and only that, has a second field for it: it belongs to the server's registration, is
the same for everybody there and is no user's token (decided 2026-12-31). It ends after 90 days unless the administrator chose longer, and the administrator
has to allow an `http` redirect to the user's own computer; the form says both.

**Scopes**, each to be proved by the live tests: GitHub `repo`, `workflow` (pushing workflow files), `read:org`, `user:email`, `offline_access`; GitLab `api`,
`write_repository`; Bitbucket, set at the registration: account read, repositories write and admin (creating one needs that), pull requests write,
pipelines write; Data Center: repositories write, projects admin.

**Signing out** deletes the tokens here, always. GitLab takes them back as well, also those of a sign-in
that was stopped or failed, and those a new sign-in replaces. GitHub's way for that needs a secret, and its other one is for tokens that leaked and
warns the user, so there, and at Bitbucket, the app offers the service's page where the permission is withdrawn.

**Tokens** live in the system's credential store: Secret Service or the portal's secret on Linux, Credential Manager on Windows, Keychain on
macOS. No store: the sign-in lasts until the app closes and the app says so; never a file. In memory they are a type that prints nothing and
is wiped. A token's life is what `expires_in` says. Renewing happens once at a time for each account, since all three replace the refresh
token at each use, and the new pair is stored before it is used. A pair the store did not take is tried again later, at the latest when the app
closes, for which the app waits a few seconds.

**Git asks us.** `git` starts `asya-for-git-helper` as credential helper and askpass. It talks to the app over a private socket (a named pipe
on Windows) whose address and key, good for that run only, stand in the environment of that one `git` run. It gives a token only when protocol, host, port and the server's folder are
those of the account chosen for the repository; for that server ours is the only helper,
since git tells every helper in its list to store what worked, and the user's own may write a plain file. For any other host ours is not in the list and the user's own
are asked, as in the terminal. A redirect to
another host gets nothing. SSH: the user's keys and agent; an unknown host or a passphrase is asked in our window, with the fingerprint, and
a **changed** host key is refused, unless the user's own SSH configuration says `StrictHostKeyChecking no`, which stays their choice. Any server can write such words about another one,
so the core names it only if every address over SSH that the run went to is there, and a server of a submodule is not named. No token is given while the
repository itself switches the check of certificates off.

## 8. The services

`services::Service` is the one interface: who am I, repositories and owners, create, fork, branches' rules, pull requests, checks, comments and
reviews, issues, people. What a service lacks is a **capability** the interface hides or explains; the core never asks for a service's
name. Words differ (`merge request` at GitLab) and come with the service.

- `reqwest` with `rustls`; HTTPS only; the system's certificates, for own servers; no redirect to another host with a token.
- Paging to the end or a stated limit; `ETag` where there is one; `Retry-After` and limit headers obeyed; back-off with jitter; at most 4 calls at a time
  for each host.
- Polling, as there is no server of ours: the open repository only, every 5 minutes while the window is seen, 15 otherwise, not offline.
  What is shown (the branch's pull request, the lists) is asked for again when the user comes back to the window and after a fetch, pull or push, at most every 10 seconds.
- Remote addresses are taken apart in one place, `model::RemoteAddress`: HTTPS, SSH and `scp` forms, ports, GitLab's nested groups, Data
  Center's `/scm/`.

Read at the services' own documentation on 2026-12-31; the addresses stand at the head of each client. Seen at the real github.com on 2027-01-01 (sign-in, list of
repositories, publishing, clone, push and pull, pull requests, checks, issues and people); GitHub Enterprise, GitLab and Bitbucket not yet.

- **Oldest supported:** GitHub Enterprise Server 3.19, GitLab 18.0, Bitbucket Data Center 8.19.
- **GraphQL** only where it saves many calls: at GitHub for a single repository, owners, pull requests with their checks, checks with steps, talk, issues, people and classic
  protection; at GitLab for merge requests, whose REST list lacks the pipeline, and for who may push, as REST leaves out groups a project is
  shared with. Everything else is REST.
- **Redirects:** a call to an API never follows one; what moved is told as "not found, may have moved". Pictures follow them without a token, and only to the service's own hosts.
- **Bitbucket Cloud** allows 1,000 calls an hour and needs up to three more for each pull request in a list, so its pages hold 25.
- **Reviews without a time:** "changes requested" at GitLab and Bitbucket Cloud, and any verdict whose time isn't told, has no time and comes at every call. New ones are told
  by `Review.key`.
- **Not everything told:** a refusal, a list that was cut off or an entry that can't be read is never taken for "none". `Checks.is_partial`, `Rules.is_partial` and
  `Page.left_out` say it, and the interface shows it.
- **Rules of a branch** (`crates/core/src/rules.rs`) are asked for under its name at the remote, and kept for five minutes; then they are asked for again with the next news of the
  service, and after a push that a rule refused. While nobody answers, what was told counts for an hour. A failure is never kept. That a forced push will be refused is said before,
  but it is not barred: services let some people through, and not each says whom.
- **Limits:** a call takes its turn first and then looks whether the service asked for quiet, so those that waited hear of it. Of two waits the later one holds.
- **SSH hosts:** an own server's SSH host may differ from its web host. It is learned from the addresses in the server's answers, for SSH only, never one of a public service, and
  not kept over a restart.
- **Sign-out** drops the account's kept answers. **Replaced pipelines** don't count: the newest of each kind does.

| What is missing | Where |
| --- | --- |
| Issues | both Bitbuckets |
| Internal repositories | github.com, gitlab.com, both Bitbuckets |
| Steps of a check | GitLab, Data Center |
| Running checks again | Data Center; at GitHub only jobs of Actions can |
| A ref for each pull request | both Bitbuckets: the branch it comes from is fetched |
| Rules of a branch | told only to administrators at both Bitbuckets, push rules at GitLab only to maintainers |

## 9. On disk, and what changes there

`settings.json` and `state.json` in the system's folders for each, with a version number. Nothing of a repository's content and no token is ever in them or in the log.

- **A write:** the last good content goes whole to `.new`, is synced and renamed to `.bak`; then the new content the same way over the file; then the folder is synced. There is
  no moment without a whole file. A write comes 300 ms after the last change and at most 2 s after the first, so a crash costs at most 2 s of typed text. A full disk or a
  read-only folder is told, the values stay in memory, and it is tried again.
- **One writer:** a lock is held as long as the app runs. A second one reads, is told, and never writes.
- **Damaged:** kept under another name, told, and the copy is used. One bad value in the settings costs only that value. A file of a newer version, or one that cannot be read, is
  never written over. Unknown fields survive on every level.
- **Watching** (`crates/watch`, with `notify`): on Linux folder by folder, without what is ignored, with at most a quarter of the user's inotify watches for each repository, since
  other programs fail silently when none are left. What the system does not watch, network folders too, is looked at every 20 s while the window is seen.
  Events wait for 250 ms of quiet, at most 2 s, and up to 15 s while changes never stop. Operations of our own give one event at their end.

## 10. What the app reaches on its own

Remotes of the user's repositories (background fetch, can be switched off), the services signed in to, avatars from those services only, and the
release page of this project at GitHub for "new version", which can be switched off. Nothing else, and a test keeps the list.

## 11. Differences between the systems

Each stands behind a trait in `crates/system` with one file for each system.

| | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Menus | in the window | in the window | system menu bar |
| Trash | freedesktop trash; in Flatpak the portal, which cannot take links | Recycle Bin; what the shell deletes for good is told as such | Trash |
| Notifications | portal, else the notification service | toast | User Notifications |
| Opening | portals; desktop files | registry, `App Paths` | bundle ids |
| One program | D-Bus name; without a session bus a locked file and a socket | locked file and a pipe with a key | locked file and a socket |
| Command for the terminal | the program itself, from the package | a small program alone in `bin`, which the installer puts into the user's `PATH`. Not `App Paths`, where no terminal looks. It gives the app no handle, so a pipe that reads it ends, and loads libraries from System32 only | a link to a script in the app, made when the user asks for it, in the first folder of their `PATH` that needs no administrator; if all need one, the app gives the line |
| Dropped folders | `text/uri-list`. In a Flatpak Qt asks the portal (`application/vnd.portal.filetransfer`) on Wayland | the shell's own | the pasteboard |
| Folders on other computers | an address that names a computer (`file://nas/boats`) is refused before anything looks at it, dropped or as an argument: Windows would sign in there with a hash of the user's password, and a stranger can have written it. The window says to choose the folder in the dialog, which works, as does `\\nas\boats` typed after the command and a drive with a letter | | |
| Folder for repositories | `~/Git` | `Git` in the user's folder | `~/Git`: not Documents, whose cloud copies can damage a `.git` |
| Flatpak | editors and terminals are at the host, started through `flatpak-spawn --host`; that needs the session bus (`--socket=session-bus`, reasons in the manifest). `git` runs there too | | |
| Started programs | editors and own commands start in the user's home, never in the repository, whose files Windows would find before those of `PATH`; only terminals start in it. The app itself goes to the user's home once it has read its arguments | | |

**Packages** (all written by 2027-01-01, none built yet; `packaging/README.md` has the details):

- **Linux:** one folder is built once on Rocky 9 (glibc 2.34) with Qt's own 6.12.1 and wrapped as `.deb`, `.rpm` and AppImage. The app uses private headers of Qt, which tie it to
  one minor version: a package on the system's Qt would hold up the distribution's updates. The path to our libraries stands in the program and in no variable, so `git`, hooks
  and editors never see them. Git is the computer's own, 2.39 or newer.
- **Windows and macOS** bring Git along: MinGit with Git LFS, and dugite-native. Their security releases have to be followed by hand.
- **Windows** installs for one user without an administrator; uninstalling asks about settings and sign-ins and never touches repositories. **macOS** is built in one job and
  signed in another, so a certificate is never where other people's code is built; without one the image says plainly that it is unsigned.
- **A release** is started by hand for a tag that exists and ends as a draft. It wants passed runs of `ci.yml` and `ports.yml` for that commit and stops if what we ship has a known security hole.
- **Flatpak:** `git` and the helper run at the host through `flatpak-spawn --host`, since only there the user's hooks, signing, SSH agent and settings work. So the sandbox is no
  real barrier for this app, and its page says so.
- Every download is pinned with its SHA-256 in `packaging/pins/`. What the GPL asks for, the sources of what we ship, stands on the release page.

## 12. Tests

The layers are in the `testing` skill. Three things have tests that try to break them and must stay: work is never lost (each writing operation
is killed at every step, on a full disk and with a file changed meanwhile), a token reaches only its own host, no name from outside becomes an
option.
