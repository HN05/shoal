# Repositories

Use `shoal repo ls` to find a repository's number and checkout.
On a terminal, `shoal repo` opens the repository menu. See also
[repository config](config.md) and [sharing across machines](network.md#shared-repositories).

## Register a repository

```sh
shoal repo add /path/to/project --name my-project   # A local checkout, in place
shoal repo add https://github.com/owner/repo         # Clone a URL
shoal repo add https://github.com/owner/lib --path ~/src/lib
shoal repo ls
shoal repo rename my-project web
```

Register a local checkout in place, even without a remote. Shoal leaves
its files where they are. **Deleting the registration later deletes that
checkout**, including unpublished work. For a URL, Shoal clones into
`.checkout` under the repository directory unless you give a new directory
with `--path`.

Shoal recognizes an existing registration by normalized origin (SSH or
HTTPS, with or without `.git`) or canonical path. Repeating a URL with
a different checkout path fails.

Names default to the source basename without `.git`. Choose a unique name
with `--name` or `repo rename`. Avoid numbers and selector forms like
`r12`. Shoal adds a suffix to inferred names that look like selectors.

### Repository numbers

Use the number in `repo ls`. A hub assigns numbers across machines by
origin, with a separate number for a second checkout on the same machine.
A local number can change when the machine reports to the hub.

### Repository directories

New workspaces normally go under
[`machine.root_dir`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine),
in `~/shoal/<name>` by default. Collisions add `-2`, `-3` and so on.
A checkout already one level below the repository directory can reuse it.
If registration or creation times out after 30 seconds, check the daemon's
write access to the volume.

### Spotlight on macOS

On macOS, Spotlight does not index a `root_dir` Shoal creates. The `root_dir`
is a symlink to `<parent>/.<name>.noindex`, a directory Spotlight skips by its
name. `~/shoal` still leads to every workspace, while Shoal and Git show the
real paths.

Shoal uses an existing `root_dir` as it is.
[`repo move`](#move-repositories-to-a-new-root) moves it out of Spotlight, or
back with `--regular-dir`. The [repositories design](../design/repositories.md)
says why.

## Select a repository

A command that takes a registered repository selects it by its number, its
ID, its source URL, its path or its name, such as `--repo 3`. A command that
omits it uses the repository of the current registered checkout or
workspace, else one a terminal picks.

- A selector made only of digits is always a number. Write a path of digits
  as `./12`.

- A name from `--name` or `repo rename` is unique. A name Shoal inferred from
  the source selects the repository only when no other has it.
- IDs and sources take precedence over paths.
- A name still selects its repository when a path in the current directory has
  the same spelling. When that path is another registered checkout, the
  selector is ambiguous, and the error lists both matches.

## Repository menu

Press Enter to start an agent, Ctrl-A to register, Ctrl-R to rename,
Ctrl-O to show local config, Ctrl-S to start a configuration agent or Ctrl-D
to delete.

## Default branch sync

```sh
shoal repo sync              # The current repository
shoal repo sync web
```

The daemon keeps each registered checkout's default branch in sync with its
remote. It syncs when it starts, every minute, and right after `shoal merge`
merges a PR or a watch sees a linked PR merge. `repo sync [repository]` syncs
at once and reports the result or the error.

A sync first records the URL of the checkout's `origin` remote, which other
machines of the network match the repository by. A failed fetch still records
it, so after adding a remote, `repo sync` makes it show at once.

A sync fetches the default branch's upstream remote and the default remote.
It then fast-forwards the local default branch. When the checkout has another
branch checked out, the sync moves only the ref.

A sync leaves the local default branch unchanged when:

- the branch is ahead of its remote;
- it has no upstream, or the fetch fails;
- it has diverged from its remote;
- it is checked out with uncommitted changes, or checked out in a workspace.

A full disk or a held lock can stop a fast-forward after Git wrote the files
and the index but before it moved the branch. The checkout then shows the
update as staged changes, and the next sync moves the branch. A fast-forward
that stopped while writing files leaves changes for you to clean up.

A workspace's [overview](workspaces.md#overviews) shows its last sync and its
error. Once syncs have failed for 30 minutes of the machine being awake, the
repository joins the [inbox](workspaces.md#inbox), and one `sync_failed` alert
tells you.

A sync never pushes and never moves a workspace's branch.
[`shoal refresh`](branches.md#refresh) fast-forwards one when you ask.

## Contributions

```sh
shoal contribute https://github.com/owner/repo/issues/68
shoal contribute https://github.com/owner/repo --branch fix-typo
```

Use `contribute` for occasional work in someone else's repository. Supply
a repository, issue, PR or branch URL. A repository URL alone starts a space
without a worktree. The [start options](workspaces.md#branches) also apply
here.

Shoal reuses an existing registration. For a new clone without push
access, Shoal creates or reuses a fork on GitHub, Forgejo or Gitea.
The `fork` remote becomes the default push destination and
[`pr open`](issues.md#open-a-pr) opens from it.

### Remove a contribution

The cleanup sweep removes a contribution as `repo rm` does, once nothing of it
has been left for
[`[cleanup] grace_minutes`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup).
Something is left of it while it has:

- a running `shoal contribute`;
- a workspace, a queued agent, a space without a worktree or a pending issue
  proposal;
- a kept branch, or a resource another repository's workspace borrows;
- an unexpired [checkpoint](removal.md#checkpoints), removal
  record or removed space's [files](files.md);
- changed files, a stash or a Git operation under way in its checkout;
- commits in its checkout that no branch or tag its remotes advertise has.

From the start of the removal, Shoal refuses new workspaces, queued agents and
spaces without a worktree in it. Once it is removed, a `repository_removed`
alert tells you, and names your fork when the clone pushed to one.

The fork stays on the forge, where a later `contribute` reuses it. Delete it
there when you no longer need it.

## Git profiles

```sh
shoal start web --git-profile work
```

[`[machine.git_profiles]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#git-profiles)
names sets of Git settings. A top-level `git_profile` in repository or global
config selects one for new worktrees. `--git-profile` on `shoal start` or
`shoal worktree add` overrides it for one creation. Without a selection, Shoal leaves Git's settings unchanged.

Shoal refuses an unknown `--git-profile` before it creates anything. An unknown
configured profile leaves a failed workspace, to inspect or remove.

Shoal writes the profile's settings into Git's per-worktree config before setup
runs. Other worktrees keep their settings. Reopening or preparing a workspace
does not apply them again, and a reopen refuses `--git-profile`.

Shoal enables Git's shared `extensions.worktreeConfig` setting when needed. It
refuses a repository whose shared config sets `core.worktree` or
`core.bare = true`. Move those settings to the main checkout's
`config.worktree` first.

## Delete a repository

**Back up anything you need before confirming.** `repo rm` stops managed
work and permanently deletes the checkout, including an in-place checkout
with uncommitted or unpushed changes. It removes spaces, resources, seeds,
shared caches and local config.

```sh
shoal repo rm web
shoal repo rm web --machine desk
shoal repo rm web --all
```

### Other machines

By default Shoal prefers the local registration. If only one other machine
has it, deletion runs there. For several remote matches, choose on a
terminal or repeat `--machine`. Use `--all` for every registration.
Shoal checks by name then origin. An offline target blocks deletion
before it starts.

### Confirmation

Check the machine and checkout path. The preview flags uncommitted
files and counts unpushed commits in workspaces and held worktrees.
It omits the checkout's own changes. Run `git status` and check for
unpushed commits in the checkout before confirming.
`--yes` skips confirmation and is required without a terminal or with
`--json`.

### Refusals and failures

Wait for active setup to finish. Shoal refuses redirected paths, a working
checkout marked bare and deletion that would include another registration
or Shoal state.

**`--force` also deletes external linked worktrees, including locked ones
and their changes.** Without it, those worktrees block removal. Worktrees
a space only holds already count as managed.

Completed deletions stand after a failure. The repository blocks new work
until removal finishes. Retry the command after fixing the reported cause.
Startup resumes interrupted removal without forcing external deletion.

## Move repositories to a new root

```sh
shoal repo move /Volumes/Work/shoal -y  # Save root_dir, then move
shoal repo move -y                      # Move into the configured root_dir
shoal repo move --regular-dir -y        # Keep root_dir a regular directory
```

`repo move` moves each repository directory outside `root_dir` into it. A
directory moves whole, with its URL clone, workspaces, seed and shared caches.
It keeps its name, or takes a suffix when the name is taken. A root on another
filesystem is copied, then the original is deleted. A checkout or workspace
placed outside the repository directory stays where it is.

A path argument is saved as the global `root_dir`, and the daemon reloads it
before the move.

On macOS, the move puts the repositories into the
[directory Spotlight skips](#spotlight-on-macos) and makes `root_dir` the link
to it. It refuses when `root_dir` holds other files. `--regular-dir` keeps
`root_dir` a regular directory: it replaces that link and moves the
repositories back.

### Confirmation and agents

On a terminal, `repo move` runs [its checks](#checks-before-a-move), then lists
the directories to move, the spaces without a worktree whose files move, and
the commands and agents running in them. Then it asks. `-y`/`--yes` skips the
prompt. Scripts and `--json` need it. `--json` returns each moved
`repository`, its old directory as `from` and its old `workspace_paths`.

The move stops those commands and agents as [`shoal stop`](load.md#shoal-stop)
does. Once the move is done, or has failed, it queues their agents' restores
as `shoal resume` does. The agents continue their sessions in the new paths. A
workspace's stopped commands go to its restored agent. Without one, they stay
for `shoal resume`.

[Trust entries](agents.md#launchers-and-trust) for the old paths move to the
new ones.

### Checks before a move

Shoal checks every repository before the first one moves. The move is refused
while a repository directory has:

- a running space without a worktree, queued agent launches or a starting CI
  job;
- a queued or running review, or an import reading a package into it;
- a workspace in another lifecycle operation;
- a checkout leased as a repository resource;
- another repository's checkout or workspace, or Shoal's state;
- a process with its working directory inside it, other than the commands and
  agents the move stops. Leave those directories first.

A Git command the daemon itself runs there counts only after Shoal has waited
up to a minute for it.

### Spaces without a repository

The files of a [master session](workspaces.md#spaces-without-a-repository) and
of any other space without a repository move with the repositories into the
new root. They are its temporary directory, attached files and kept imported
session files. They move whether the space is running, stopped or removed, and
the space runs from the new root from then on. A running space without a
worktree stops and restores as the agents do.

The move deletes the `.tmp`, `.attachments`, `.sessions` and `.imports` these
spaces without a worktree leave in the old root. It refuses while an import
reads a package into that root.

### Interrupted moves

Shoal records the move before anything moves. A failed or interrupted move
rolls back, or finishes once the directory has arrived. Until the next
`repo move` or daemon start completes it, the repository refuses other
changes.
