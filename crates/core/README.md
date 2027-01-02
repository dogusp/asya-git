# asya-for-git-core, for the writers of the screens

The only way from the interface to a repository or a service. No Qt in here.

## How to ask

- **Start:** `Parts::of_this_computer(desk::store(), bundled_git, environment::of_the_user(), tell)`, then `Core::new(parts)`. `tell` hands every `Event` to a
  `Hub<Event>`: `Arc::new(|event| EVENTS.tell(&event))`. At the end `ending::before_end("core", move || async move { core.settle().await })`.
- **Reading** is an async method. Clone the handle into the future: `asking.ask(thread, async move { repo.branches(&text).await }, |object, answer| …)`.
  It can be dropped at any time. A method without `async` answers from memory and may be called on Qt's thread.
- **Changing** is a `Command` for `Repo::run`, through `asking::work(command.words(), thread, move |stop| async move { repo.run(command, stop).await }, …)`. Commands of a
  repository wait for each other. `clone_repository`, `create`, `clone_again`, `publish`, `fork` and `trash_folder` also write: they go through `asking::work` as well.
- **The answer** is `Outcome::Done` (banner `words`, the way back `undo` for `Command::TakeBack`, `kept` for what can only be looked at with `Repo::kept`, `notes`, which are **always shown**, and
  sometimes an `ask` for what is left: then the dialog opens as well), `Outcome::Ask` (open the dialog; `ReplaceStash` and `NoTrash` carry the command that is run
  after a yes, for the others the same command is run again with the answer in it), or a `Failure` with its ways out, for `notices::failed`. The status was looked at anew by then: after
  `ChangedMeanwhile` the list is right again, and the user is told to look at it.
- **What the user saw** goes into the command: `Push`, `ForcePush` and `Publish` carry the branch (`Repo::branch`), `GoOn`, `Skip` and `GiveUp` what waits
  (`Repo::waiting`), `CommitOptions::amend` the commit the box was filled from. Take them when the dialog opens. If it is another by then, the answer is
  `ChangedMeanwhile`. A commit takes the files and lines that are chosen when `run` begins, and what is typed while it runs stays. What was
  taken out of the commit stays out as long as the app runs, also if another repository or worktree was open in between.
- **A command counts for the branch the window showed** when `run` began. If another is checked out by its turn, the answer is `ChangedMeanwhile`. `Ask::Diverged` names its branch, and
  the answer is `PullInto(branch, way)`. The engine looks once more right before a commit is written or undone: two branches can stand at the same commit.
- **A question before a commit:** take `repo.seen().await` at the press and give it along, `CommitOptions { seen: Some(seen), .. }`. Exactly those files and lines are committed, on that branch
  and after that commit; if something of it changed while the question stood open, the answer is `ChangedMeanwhile`. Take it anew when the user presses again. If `seen()` is none, nothing is
  committed. Without it a commit takes what is chosen when `run` begins.
- **The draft** is forgotten by the core alone, and only once its message is in a commit: after `Commit`, and after `GoOn` with a message if the draft still says what was sent. An amend
  never touches it. What is typed meanwhile stays.
- **The last commit** for the box is `Repo::last_commit() -> Option<LastCommit { commit, pushed }>`, at `Changed(Refs)` and `Changed(Settings)`. It can be undone at `Pushed::No` and
  `Pushed::NoRemote`; only at `Pushed::Yes` others may have it.
- **Contents that a partial clone left out:** `Repo::diff` fails with `ContentMissing`. `BringContents(compared, file)` fetches them, with a sign-in and to be stopped like any command; then
  the diff is asked again.
