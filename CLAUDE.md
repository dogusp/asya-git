# Asya for Git

The owner's own Git client for **Linux, Windows and macOS**: Rust core, Qt Quick interface. Its layout, flows, menus and shortcuts are
those of GitHub Desktop, its look is that of Asya Mail and Asya Drive, and it works with **GitHub, GitLab and Bitbucket** alike.
It stands on its own: no code is shared with the owner's other projects.

**State (2027-01-02): 1.0.1 is released (tag `v1.0.1`). It offers GitHub alone, tried for real with the app on Linux (KDE, Wayland), Windows Server 2025 and macOS;
GitLab and Bitbucket follow in a later version.** `docs/ARCHITECTURE.md`, `docs/DESIGN.md` and
`docs/ROADMAP.md` say how: read them before any work, and the project's open tasks (see "Tracking").

## Hard rules

- **Never lose the user's work.** Every change to the Git engine is judged by this first: uncommitted changes, commits and stashes
  survive every operation, a crash and a full disk. What discards something can be taken back or asks first. The `git-engine` skill
  has the rules; a change there comes with tests that try to break it.
- **Sign-in is simple and only in the browser** (the owner's rule, 2026-12-31), for all three services: a button opens the system's
  browser, the user allows it there and comes back. The app **never** asks anybody to type or paste an API token, app password or
  personal access token, not even as a fallback. One sign-in serves push, pull and the service's API. Without any sign-in, local work
  and every remote that the user's own Git setup reaches keep working.
- **The repository's content is untrusted input.** File names, commit messages, diffs, branch names, remote URLs, a repository's
  configuration and what services answer are written by strangers. Nothing in them runs, loads or reaches a shell or an option of `git`.
- **Secrets.** Tokens only in the system's credential store; never in files, logs, command lines, remote URLs, fixtures or commits.
- **Everything is written in English**: code, comments, docs, test names, messages, commit messages, and the interface, which has no
  translations.
- **Free and open source, forever**: GPL-3.0-or-later. No paid tier, no ads, no telemetry, no server of ours; nothing phones home.
- **Linux, Windows and macOS**, all three in the first release. What belongs to one system lives behind a small interface in a file of
  its own, never scattered as `cfg` branches through logic. A system counts as supported only after the app ran on it.
- **The same product on every desktop.** No Kirigami, desktop styles, KDE Frameworks or anything one desktop alone has; on Linux
  only freedesktop standards and portals, Wayland first, X11 too. Our own controls draw everything; fonts are bundled.
- **The boundary.** All logic and state live in Rust (`crates/`); QML only draws and reports input. C++ only for shims Qt offers no
  other way to reach.
- **GitHub Desktop is the model, not the source of the brand.** Never use GitHub's name, logo, mascot or illustrations as our own.
  Its code is MIT-licensed: anything taken from it, a sentence or an icon included, keeps its notice.
- **The repository is public** (github.com/dogusp/asya-git; the owner, 2026-12-31). Nothing private goes in: no real repositories, addresses, host names,
  IPs or credentials. Check the diff before every commit. The commit email is the GitHub noreply address (set in this repo's config).
- **No shortcuts.** No stubs, hard-coded answers or "for now" paths; causes are mended, not symptoms. Tests are complete, and what talks
  to a service is done only after its live test passed against a test account.
- **Verification is real.** Something works only after it ran; say on which system and desktop.
- **Decisions are recorded**, each with its date in the list below and its reasoning in the docs.

## How to work (the owner's standing rules, from Asya Mail and Asya Drive)

- **Decide and continue** by industry standards and by what is easiest for the user, and write the reason down. What the owner decides:
  the scope, the name, anything that needs their own hands (registering the app at a service, a payment). **The look**: screens are
  drawn first, on the design canvas. The first eighteen are approved; the rest are drawn in the same language and built without waiting
  (the owner, 2026-12-31), and what the owner doesn't like is changed afterwards. Words in the interface are not asked
  about; they follow the voice of `docs/DESIGN.md`.
- **End to end.** A milestone goes through every layer (core, bridge, interface, tests, docs, CI) to production quality.
- **Write first, build once.**
  1. Agents write their whole part: code, docs and complete tests. They compile and run nothing (`cargo fmt` is fine), so they read
     the types they use at their source and their own diff from start to end.
  2. Agents review every part by reading. The writer mends what is found.
  3. Everybody works in this checkout, each in an area of their own; two parts that need the same file come one after the other. Agents
     never stage, commit, push, stash, reset or check out, and start no agents of their own.
  4. The build starts when all code is written and reviewed, without asking (the owner, 2026-12-31). The main session builds once: `cargo fmt --all --check`, `cargo check`, `cargo clippy
     --workspace --all-targets -- -D warnings`, all tests, then the app itself. It mends what falls itself, never an agent, and then
     only what fell and what the mend touched runs again. Never two cargo runs in one target folder.
  5. "Not built" is said plainly until that build was green.
- **At most five agents at the same time**, reviewers included. When the usage guard speaks, no new ones.
- **The agents** are in `.claude/agents/`: `rust-core`, `git-engine`, `provider-api`, `platform-integration` for the core; `qml-ui` for the
  interface after `ux-designer`; `test-engineer`; `code-reviewer` for every part and `security-reviewer` where its area is touched;
  `release-engineer`. **Skills** in `.claude/skills/`: `git-engine`, `provider-apis`, `cxx-qt-bridge`, `qml-controls`, `testing`, `release`.
  Read the relevant one before working in its area.
- **On the computer's own screen.** Tests that open the app, and runs to look at it, happen where the owner can watch, with made-up data
  only; simulated input goes only into the test's own window. CI has no screen and stays hidden.
- **No stress tests.** A test runs once, and when it passes the work goes on. One that falls now and then is understood and mended.
- **`main` only.** No feature branches, no worktrees. The main session stages by path, never `git add -A`, and reads
  `git diff --cached` before every commit. No `git stash`, `reset --hard` or `clean` in the shared tree.
- **Commit and push to `main` without asking**: the owner's standing approval for this repository (2026-12-31). Small commits; one of code
  that was not built yet says so. No AI attribution trailers.
- **A pull request starts no CI**: no workflow has the trigger `pull_request` or `pull_request_target`.
- **Every release is installed and tried on Linux, Windows and macOS** before it goes out, and **never without the owner's word**: no tag,
  no GitHub release, no package published.
- **`.claude/settings.json` and `.claude/hooks/` run code** on the machine of anyone who opens the repository in Claude Code: changes to
  them are reviewed like executable code. Tests: `python3 -I -m unittest discover -s .claude/hooks -p 'test_*.py'`.
- **Nothing is left lying**: scratch files go into `target/tmp` and are deleted when the part is done.

## Tracking

Tasks, their state and notes live in the owner's private Obsidian vault, not in this repository; the memory of this project says where.
Before work: find or open the task. While working: `doing`. At the end: its result, then `done`. What is found and not mended at once
becomes a task. Nothing from the vault is copied into this repository.

## Design decisions

- **Rust + Qt Quick with `cxx-qt`** (2026-12-31), as in Asya Mail and Asya Drive.
- **The Git engine is the real `git` program** (2026-12-31), as in GitHub Desktop: hooks, LFS, signing and credential helpers behave as in
  the terminal. Shipped with the app on Windows and macOS, a dependency of the package on Linux. Not `libgit2` or `gitoxide`.
- **The look comes from Asya Mail** (2026-12-31): its Theme and controls are the model, written here again.
- **The first release has all three services** (2026-12-31): sign-in, the list of repositories, clone, publish, pull requests (merge requests
  at GitLab) and CI state, with GitHub Enterprise, self-hosted GitLab and Bitbucket Data Center.
- **Everything planned is in v1.0.0** (2026-12-31, the owner): every open task of the vault comes out with the first release, nothing is put off.
- **GitLab and Bitbucket come after v1.0.0** (2027-01-02, the owner): 1.0.0 goes out without their live tests. Their code stays; a build offers their sign-in, own servers included, only
  when it has their registration (`Client::is_offered`).
- **Sign-in in the browser only** (2026-12-31, the owner; see Hard rules). Bitbucket seems to need a client
  secret for it: if its documentation offers no way without one, that value stands in the app, as in Git Credential Manager (the owner agreed,
  2026-12-31). It is then public and protects nothing, so no part of the design relies on it. GitHub and GitLab get none.
  A company's own Bitbucket Data Center checks the secret of the application its administrator registered: its form alone asks for that, never for a token of a user.
- **Name: Asya for Git** (2026-12-31, the owner; "Asya Git" for the first hours). "Asya for Git" wherever a person reads it, a form that the Git
  trademark policy (https://git-scm.com/about/trademark) allows without permission; `asya-for-git` for packages, programs and the app id;
  the repository and its folder stay `asya-git`. Never "Asya Git" or "AsyaGit" in the interface, packages or texts.
- **Worktrees are in the first release** (2026-12-31, the owner). Their part of the toolbar, between repository and branch, is always shown by
  default; a setting hides it.
- **A native Git client** (2026-12-31, the owner): nothing that belongs to one service alone, such as Copilot, and no AI help. What all three
  services have stays: sign-in, lists of repositories, publishing, pull requests, checks.
- **Packages** (2026-12-31, the owner): Flatpak, AppImage, `.deb`, `.rpm`, Windows `.exe`, macOS `.dmg`; CI as in Asya Mail and Asya Drive.
- **Repository and sidebar are one width** (2027-01-02, the owner): one line makes both wider, the rest of the toolbar keeps its widths; the list of repositories lies over the sidebar without floating.
- **Icon** (2027-01-01, the owner): a branch leaving the main line, in the blue of Asya Mail. The drawing is in `packaging/share/`; `packaging/icons.py` makes the other files from it.
