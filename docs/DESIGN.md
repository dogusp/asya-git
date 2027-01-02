# Design

How Asya for Git looks and behaves. The layout, flows and shortcuts are GitHub Desktop's, the look is Asya Mail's. The screens are drawn on the
owner's design canvas, 1 to 34; 1 to 18 were approved on 2026-12-31, the others follow the same language and are built without waiting. `Theme.qml` holds every token of §2, and a
test compares the two: change both together.

## 1. Principles

1. **One thing to do next.** The toolbar button, an empty page and a banner each name the one step that makes sense now.
2. **Nothing is lost, and it says so.** What discards says where the work goes, as the system calls it: "to the trash", "put aside on main".
3. **Words a person uses.** Git's terms where people who use Git know them (commit, branch, stash), never its error text as a headline.
4. **Every system the same.** Only the menu bar, window buttons and key names follow the system.
5. **Keyboard, screen reader and pointer reach everything.**

## 2. Tokens

### 2.1 Colours

| Token | Dark | Light | For |
| --- | --- | --- | --- |
| `window` | `#323232` | `#ececec` | title bar, toolbar, sidebar, dialogs |
| `pane` | `#1e1e1e` | `#ffffff` | what is read: diff, lists that drop down, fields |
| `raised` | `#383838` | `#fafafa` | buttons, notes, hunk headers, menus |
| `border` | `#464646` | `#d5d5d5` | lines between parts |
| `borderStrong` | `#656565` | `#b2b2b2` | fields, buttons, what floats |
| `text` | `#e0e0e0` | `#242424` | |
| `textSoft` | `#d0d0d0` | `#3b3b3b` | explanations |
| `muted` | `#b4b4b4` | `#5f5f5f` | second lines, idle icons |
| `faint` | `#8a8a8a` | `#8a8a8a` | disabled only, never information |
| `accent` | `#47b0ff` | `#0062b8` | links, marks, focus ring |
| `accentHover` | `#75c4ff` | `#004c90` | |
| `accentFill` | `#0161ae` | `#036ac9` | primary button, chosen row |
| `accentFillHover` | `#136cb4` | `#1574cd` | |
| `accentFillPress` | `#01569b` | `#035eb3` | |
| `accentOn` | `#ffffff` | `#ffffff` | on `accentFill` |
| `controlOn` | `#0091ff` | `#036ac9` | check box, radio, switch |
| `selection` | `#2a4a62` | `#d1e3f2` | quiet choice, marked text |
| `selectionInactive` | `#464646` | `#dcdcdc` | pills, disabled primary button |
| `avatar` | `#3c3c3c` | `#e0e0e0` | |
| `titleButton` | `#4a4a4a` | `#dadada` | circle of a window button |
| `positive` | `#55d976` | `#207a37` | added, passed |
| `warning` | `#ffde33` | `#685200` | modified, conflicted |
| `negative` | `#ff7577` | `#7d1b1e` | deleted, failed |
| `danger` | `#a3262a` | `#a3262a` | button that deletes |
| `diffAdd` | `#1c3524` | `#e2f4e5` | added line |
| `diffAddGutter` | `#234a2f` | `#c9e9cf` | its numbers, and its changed words |
| `diffDelete` | `#3f2324` | `#fbe6e6` | deleted line |
| `diffDeleteGutter` | `#592c2e` | `#f3cfd0` | its numbers, and its changed words |
| `codeKeyword` | `#d0a8ff` | `#7630a8` | |
| `codeString` | `#f0c078` | `#7f4600` | |
| `codeNumber` | `#8fd3c8` | `#00625a` | |
| `codeType` | `#8cc8ff` | `#0a5a9e` | |
| `codeComment` | `#b4b4b4` | `#5c5c5c` | |
| `scrim` | `rgba(0,0,0,0.50)` | `rgba(36,36,36,0.30)` | behind dialogs and foldouts |

The accent is one of Asya's eight or the system's; the values above are Blue, the default. The rule that makes the others is Asya Mail's, in Rust.
Hover is `text` at 7 % (dark) or 6 % (light) over what is underneath, press 11 % or 10 %. Higher contrast: `borderStrong` becomes `#969696` (dark) and `#767676` (light), `border` the same, `muted`
becomes `textSoft`. A contrast theme of Windows takes the place of all colours.
Text reads at 4.5:1 or better and marks at 3:1; a test works it out. The edges of fields and buttons are quieter, as approved: 2.0 to 2.9 in dark, 1.8 to 2.1 in light; with higher
contrast they reach 3:1. On `selection` stands only `text`; numbers of changed lines are `textSoft`.