- **Copying from a diff:** `DiffView::text_of(cell.place, cell.numbers)` has the whole line, also of one that is cut or stands between the hunks.
- **Where it was forked from:** `Repo::forked_from` from memory; `NotKnown` is no "no". It is known after the first `Changed(Service)`.
- **What is kept:** `Repo::kept(number)` of any entry of `undos` has the `commits` that are on no branch or tag any more (at most 50, `more_commits`) and the `files` as they were
  (at most 1000, `more_files`), each a `KeptFile { path, of, kind, size, object }`: `of` says what it belongs to (`KeptFrom`), and one that stood there in two ways is there twice.
  `Repo::save_kept(number, &file, &to)` saves one under a whole name that is still free, else `Exists`: choose another and ask again. Any size, no command; show that it works, and drop the future
  to stop it. A `Submodule` has nothing to save, so it gets no button. `LargeFileMissing` says that only Git LFS's note of a file is here.
- **Conflicts taken back:** while older ones of the same number can follow, `Done.undo` is that number again and the words say it. Otherwise nothing is there to undo.
- **Repositories among the files** are never deleted for good. Ask `Repo::repositories_among(files)` before "Discard" and "Discard all" and name them as repositories; those
  that could not go to a trash stay, and a note says so.
- **A `Repo` is one folder** and never becomes another worktree. If that folder is gone, everything answers `RepositoryGone` and `Event::Gone` comes.
- **What is possible** is decided here: `repo.possible()` answers from memory for every menu entry, key and button (`Action`), with the reason if it is not, and the name of
  the default branch for "Update from **main**". Take it anew at `Changed` (any part), `Running` and `Accounts`. An entry that is no `Action` needs nothing but an open
  repository, or not even that. "Create pull request" of a branch that the remote does not have publishes it first: that is the screen's part.
- **Filters while typing:** `all_branches` once and `Branches::matching(text)` for each letter; `known_branches` is there at once, for a foldout that opens.
  `filtered_changes(filter)` does the same as `changes` beside Qt's thread.
- **Events** say what is another than before; ask again for what is on the screen. `Event::Changed(id, part)` of a repository that is not shown is passed over.
- All names, messages and paths are plain text.

## Screens