### 2.2 Type

Ubuntu Sans and Ubuntu Sans Mono, bundled. Size / line height in px; all scale with the text size (90 to 200 %).

| Token | Size / line | Weight | For |
| --- | --- | --- | --- |
| `textXs` | 11 / 18 | 600 | pills, key hints |
| `textSm` | 12 / 17 | 400, 600 | second lines, group headings |
| `textMd` | 13 / 18 | 400, 500 | file names, notes, title bar |
| `textBase` | 14 / 20 | 400, 500, 600 | everything else |
| `textHeading` | 16 / 20 | 600 | title of a dialog |
| `textXl` | 18 / 24 | 600 | title of a settings page |
| `title` | 20 / 26 | 600 | summary of a commit |
| `titleLg` | 22 / 28 | 600 | "No local changes" |
| `display` | 26 / 32 | 600 | first start |
| `mono` | 13 / 22 | 400 | diff, commit ids, output |

### 2.3 Space, corners, sizes

Space: 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 32, 40. Corners: `radiusSmall` 4 (check box), `radiusControl` 6, `radiusCard` 8, `radiusFloating` 10
(foldout, menu, window), `radiusLarge` 12 (dialog), `radiusTile` 14.

| Token | px | |
| --- | --- | --- |
| `windowWidth` × `windowHeight` | 1280 × 800 | first size; smallest 960 × 660, as in GitHub Desktop |
| `titleArea` | 44 | |
| `toolbarHeight` | 52 | plus its line |
| `toolbarWorktree`, `toolbarBranch`, `toolbarSync` | 230, 230, 275 | drawn widths; the handles between change the first two |
| `toolbarPartMin`, `toolbarPartMax` | 180, 480 | how far the handles go |
| `resizeBand`, `resizeCorner` | 5, 14 | where our own window is taken to change its size |
| `sidebarWidth` | 280 | 220 to 600; the repository in the toolbar is as wide |
| `fileListWidth` | 250 | files of a commit |
| `tabHeight` | 36 | underline 2 |
| `rowFile`, `rowList`, `rowPull`, `rowCommit`, `rowWorktree` | 30, 34, 54, 58, 50 | |
| `rowDiff` | 22 | number column 44 or wider, choosing column 20, sign column 24 |
| `control`, `controlSm`, `controlLg` | 32, 28, 36 | |
| `iconButton` | 28 | its target is 32 |
| `checkBox`, `icon`, `iconToolbar` | 16, 16, 18 | |
| `diffHeader` | 41 | |
| `dialogHeader` | 52 | |
| `dialogNarrow`, `dialogMiddle`, `dialogWide`, `dialogSettings` | 480, 540, 600, 780 | |
| `focusRing` | 2 | 1 px outside the control |

Heights, icons and check boxes grow with the text size; what is clicked never gets smaller than at 100 %; widths, spaces and corners stay.

### 2.4 Motion and height

`durationFast` 100 ms, `durationNormal` 150 ms, `durationSlow` 200 ms; in `OutCubic`, out `InCubic`. Reduced motion makes movement instant. Popups fade in and close at once, so that a key right after `Esc` arrives where it is meant. A spinner only beside
words that name what is waited for. Only what floats has a shadow: menus and tooltips 0 8 24, foldouts and dialogs 0 16 48.

### 2.5 Icons

Our own, on a 16 px grid, stroke 1.4, round ends, tinted from `Theme`. States of files are a square with a sign, so that colour is never alone:
dot modified, plus added, minus deleted, arrow renamed, exclamation mark conflicted.

## 3. The window