| Screen (docs/DESIGN.md) | Asks | Does | Hears |
| --- | --- | --- | --- |
| Menus §9 | `possible`; its `doubt` says what the service will most likely refuse | | `Changed`, `Running`, `Accounts` |
| Toolbar §3 | `remote_button`, `running`, `unanswered` (git at a Flatpak's host does not answer), `fetched`, `status`, `folder` | `Fetch`, `Pull`, `Push`, `ForcePush` after `force_push`, `Publish`; `Repo::publish` from its dialog | `Changed(Status)`, `Running` |
| Changes §3 | `changes(filter)` and `Changes::window`, `last_commit`, `hook_lines` (what the hooks say while it commits, and after one refused), `draft`, `identity`, `rules` with every `Changed(Service)`, `known_rules` and `branch_at_remote` to draw, `people`, `issues` | `choose`, `choose_all`, `keep_draft`; `Commit`, `UndoCommit`, `Discard`, `Ignore` | `Changed(Status)`, `Changed(Service)`, `Running` |
| Diff §3 | `diff`, `DiffView::window`, `chosen_lines`, `pictures`; `DiffView::search` on a thread of its own | `choose_lines`, `DiffView::expand`, the command of `DiffView::discard` | `Changed(Status)` |
| History §3 | `possible` (`RewriteCommits`, `ResetToCommit`), `history`, `commits` by window, `files`, `diff`, `signature`, `look_ahead`, `tags`, `author_picture(commit)`, one question for each author | `CherryPick`, `Revert`, `Rewrite`, `Reset`, `CreateTag`, `DeleteTag`, `Switch` to a commit | `Changed(Refs)` |
| Nothing to commit §3 | `remote_button`, `stashes`, `pull_request_here` | as the toolbar; `open_in_editor`, `show_in_folder`, `open_page` | `Changed(Status)` |
| Repositories §4 | `Core::repositories(text)`; `look_at_all` in the background | `Core::open`, `remove`, `rename`, `locate`, `clone_again` of one that is missing and has a `remote`, `trash_folder` | `List` |
| Worktrees §4 | `worktrees`, `leaving` | `Core::open_worktree`, `AddWorktree`, `RemoveWorktree`, `MoveWorktree`, `LockWorktree`, `PruneWorktrees` | `Changed(Refs)` |
| Branches §4 | `known_branches`, `all_branches`, `look_ahead` | `Switch`, `CreateBranch`, `RenameBranch`, `DeleteBranch`, `Merge`, `Rebase` | `Changed(Refs)` |
| Pull requests §4 | `pull_requests(mark)`, `checks`, `talk`, `branch_of`, `new_pull_request_page` | `CheckOutPullRequest`, `run_again` | `Changed(Service)` |
| Clone, create, add §5 | `repositories_of(account, mark)` | `clone_repository`, `create`, `add` | `Cloning(number, …)` |
| Publish, fork §5 | `owners`, `abilities`; `can_push` of a repository is none where the service does not say it | `Repo::publish`, `Repo::fork`, `set_fork_use` | |
| Trust §5 | `Opening::Trust` of `Core::open` or `open_worktree` | `Core::trust`, then the same again | `TrustNeeded` |
| A folder of somebody else §5 | an `OwnedByOther(folder)` failure. The question says that the answer counts for every program that uses Git | `Core::trust_owner(folder)`, then the same again | |
| Conflicts §5 | `status().conflicts()`, `status().operation` | `SolveWith`, `MarkSolved` (may ask `Marks` or `ChooseSide`), `GoOn`, `Skip`, `GiveUp` | `Changed(Status)` |
| SSH host, passphrase, other questions §5 | the `About` of the event | `Core::answer(number, reply)`; close at `AskedNoMore` | `Asked`, `AskedNoMore` |
| Bring something back §9 | `undos`, `kept` | `TakeBack`; `Repo::save_kept` | `Changed(Refs)` |
| Lock in the way §5 | `Repo::lock(path)` of a `Locked` failure, shows its age | `RemoveLock` | |
| Sign-in §5, first start §7 | `Core::sign_in`: `address`, `code`, `stopper` | `SigningIn::finish`; say so if it is `Kept::UntilExit` | `Accounts`, `SignInAgain` |
| Notifications §6 | | the app's own `Notifier` shows a `News` while the window is not looked at; a click opens its `page` | `News` |
| Started for a folder or an address | `Core::arrived(request)` from `arrivals::open_with` | what the `Arrival` says: open, offer to create, or the clone dialog with the address in it | |
| New version §6 | `Core::new_version(false)` at the start and once a day, `true` for "Look now" | `open_page(page)` | |
| Settings §6, first start §7 | `Core::own_settings` (name, address, first branch; no repository needed), `accounts`, `git`, `identity`, `setting`, `remotes`, `account` | `Core::set_own_settings`, `sign_out`, `permissions_page`, `look_for_git_again`, `Set`, `ChangeRemote`, `use_account` | `Accounts`, `Changed(Settings)` |

`Page::left_out`, `Checks::is_partial` and `Rules::is_partial` are shown: "3 more can't be shown", "Not all checks are told".

`running` is what the user asked for. A fetch in the background is never told and disables nothing: the next command stops it, and it comes again by itself once the user rests. Of several commands the next one is told the moment the one before it ends, so nothing looks free in between.

## What is where

`app.rs` the list, opening, trust, `git`, the end · `repo.rs` one repository, its worker · `turns.rs` who writes, and that the background gives way · `watching.rs` its watch and the fetch now and then · `reaching.rs` which addresses a command goes to and whose sign-in goes along · `reading.rs` questions to it · `doing.rs` each command ·
`services.rs` accounts and services · `rules.rs` the rules of the branch · `polling.rs` news of pull requests · `possible.rs` what makes sense now · `own_settings.rs` the user's own configuration of Git · `faces.rs` pictures of authors · `questions.rs` what `git` and `ssh` ask · `said.rs` what hooks say · `outside.rs` other programs · `arrival.rs` what the app was started for · `version.rs` new versions · `selection.rs`, `changes.rs`, `diff_view.rs`, `branches.rs`,
`list.rs`, `toolbar.rs` pure view data · `parts.rs` what a test puts something else in the place of.