Top to bottom: title bar with menus (macOS: the system's menu bar), toolbar, at most one banner, then sidebar and content.

**Toolbar.** Repository, worktree, branch, and the button for the remote. The first three open a **foldout** under themselves over a scrim; `Esc`, the button or
the scrim closes it. The repository is always as wide as the sidebar under it, and one line makes both wider; the others keep their widths (the owner, 2027-01-02). In a narrow window the
sidebar stops where the others would have no room. The worktree part is always there unless the setting hides it. The last button has the action above and the time below:

| State | Action | Below |
| --- | --- | --- |
| nothing to send or get | Fetch origin | Last fetched 4 minutes ago |
| behind | Pull origin, with ↓ and the count | Last fetched… |
| ahead | Push origin, with ↑ and the count | Last fetched… |
| only tags made here | Push origin | 1 tag is only here, or with the commits that it takes along: 1 tag and 3 commits are only here |
| both | Pull origin, with both counts | Last fetched… |
| rewritten, and nothing at the remote is lost but the user's own commits | Force push origin | Last fetched… |
| branch not there | Publish branch | Publish this branch to GitHub |
| no remote | Publish repository | Only on this computer |
| no branch | Publish branch, disabled | Cannot publish without a branch |
| running | Pushing to origin… | progress as a bar and in words |
| merge or rebase going on | Merging…, disabled | Finish it or give it up first |

A fetch that the app starts by itself shows nothing here and disables nothing: the user did not ask for it, and whatever they press goes first. Only the time below changes once it is through.
If the service told that it takes no forced push to this branch, that stands below in place of the time.
An arrow beside it holds the other choices (fetch, force push).

**New tags go along with the next push** (2027-01-02), as in GitHub Desktop: who tags a version wants others to have it, and Git's own push leaves tags out without a word. Git does
not know which tags a remote has, so the app remembers those made in it until they were sent or deleted. Older ones and those made in the terminal are never sent by themselves, as they
may be private: "Push the tag" in the menu of their commit does it. For the same reason a tag goes only while it is the very one that was made here: made again in the terminal under its
name it is forgotten. One that is deleted and taken back waits again. One sentence tells of both: "Published bow with 1 new tag." If the branch went through and a tag did not, that is
said for itself, and after a refusal "Do not send it" keeps the tag here, or the button would offer it for ever. A push without hooks leaves them out for its tags too.
A tag takes its commits along, and those can be of a branch that is private. So behind a branch only those tags go that stand in its history, as with `git push --follow-tags`. The
others wait for a push of their own branch; the button offers them while nothing else is to be sent, says how many commits come along that this remote does not have, and asks
before it sends them; the answer counts only for what was asked. A commit that only another remote has is not public: one remote may be a company's own. "Push the tag" asks the same. While
it is not known yet where the branch goes, no tag goes along.

**Changes** (1, 2, 4). Tabs "Changes" and "History". Filter with options (new, changed, deleted, chosen), "Include all", files with check box, path (folder muted) and state. A half
check box: some lines. Then "Stashed changes" when there are any, the commit box, and for the last commit not pushed yet "Undo".
Commit box: avatar and summary, description, co-authors, options (amend, leave out hooks, sign off, empty commit), "Commit 3 files to **main**". The button is disabled with a
reason that is read out. A warning under the summary past 72 characters, for an author the service does not know, a protected branch or a file over the limit.

**Diff.** Header: path, options (side by side, hide whitespace, whole file, wrap lines), state. Clicking or dragging over numbers chooses lines, the bar left of
them a hunk. Between hunks: expand up, down or all. Tooltips and screen readers say "line 14, added, included". `Ctrl+F` searches in it.
Pictures: Side by side, Swipe, Onion skin, Difference. Too big: "This diff is large" with "Show anyway". Binary: size before and after.

**History** (3). "Select branch to compare…", then commits: summary, who and when, tags, arrow for not pushed. Right: summary, description, author, id, files, counts, then
files and diff. Several chosen: their joint diff with "3 commits chosen". Comparing: tabs "Behind (2)" and "Ahead (1)", at the foot the merge with what it will do.

**Nothing to commit** (4). Cards with the next steps, the most useful first with the primary button: publish, push, pull, stash, pull request, then editor, folder, page at the service.

**Decided while the diff view and History were written** (2027-01-01):
- Choosing in the diff: the narrow column takes the hunk, the numbers take single lines; Space takes a line, Shift+Space a part.
- Enter on a hunk's head shows all hidden lines, otherwise 20 a step. Copying leaves out numbers and signs. SVG is shown as text.
- The branch list in History opens in place of the commits by click, typing or Down, not by Tab alone. Search finds message, people, tags, and an id from four characters on.
- The head of a commit takes at most 40 % of the height and scrolls.

**Decided while Changes and the remote button were written** (2027-01-01):
- The arrow beside the remote button is always there and also holds "Stop". What takes less than 300 ms is not shown in the button.
- With a single included file, an empty summary becomes "Update bow.rs". After a commit or discard, the file that moved into that place is selected.
- While a merge or the like waits, the commit button says "Go on with the merge" and "Give it up…" stands under it. As long as a file has a conflict it says "Solve conflicts…" and opens
  their dialog, so the way there is found after a restart too.
- Ignoring is only offered for files Git doesn't know yet.
- A click on the box of one of several selected files counts for all of them, as Space does. The menu includes them or leaves them out, and copies all their paths, one a line.
- **Git LFS** is set up where the file is: "Keep in Git LFS" in its menu, for the file or for its ending, written as the file has it. It changes `.gitattributes` and
  commits nothing; the banner says that this file goes into the commit too, and how many other files of the repository match but stay as they are. Several files are one step with one
  banner, done whole or not at all. A file of which only lines were chosen is out of the commit then, and the banner says so. An attribute that counts more, or a `pre-push` of the user
  that does not call Git LFS or may not run, is told as the reason, and nothing was changed. If hooks are looked for outside of the repository's own folder (`core.hooksPath`), none is
  written there: the user hears which folder it is and which line belongs there. Links and submodules are not offered it. Every push sends the contents first, with hooks or without, unless the `pre-push` is the
  very one that Git LFS writes: what another hook does with that line can't be told by reading it, and the server would have notes of files that it never saw. If they can't be sent, the push ends there. "Get large files" (menu Repository) fetches what is missing. Without Git LFS both say that it is missing. The
  question before a commit with a file over the 100 MB of GitHub offers it too, and no longer asks about files that Git LFS keeps already.
- Leaving out hooks and the empty commit count for one commit; sign-off stays on until the repository or worktree changes.
- While amending, what is typed isn't kept over a restart; the draft of the next commit comes back afterwards.

- Alt+Up and Alt+Down move a commit one place. Dropping between rows reorders, dropping onto a row squashes; squashing from the menu joins into the oldest commit. Reset offers
  "Keep the changes" first.
- "New branch from this commit…" and, for the newest commit while it is not at the remote, "Undo this commit…", which asks like the "Undo" under the commit box. One that was pushed
  can be reverted instead, and the menu says so.
- Commits that are held over the branch in the toolbar open its list, as in GitHub Desktop, after a short pause so that it does not flash by; dropped on a branch there they are
  cherry-picked to it. Dropped on the button itself, a dialog asks for the branch. By keyboard it is "Cherry-pick…" in the menu. Beside the list, or under a dialog, they fall on nothing.
  If the rows move under a resting pointer, a drop does nothing until it moves: only what the user saw there is meant. Esc ends it and closes the list.

**Dropping a folder on the window** (2027-01-02) opens its repository, wherever it is dropped; a file stands for the folder it lies in. While it hangs there, a scrim with a line in the
accent covers the window, and a card in the middle says "Drop to open the repository"; for several "Drop to add these to your repositories. The first one opens." A screen reader hears the
same. What is on another computer is not opened: the card says "This is on another computer. Choose it with File, Add local repository.", and after the drop the line under the toolbar says it again.
An open foldout closes, since the scrim would lie under it. Under a dialog nothing can be dropped. Text and addresses are not taken: nobody drags those to a Git client on purpose, and "Clone
repository" has a field for them. By keyboard it is "Add local repository".

## 4. Foldouts

- **Repositories** (5) lie exactly over the sidebar, down to the foot of the window, without a shadow or a gap, as in GitHub Desktop (the owner, 2027-01-02): filter, "Add" (clone, create, add), recent, then by service and owner. A missing one is marked and offers find, clone again, remove.
- **Worktrees** (16): filter, "New worktree", main, linked; missing ones with "Remove".
- **Branches** (6): tabs "Branches" and "Pull requests"; default, recent, other; at the foot the merge. A branch out in another worktree says where, and going to it is offered.
- **Pull requests** (7): state, number, author, checks; the checks open in a dialog with "Run again". Without a sign-in for this service: the button to sign in.

While a foldout is open the toolbar still works: one click goes to the next one. Typing filters at once, arrows move, `Enter` opens, right click or the menu key opens the row's menu.

**The repository list** is looked through at the start and each time it opens. After the open repository was removed from it, none is open; "Undo" adds it again.

**Decided while branches and worktrees were written** (2027-01-01):
- A new branch is switched to by default. Creating and switching are two steps, so open changes are asked about as with any switch.
- "Delete at origin too" is a button of its own. The default branch can't be deleted from the list.
- A new worktree goes beside the main one, as `lamp-longer-bow`.
- In a rebase the sides are called "Keep the other branch" and "Take your commit". "Go on" takes files without conflict marks as solved, and waits for the others: it says how many there are.
- A bisect or patches from mails are only shown, and go on in the terminal. At most ten pages of pull requests are read.
- Checks open as a dialog, not beside: the worst first, each with the step that runs or failed; its page has the rest. They are asked about again every 15 seconds while one runs.
- A branch at the remote is offered for deletion only if it has the same name as the local one: `bow` that follows `origin/main` must never offer to delete `main`.
- A lock's reason is optional.

**What the menus of the rows have** (2027-01-02):
- A branch: its page in the browser, if the remote has it, and "Check out in a new worktree…", which begins with its name. One that is only at the remote gets a branch here for it.
- A repository: its page in the browser, open or not, and "Settings…" for the open one. The settings read and change what Git says of a repository, and one that is not open was not
  asked about its programs yet, so it has to be opened first.
- The account of a repository is not in that menu: it is a page of its settings, which shows all accounts and says what is used by itself.
- Worktrees are not in it either: the toolbar has a part for them that is always there, and GitHub Desktop has them in this menu because it has no such part.

## 5. Dialogs

One at a time, in the window, over the scrim. Title, content, buttons right with the wanted one last; on macOS the same. `Enter` presses it unless it deletes: then the focus starts on
Cancel. The wanted button carries the verb of the title. An error appears inside, above the buttons, and what was typed stays.

Drawn and approved: sign-in (9), clone (11), publish (12), switch with changes (13), conflicts (14), settings (15), new worktree (17), delete worktree (18).

Drawn too: GitHub's code (19), create (20), trust (21), merge (24), preview (25), discard (29), hook (30), SSH server (31), push failed (32).
The others, in the same form:

| Dialog | What it holds |
| --- | --- |
| Closing while something writes | "Asya for Git closes when this is done". What runs, one per line; "You can wait, or stop it. Your changes and commits stay either way." Stop and close, **Keep open** (Enter and Esc too). The window closes by itself at the end; a failure keeps it open |
| Create a repository | name, description, folder, README, ignore file, licence; what it will create and where; a folder that is a repository already is offered to be added |
| Add a repository | folder; not a repository: "create one here"; owner of the folder differs: explains and asks; programs in its configuration: the list and "Trust it" |
| New, rename, delete branch | name with what it will become if it has to change; from which branch; delete: also at origin, off by default |
| Merge, squash and merge, rebase | branch with filter; what would happen: "3 commits, no conflicts", "2 files will conflict", "up to date already" |
| Preview a pull request | into which branch, commits, files, diff, whether it merges; "Create it at GitHub" |
| Discard | the files (the first ten, then "and 12 more"); "They go to the trash"; no trash: says that they are gone for good |
| Tag | name, message; which ones exist |
| Reset, undo, amend a pushed commit | what changes, that others may have it, and that it can be taken back |
| Force push | how many commits at origin are replaced, by whom; before that, if the rules of the branch will most likely refuse it, or if the service does not show all of them. In the first case it is asked even if the question was switched off |
| Commit failed, hook output | which hook, its output as it runs, "Commit without hooks" |
| Unknown SSH host | host, kind of key, fingerprint to compare and to copy; Cancel has the focus. A changed key is never asked about: the message says that there is no way to accept it here, why, and what to do |
| SSH key passphrase | which key; hidden; "Remember it", off by default, keeps it in the credential store, and is there only if the key is known for certain |
| What else SSH asks | the PIN of a security key; to touch it; the user's password at a server; a yes; a server's own question, in a frame so that its words are not taken for ours |
| No rights to push | fork and go on there |
| Sign in again | who, where, and that nothing here was lost |
| Git is missing or old | what is needed, how to get it on this system, "Look again" |
| About, shortcuts, new version | |

**No dialog has a field for a token, password or key of a user at a service.** Secrets are typed in two places only: what SSH asks for (the passphrase of the user's own key, a PIN,
the password at a server of their own), and for an own Bitbucket Data Center the application secret its administrator hands out, beside the application id. Where a server
can have written the question, a warning says that GitHub, GitLab and Bitbucket never ask for a password or token that way. `app/tests/typed_fields.rs` reads all QML for it.

**Decided while the questions of SSH were written** (2027-01-02):
- One at a time, in the order they came, over whatever is open; a clone's dialog stays under it. Closing one in any way says no.
- It goes by itself when nobody waits for it any more: the operation ended, or the key was touched.
- It can open under the user's hands. So it takes no key, no click and no Esc until nothing came for half a second; what came before was meant for something else. Then the keyboard
  starts in the field for a passphrase or PIN, which stay on this computer, and on Cancel for everything that can go to a server.
- A password over SSH is never asked for at the public services, nor at the server of an account: that is declined, and the failure says so.
- A password names the server first. The user's name there stands on a line of its own and is cut, as it comes from the address of a remote and can be made to look like a server.
- A server that no remote names, and a name with letters outside ASCII, get a hint; the second with its plain form (`xn--…`).
- Words of `ssh` about a changed key can be written by a server. The server is named, with the way to take its old key out, only if no other server can have said it.
- The notification says "Git waits for your answer." and no key, user or server: a locked screen shows it too.
- One for a repository that is not open names it in the first line.
- While the window is not active, a notification calls, unless notifications are switched off, and the desktop marks the window.

**Decided while these were written** (2027-01-01):
- Clone: `owner/name` typed as an address means GitHub. Submodules come along. Esc stops a clone that runs.
- A submodule that stands at its commit goes along with a switch, a pull, a merge and their undoing; one that the user took elsewhere stays. If it can't, the banner says so.
  "Update submodules" (menu Repository) fetches what is missing, and refuses while a submodule has commits that are on no branch.
- Create: always with `.gitattributes` and a first commit. Publish: private unless the user chooses otherwise.
- Trust: the focus starts on Cancel, and a yes counts only for exactly the programs listed.

**Decided after the first review of the screens** (2027-01-01):
- A dialog about the open repository closes when another repository or worktree opens, and a click on a row of one that is no longer open does nothing.
- A question that comes after its repository was left names it and its folder in the first line.
- A small dialog stays until its command succeeded and keeps what was typed if it failed.
- When the chosen account is signed out, no other is chosen for the user.
- An error over a dialog that stays open offers no "Try again": the dialog's own button is that.
- "Bring something back…" (menu Repository) lists the last operations. What can't be taken back in one step is looked at there and comes back only beside what is there:
  a commit as a new branch, a file as a copy. The banner of such an operation leads to it.
- The form for a company's own server has a note for its administrator with what has to be registered.

**Decided while the preview of a pull request was written** (2027-01-01):
- It compares with the base as the remote had it at the last fetch. Only the base can be changed: the branch is always the one that is checked out.
- A conflict does not stop a pull request from being created. A base that is only on this computer can be previewed, but not used.
- If the branch has diverged or needs a force push, nothing is sent first; the page shows what the remote has.
- Discarding a repository among the files is always asked, also when the question is turned off.

## 6. Settings

Accounts (15), Integrations (editor, terminal, own commands), Git (name, email, default branch, which Git), Appearance (system, light, dark; accent; text size; tab size; date
form; worktrees in the toolbar), Notifications, Prompts (what is asked before discarding, stash, force push, undo…; what to do with changes when switching), Advanced (background fetch,
state in the list, new version, log), Accessibility (underlined links, marks in the diff, motion). A change counts at once, except name and email, which have "Save".
Repository settings: remote, ignored files, name and email here, account, fork.

The view options of the diff are on the Appearance page, the warning about long summaries on Prompts (2027-01-01).

"Choose…" beside the Git program opens the system's dialog; what is chosen is tried at once, as if it had been typed (2027-01-02). In a Flatpak the button is not there: Git runs at the
host, and the dialog would hand over the path of a copy inside the sandbox. The path can be typed.

**Left out on purpose** (2027-01-02):
- **Checking the spelling.** Qt has no checker. Each system has another one, Linux none that is always there, and a dictionary for every language people write in would have to be shipped
  and kept up to date. A wrong one that underlines half of a message is worse than none.
- **Pushing right after every commit.** A commit can be undone and amended freely only until it was pushed, and the app's safety lives from that moment in between. "Push origin" is one press
  or `Ctrl+P` away.
- **A choice of title bar.** There is one, which holds the menus and follows the system: its buttons, their side and order, and what a double click does. The bar of the system would
  take a second row and say nothing new.
- **Number formats.** Numbers here are short counts, line numbers and sizes, which every region reads alike. Dates, which differ, have their setting.

## 7. First start

Welcome (8): the three services, or "Continue without signing in". Then name and email for commits, filled from Git if it knows them. Then "Let's get started" (10).
GitHub's sign-in shows its 8-character code large, with "Copy" beside it and "Copy the code and open the browser" (copied by the click, as Wayland ignores what no click stands behind): the user confirms it there. Beside the code stands for which server it is, and that it belongs nowhere else.

The welcome comes once and ends with name and email or "Not now".

## 8. Banners, errors, offline

- A banner for what just ended, with the way back: "Merged longer-bow into main. **Undo**". It stays until the next action or its ×; screen readers hear it.
- An error says what happened, what became of the work, and what to do; Git's text is under "Details", which can be copied.
- Offline: the button says "Offline · last fetched yesterday"; nothing pops up. What runs in the background never shows a dialog.
- A warning about rules names the branch as the remote calls it. That there may be more rules than the service shows is said only beside those it did show.

**Decided while suggestions and news were written** (2027-01-01):
- After a discard the banner says that the work is in the trash; its button says "Bring back what was staged", since that is all it can do.
- An emoji goes into the message as the character, not as `:name:`: every service and terminal shows it. In suggestions nothing is chosen at first, so Enter and Tab do what they always do.
- News comes as a system notification while the window is not active, otherwise as a banner. A new version is told once per start.
- Cards for the service are hidden when they can't be used; the menu still gives the reason.

## 9. Menus and shortcuts

GitHub Desktop's, with `Cmd` for `Ctrl` on macOS and its usual places there.

| Menu | Entries |
| --- | --- |
| File | New repository `Ctrl+N` · Add local repository `Ctrl+O` · Clone repository `Ctrl+Shift+O` · Settings `Ctrl+,` · Install the command asya-for-git (macOS only) · Exit `Ctrl+Q` |
| Edit | Undo · Redo · Cut · Copy · Paste · Select all · Find `Ctrl+F` |
| View | Changes `Ctrl+1` · History `Ctrl+2` · Repositories `Ctrl+T` · Worktrees `Ctrl+Alt+W` · Branches `Ctrl+B` · Go to summary `Ctrl+G` · Stashed changes `Ctrl+H` · Filter changes `Ctrl+L` · Full screen `F11` · Text size `Ctrl+0` `Ctrl++` `Ctrl+-` · Pane wider `Ctrl+9`, narrower `Ctrl+8` |
| Repository | Push `Ctrl+P` · Pull `Ctrl+Shift+P` · Fetch `Ctrl+Shift+T` · Remove `Ctrl+Backspace` · View at the service `Ctrl+Shift+G` · Terminal ``Ctrl+` `` · Show in folder `Ctrl+Shift+F` · Editor `Ctrl+Shift+A` · Other editor `Ctrl+Shift+Alt+A` · Create issue `Ctrl+I` · New worktree `Ctrl+Shift+W` · Update submodules · Get large files · Bring something back · Settings |
| Branch | New `Ctrl+Shift+N` · Rename `Ctrl+Shift+R` · Delete `Ctrl+Shift+D` · Discard all `Ctrl+Shift+Backspace` · Stash all `Ctrl+Shift+S` · Update from default `Ctrl+Shift+U` · Compare `Ctrl+Shift+B` · Merge `Ctrl+Shift+M` · Squash and merge `Ctrl+Shift+H` · Rebase `Ctrl+Shift+E` · Compare at the service `Ctrl+Shift+C` · Branch at the service `Ctrl+Alt+B` · Preview pull request `Ctrl+Alt+P` · Create or view pull request `Ctrl+R` |
| Help | Guide · Shortcuts `F1` · Report a problem · Show logs · About |

`F10` or `Alt` alone puts the keyboard into the menu bar and out again. What makes no sense now is disabled. Enabling is decided in the core.

## 10. Accessibility

Every control has a role, a name and a state. `F6` goes from part to part, `Tab` inside, arrows in lists. Focus returns to where it came from. Changes that nobody caused by a key are
announced politely: a finished push, a banner, a failed check. Nothing relies on colour, hover or dragging alone: reordering, squashing and cherry-picking have menu entries.
