# Workspaces

Start a workspace for an agent to edit files in its own Git worktree.
For discussion,
[start a space without a worktree](#spaces-without-a-worktree). To use another
checkout without starting another agent, [add a worktree](#add-a-worktree).

```sh
shoal start my-project --branch fix-login
shoal start my-project --issue 34 --prompt "Check the timeout first"
shoal list
shoal inbox
shoal status s3
shoal view s3
shoal view s3/sessions
```

Use the space number (`s3`) to manage the assignment and the worktree
number (`w12`) to target its files. [Children and copies](create.md) explains
how to choose a parent, fork a session or start from another workspace.

## Start from a link

`shoal start <link>` takes an issue, PR, CI run or branch URL. The link selects
the one registered repository with the same origin. `-r`/`--repo` selects one
explicitly and must match the link. For a remote that is not registered, a
terminal offers to register it; otherwise the lookup fails and names the
`shoal repo add` command to run. Lookups use your
[forge login](issues.md#logins). Every start starts an agent, as
[Agents](agents.md) says, and arguments after `--` go to the agent. Setup,
hooks and the ownership checks of an existing branch apply to every form.

### Issues

An issue link, `shoal start <number>`, or `--issue`/`-i` with a number or URL
starts work on an open issue. A number names an issue in the repository
`--repo` names, else that of the current registered checkout or workspace, else
one a terminal picks. `--issue` also takes `--branch`. A start on [an issue another space works](links.md#an-issue-another-space-works)
asks first, and `-y`/`--yes` starts it anyway.

The workspace already associated with the issue reopens, and an existing branch
of the issue opens as `--branch` opens it. Otherwise the start leaves the
worktree [to its agent](modes.md#start-in-a-mode), as in `worker`, or creates
the issue's branch in a mode with `worktree = true`. The issue's branch is
`<number>-<words>`: up to three title words, without filler such as "a" and
"the", within 32 characters. A title without ASCII words gives `issue-<number>`.
A failed lookup or ownership check creates nothing.

The agent's [first message](modes.md#what-an-agent-is-told) includes the
issue before any task you give with `--prompt`.

### Pull requests

Use a PR URL or `--pr 12` to fetch the head and compare it with the PR base.
Bare `--pr` opens a picker. Shoal reuses the PR's workspace and links the PR
after preparation. A failed link produces a warning.

A fork PR opens [at a commit](create.md#workspaces-at-a-commit). Omit
`--path`, `--git-profile` and `--base`. Shoal needs a forge that exposes
the PR head. Reopening can follow a new head only if local commits or
edits would survive. To contribute, [create a branch](#create-a-branch)
or [push to the fork](#push-to-a-fork-prs-head).

### CI runs

A CI run link, or `--ci` with a run's URL or the number in it, starts where the
run ran, whatever its state. A number names a run in the repository `--repo`
names, else the current one. Without a run, a terminal picks among the newest
run of each workflow and ref whose latest attempt failed.

- A run for a PR opens as that PR's link does.
- A run on a branch other than the default branch opens that branch as
  `--branch` does.
- A run on the default branch, a tag or no branch names no work, so the start
  begins as a space without a worktree in its mode.

A mode that starts a space without a worktree starts one on any run. The mode
is `--mode`'s, else the default; a PR's labels choose none. A run refuses
`--issue`, `--pr`, `--branch`, `--copy`, `--in` and a second link.

The new or reopened space links the run as related, so its watch reports later
attempts. Its agent starts on the run: its workflow, number, ref, URL, commit,
state and failed jobs, with a pointer to `shoal view ci` for their logs. A
space without a worktree on a run is named `<workflow> run <number> on <ref>`
unless `--name` names it. A scoped caller's run of another repository is
refused as [`shoal link ci`](links.md#select-items) refuses it.

### Branch links

A branch link opens the origin branch, keeping its slashes and decoding URL
escapes. Shoal reads GitHub's `/tree/<branch>`, GitLab's `/-/tree/<branch>`,
Bitbucket's `/branch/<branch>` and Forgejo's `/src/branch/<branch>` routes.

## Branches

`shoal start <repository> --branch <name>` opens the branch as `git switch`
does. An existing local branch, or a remote one named `remote/branch`, opens.
Any other name creates a new branch of exactly that name. A name that would
collide with another branch is refused, never suffixed. Full `refs/heads/...`
and `refs/remotes/...` selectors tell names apart.

A branch that already has a workspace takes the start into that workspace, as
[`--in`](agents.md#start-a-workspaces-own-agent) does, and refuses what only a new workspace takes. That
workspace reopens without setup, hooks or refresh. A branch checked out
anywhere else, including the registered checkout's `main`, is refused.

A start that names no branch, issue, PR or copy begins
[without a worktree](#spaces-without-a-worktree) in its mode, `worker` by
default, under the space's default name. This includes the picker's "Create a
new branch" and a start without a terminal. The mode tells its agent to give
the space a worktree with
[`shoal worktree add <branch>`](#a-space-without-a-worktree-gets-one) once it
knows the work, before it changes any files. That worktree starts from the
start's `--base`, unless the command names another. Flags that only a new
branch takes, such as `--path`, are refused there.

On a terminal, `shoal start` offers repositories, most recently used first. It
then asks for a new branch or picks among existing branches, open issues and
open PRs; a chosen issue or PR opens as its link would. The branch picker asks
the remotes for their current branches. A local branch wins over a remote one
of the same name and stays as it is. A remote branch is fetched into a new
tracking branch, or fast-forwards a matching local tracking branch without
dropping commits only it has. An ambiguous remote or an unrelated local branch
fails.

### Base branch

A new branch starts from the repository's default branch: `origin/HEAD`, or
without `origin` the only remote's HEAD. Several remotes without `origin` are
ambiguous. When the remote has no symbolic HEAD, Shoal asks it with
`ls-remote` and caches the answer; `git remote set-head origin --auto` updates
it. Without remotes, the registered checkout's current branch is the default,
and a detached checkout needs `--base`.

A new branch starts from the local default branch as the [sync](repo.md#default-branch-sync) left
it; creating it never fetches. `--base REF` starts it from any commit that
resolves locally, first fetching a remote branch it names. Shoal records the
resolved base for `shoal diff` and workspace reviews, and
[`shoal branch base set`](#stacked-workspaces) changes it later.

`--base` also takes a space of the repository, by its number or ID, and the
new branch then starts from that space's branch and
[stacks](#stacked-workspaces) on it. A number or an ID always names a space:
write `refs/heads/1234` for a branch named `1234`, and `1234567^{commit}` for
a commit whose short ID has only digits.

`--base` resolves when the worktree is created, which for a start the
[queue](queue.md#preparations-that-wait) holds is once the start leaves it. A
space's branch is read then, as it is at that moment. Until the space has a
branch with a worktree, such as one whose agent has yet to add a worktree or a
workspace still preparing, the preparation waits. A space removed before then
fails the creation, which the new workspace's coordinator hears of, as a base
ref that is gone does. A start without a worktree records its `--base`
instead, and `shoal worktree add` is refused while no worktree can build on
it. The space must run on the caller's machine, where the start then stays.

A workspace on an existing branch diffs against the local default branch, or
against its opening commit when it is on that branch or it is unavailable.
`--base` sets the ref `diff` and `{diff_base}` compare against instead, for a
new worktree only. A space it names gives its branch, read and stacked on as
for a new branch.

### Suffixes

Shoal suffixes only the branch names it derives, such as an issue's or a
copy's; a name you type is refused instead, as [Branches](#branches) says. A
derived name that a local branch, a known remote branch, a branch namespace or
a retained Shoal record takes gets `-2`, `-3` and so on on its last
component. When a shorter branch blocks it, that component takes the
suffix: `feature` makes `feature/topic` into `feature-2/topic`. Other
components stay literal. A suffix never changes the space's name.

Names Git reads as a revision are reserved: `HEAD`, `@`, and hexadecimal names
of exactly 40 or 64 characters, a full object ID in either object format.
A derived name takes a suffix for them. A typed name, and opening an existing
branch of such a name, is refused.

### Worktree directories

A workspace's directory is named from its branch. Every character other than
an ASCII letter, a digit, `-` or `_` becomes `-`. Leading `-` and `_` are
dropped, the name is cut to 64 characters, and an empty one becomes
`workspace`. It takes `-2`, `-3` and so on while another workspace of any
repository has a directory of that name. The directory never moves.

Directories default to the repository's Shoal directory. `start --path <dir>`
puts this workspace in an exact new directory, relative to the current
directory, with `~/` allowed. An existing path, or one that overlaps Shoal's
state, a checkout, a workspace or another repository's directory, is refused.
Reopening a workspace accepts its current path but cannot move it. A custom
location has the same setup, ownership and cleanup rules as the default one.

## Spaces without a worktree

```sh
shoal start my-project --mode chat
shoal start my-project --mode plan --issue 42
shoal start --mode chat --read 7 --prompt "Review the changes in space 7"
```

Start a space without a worktree to discuss a repository or coordinate work.
Its agent runs in the repository's registered checkout. Modes with
`worktree = false` start one, such as `chat`, `plan` and `coordinate`. Name a
repository, use an issue URL, start in a checkout or pick a repository. The
agent's launcher must use only placeholders available there.

You and other spaces share the checkout, so Shoal refuses the edit tools of a
Claude Code or Codex agent there. The agent [adds a
worktree](#a-space-without-a-worktree-gets-one) first. To look at another
space's live work, committed and uncommitted, start the space with `--read`,
or give it [read access](#give-a-space-access-to-a-worktree) while it runs.

`--issue` links the issue, and the space takes the issue's title as its name.
The agent starts on the issue with its mode's instructions. `--issue` without
a value offers the open issues, only those with the mode's `label` where the
mode has one. Without a task or item, the agent waits for you.

Use `--here` to stay in this terminal. Otherwise the terminal host chooses the
place. The mode's `focus` overrides `terminal.focus`. With neither set, a
space without a worktree or a task opens focused. A clean exit of its agent
sends no alert.

### Spaces without a repository

Run `shoal start --mode orchestrate` for a master session, which coordinates
across repositories. Modes with `repository = false` use the global settings
and start in `root_dir`. Omit repository, issue and `--in` arguments. The
space keeps its original directory and `TMPDIR` even if the configuration
changes. Removing it removes its descendants across all repositories.

`orchestrate` holds the `control_any_space`
[permission](modes.md#permitted-actions) at `"direct"`, so its scope reaches
every space on the machine, under the [scoped workspace
commands](modes.md#scoped-workspace-commands) rules. It lists and reads them,
sends their agents alerts, opens threads with them and answers theirs, stops,
queues and removes them, and resumes the agents it or the spaces below it
stopped. It decides only the requests routed to it, with a grant. Merging, PR
verdicts, CI approval and your alerts stay with you.

`--repo`, or an issue or PR URL, names the registered repository a command
acts in. There the space:

- reads, opens, comments on, labels and edits issues,
- comments on PRs,
- lists CI runs, and reruns or cancels a PR's checks,
- watches issues, PRs and runs,
- sends forge API requests.

It does these under its [permissions](modes.md#mode-permissions) as that
repository's config resolves them. Its proposals go to you as that
repository's. Through `--space` it acts on a space's items as a coordinator
does. It opens no PRs and links nothing.

In a repository that is not registered, it only opens an issue, named by its
URL. Its `issue_other_repositories` permission, resolved in the global config,
must be `"direct"`. It reads such a repository only through a space whose own
repository reads it.

Its attached files stay in the `.attachments` of the `root_dir` it started
in, also when `root_dir` changes later. The daemon marks that directory with
its state directory, as it marks `.tmp`. [`shoal repo
move`](repo.md#move-repositories-to-a-new-root) moves both with the
repositories. [`shoal move`](move.md) refuses such a space.

## Space names

A space's name is the label that lists, tabs and notices show. It is one line
of printable characters at most 40 terminal columns wide, where a wide
character such as a CJK ideograph or an emoji takes two, and at most 160
bytes. Shoal trims whitespace around it and collapses inner runs to one space.
It refuses control characters, bidirectional overrides, and a longer name
someone sets; a name Shoal derives is cut to fit, ending with `…`. A name never selects a space and names no file,
directory, variable, session or branch, so names may repeat and renaming one
moves nothing.

A new space takes the first of these names:

- `--name`.
- For a CI job's workspace, the job's name.
- The title of the issue or PR it is started on or linked to.
- For a workspace, its branch as given, or without one the base and the short
  commit, such as `main at 84d4405`.
- For a space without a worktree, `<repo> <mode>`; for a master session, its
  mode, such as `orchestrate`.

Only `shoal set --name` changes it later. A branch rename leaves it as it is, and
`shoal restore` gives a workspace back the name it had.

### Labels

Give a space labels when you create it. Repeat each flag to add or remove
several labels in one edit.

```sh
shoal start --label ios --label gpu=amd
shoal set s42 --add-label gpu=nvidia --remove-label gpu
shoal set r12 --add-label ios
shoal set m. --add-label xcode
shoal set w3 --add-label benchmark
shoal set profile.codex --add-label review
shoal set resource.phone --add-label ios
shoal set resource.devices.tablet --add-label ios
```

Shoal compares the whole string. Removing `gpu` leaves both `gpu=amd` and
`gpu=nvidia`. Assigning a label twice has the same effect as assigning it
once. When one edit adds and removes the same label, removal wins.
Label filters use `/`, `:`, `,` and a leading `-` as selector syntax.
Use the edit flags for literal labels containing these characters or an
empty string. Selector filters cannot match those names directly.

Omit the value of `--add-label` or `--remove-label` to pick a visible label.
For additions, the picker and shell completion offer visible Shoal labels
that the target kind accepts. For removals, both show only labels in the
target record or configuration layer.

Edit a space you control or a worktree you can write. A space keeps its
labels when it moves. A child, its worktree and its linked issues each
keep their own labels. Use `issue edit` and `pr edit` for forge labels.

Repository label edits use the [shared repository config](network.md#shared-repository-settings)
even for an unshared registration. Only the user can make those edits.
Use `config set --repo r12 labels '["ios"]'` to replace the machine-local
array. Machine edits use this machine's global config. Use `m.` for this
machine or its number on the network. Profiles and resources use the local
repository config when the repository defines them and the local global
config otherwise. Shoal uses the current space's repository or, outside a
space, the registered checkout containing the working directory.
Each edit requires permission to change that layer.
The result shows the sources that still supply a removed label.

```sh
shoal view labels
shoal view m/labels
shoal view s42/labels
shoal view r:ios/s/labels
shoal view m:xcode/s/labels
```

The first command counts visible entities of each kind once per label.
The others group labels by entity and show every source. The last two
select spaces by a label on their repository or machine. Shoal reports
incomplete results when a source such as a forge cannot answer.
Use [current selectors](../design/cli.md#current-entities) such as
`s./labels`, `r./labels` and `pr./labels` to follow the current context.
[Built-in labels](../design/cli.md#entity-labels) reflect current state
and are read-only on their own kind.

### Edit a space

`shoal set [SPACE]` changes the display name, [queue priority](queue.md#priority),
[labels](#labels), [blockers](progress.md#edit-space-blockers) and
[agent tiers and avoided families](agents.md#agent-tiers) for a space you
control. The space can have an agent in any state or no agent at all. Without
a target, Shoal uses the current space or opens a picker on a terminal.
Without an edit, Shoal prompts for a name.

```sh
shoal set --name "Fix admission"
shoal set s119 --name "Fix admission" --priority urgent
shoal set s119 --priority 70 --recursive
```

Shoal checks the whole edit before changing the space. Omit a field to leave it
alone. With `--recursive`, only the priority reaches the spaces below the
target.

The tabs, windows and blocks Shoal opened for the space, and those its agents
run in, take the new name whichever client renames it, while they still show the
label Shoal gave them. One the user named keeps its label. The worktree
directory, branch and zmx session keep their names.

`shoal set [SPACE] --request-name` sends the space's agent an
[alert](alerts.md) asking it to choose a name and set it. It is refused while no
agent runs there. Use this action on its own.

## Add a worktree

```sh
shoal worktree add fix-login        # A new branch from the default branch
shoal worktree add --issue 42       # Take on issue 42, which names the branch
shoal worktree add                  # The space's linked issue names the branch
shoal worktree add part --base fix  # From another ref or space's branch
shoal worktree add --at v1.4.0      # At a tag or commit, with no branch
shoal worktree add --copy 7         # Space 7's files, unsaved ones included
shoal worktree add --copy ../old    # A linked worktree's files, on a new branch
shoal worktree add --adopt ../old   # Take over a linked worktree in place
shoal worktree add fix -r app       # From your terminal, in repository app
shoal worktree add fix --path ~/src/fix --git-profile work
```

Choose the space with `--space`. The default is the agent's own space or,
from your terminal, space 0. What happens depends on that space.

| Space | Result |
| --- | --- |
| Workspace | Holds the extra worktree with write access. The agent stays where it is. |
| Space without a worktree | [Becomes a workspace](#a-space-without-a-worktree-gets-one) after preparation. |
| Space 0 or a master session | Holds the worktree in the repository selected by `--repo` or the current directory. |

A space with a repository stays in that repository. The command normally
waits for [setup](setup.md). Use `--skip-setup` to defer it and
`shoal setup w12` to run it later.

* Supply a branch or use `--issue 42` to derive one and assign the issue
  before creation. Sharing an assignment needs confirmation or `--yes`.
  With neither argument, Shoal uses the linked issue. New branch names
  get a suffix on collision.
* Use `--base` for a starting ref or space. It defaults to the `--base` the
  space was started with, else to the default branch. Use `--at` for a
  detached checkout, `--path` for a new directory and `--git-profile` for a
  [Git profile](repo.md#git-profiles).
* Use [`--copy`](create.md#copies) for current files or add `--checkpoint`
  for a saved state. A path such as `../old` copies a linked worktree.
  [`--adopt`](#adopting-a-worktree) takes ownership in place.

### A space without a worktree gets one

In a space with a repository and no worktree, the new worktree becomes the
place the space works in, on its branch. A [master
session](#spaces-without-a-repository) holds the worktree and continues in
`root_dir`.

The space keeps its number, place in the tree, links, threads, files,
progress, `TMPDIR`, permissions and agent tool. The command waits for setup.
If creation fails, Shoal tries to put the space back as it was. If setup
fails, the agent stays in the checkout until [setup](setup.md#failed-setup)
succeeds.

### The agent in the new place

After the current turn, Shoal forks the session into the new worktree.
[Removing that worktree](removal.md#remove-a-worktree) moves the agent back
to the checkout. Shoal reuses the terminal place when available and otherwise
opens a background place. A restart failure raises a `recovery_blocked`
alert. Use `shoal resume` to retry.

A stop of the agent before then, such as `shoal stop`, keeps it down until it
is resumed. The space still gains or loses its worktree. An agent stopped
before it moves into a new worktree keeps its session as the space's last
session.

No new agent starts in the space until its agent has moved. `shoal resume` is
refused while a worktree is being removed, and continues the agent in the
checkout afterwards.

## Give a space access to a worktree

```sh
shoal worktree read w7              # This space reads worktree 7
shoal worktree read w7 --hold --reason "reviews the fix"
shoal worktree write w7 -s 12       # Space 12 writes and holds worktree 7
shoal worktree write w7 --no-hold   # Write access that keeps nothing
shoal worktree release w7           # End this space's access and hold
shoal worktree ls                   # Each worktree's spaces, access and holds
shoal start -m chat --read 7 --prompt "Why does the build fail?"
shoal start -m chat --read w7 --prompt "Why does the build fail?"
shoal start --write w7 --prompt "Finish the fix"   # A new space works in worktree 7
```

A space has `read` or `write` access to a worktree, and may hold it. A hold
keeps the worktree from cleanup. `shoal worktree read` gives read access
without a hold unless `--hold`. `shoal worktree write` gives write access
with a hold unless `--no-hold`. `--reason` records why the space holds the
worktree, which `shoal worktree ls` and `shoal cleanup --dry-run` show. For a
worktree the space already has access to, either command changes that access.
The space is the one this runs in, else the one `-s/--space` names. Without a
worktree, each command takes the one containing the current directory, which a
terminal confirms, else offers a picker.

`shoal start --read`, repeatable, gives the new space read access from its
start to a worktree, as `w7`, or to the worktree of a space. `shoal start
--write w7` starts a space that works in worktree 7 and holds it. It is
refused while another space works there. It takes no branch, base or
repository, as the worktree has them.

On a network, a worktree may be on another machine, its home. A space on this
machine then gets access to a replica: a copy of the worktree at its HEAD
with its uncommitted and untracked files, but not its ignored ones, made once
for this machine and set up as the repository says. `shoal worktree read`,
`write` and `release`, `shoal cd` and `shoal edit` work on it as on any
worktree. A start with `--read` or `--write` goes to the worktree's home
unless `--machine`, `--in` or another option sends it elsewhere, where it
uses a replica.

A replica is a snapshot from when it was made, and its changes stay on its
machine. It goes with the last space there that has access to it. It also
goes when the worktree is removed at its home, or moves or converts away. Its
spaces lose access and receive a `read_ended` alert, on a machine that was
offline once it reconnects. A replica with changes stays until you discard
them there, even through `shoal rm --yes` of its last reader.

A scoped caller gives access only to a space it controls, and no wider than
its own. Read access without a hold needs the caller to read the worktree,
as its [`read_any_space`](../design/permissions.md#reaching-any-space)
permission decides. A hold or write access needs it to control a space with
write access to the worktree, or an approval.

`shoal worktree release` ends the space's access and hold. A worktree goes
once no space works in it or holds it, so the release of its last hold
removes it for every space, as [`shoal worktree rm`](removal.md#remove-a-worktree)
does, keeping a checkpoint and its branch for `shoal restore`. For the same
reason, read and write refuse to drop the last hold; release the worktree
instead. The space working in a worktree keeps its hold and write access
until it releases the worktree. That release first moves the space into its
repository's checkout, once its agent's turn ends, and its agent continues
there from a fork of its session. A stopped agent's space moves at once,
and the agent stays stopped.

A space with access keeps its own working directory until it
[changes it](#change-the-directory-a-space-works-in). Its agent tool gets
each other worktree as a directory, and its rules list them; an agent that
is running gets a new one when it next starts. Its Shoal commands read a
space whose worktree it reads, such as `shoal diff --space`, `shoal status`
and `shoal view`, and refuse any change to it.

Removing the worktree ends every access on its machine and alerts the
spaces that had one.
Removing a space with `done` or `rm` ends its accesses and holds. Moving
the space ends its accesses, and restoring a space does not renew access
to worktrees that stayed.

### Change the directory a space works in

```sh
shoal cd w7    # The agent moves its space into worktree 7
shoal cd r     # The agent moves its space back into its repository's checkout
shoal cd -     # The agent moves its space back to where it worked before
```

Run by a space's agent, `shoal cd` with a worktree the space has access to,
or with `r` for its repository's checkout, moves the space there once the
agent's turn ends. The agent continues there from a fork of its session, in
the same mode. The space keeps its accesses and holds. The agent's
`shoal cd` refuses a worktree another space works in, which the agent reads
from where it works. The agent's `shoal cd -` moves the space back to the
worktree or checkout it worked in before its last directory change. Run
anywhere else, `shoal cd w7` enters worktree 7, `shoal cd r3` repository 3's
checkout and `shoal cd r` the checkout of the space's repository, while
`shoal cd -` enters the worktree your last `shoal cd` left. On a terminal,
`shoal cd` without a target picks among the worktrees your spaces have
access to, listed by space with each space's access and hold.

## Space numbers

The smallest free number is assigned across the [network](network.md#space-numbers-across-machines).
It survives stops and renames. Removal frees it for reuse. Use the space ID
to [restore](removal.md#restore-a-removed-space) a removed space.

## Select a space

| Target | Example |
| --- | --- |
| One space | `shoal attach s3` or `shoal attach 3` |
| Current space or parent | `shoal status s.` or `shoal status ..` |
| [Last space](#the-last-space) | `shoal attach -` |
| Spaces working an issue | `shoal status i42/s` |
| Children or all descendants | `shoal status s3/s` or `shoal status s3//s` |

Use a [selector](../design/cli.md#selectors) or ID. Commands such as
`attach` also accept an issue or PR URL. In `diff`, a PR URL selects the
PR diff. Use a space for `--parent` and `--in`. Prefix issue and space
numbers when several kinds fit.

Commands such as `stop` and `rm` act on a whole [set](../design/cli.md#sets)
after confirmation. A single-target command takes a unique match or asks
you to choose on a terminal. An empty set fails.

Worktree commands use the innermost managed worktree containing the
current directory for users and agents alike. These commands are `run`,
worktree `diff`, `conflicts`, `edit`, `setup`, `refresh`, `branch base`,
`branch create`, `branch rename`, `checkpoint`, `restore --checkpoint`,
`pr open`, `merge` and `unmerge`. On a terminal, Shoal names the inferred
workspace and asks before running a command or changing the worktree.
Outside managed worktrees, pick a workspace on a terminal or name one
explicitly. `edit` picks a worktree instead, from the list `shoal cd` offers. [Listing commands](run.md#run-a-command) still works outside.
Explicit PR and thread operations keep their own targets.

A scoped caller reads every space its
[`read_any_space`](../design/permissions.md#reaching-any-space) permission
allows. It controls its own space and the spaces below it, such as
[child workspaces](create.md) and those a space without a worktree below
opened, and beyond them what `control_any_space` allows. For a scoped caller,
`.` and `s.` name the caller's own space even inside a child worktree. Agent
hooks always report for the caller's own space. `--all`, the inbox and the
lease listings of every workspace keep to the spaces it controls.

### By its issue or PR

`--pr` and `--issue`, with a number or URL, stand in for the space argument of
a command that acts on a space, as in `shoal attach --pr 21` or
`shoal files --issue 4117`. The item selects a space the way
[Find the spaces of an item](#find-the-spaces-of-an-item) finds it: a space on
any machine of the network that the item is assigned to or that opened it,
within the caller's scope.

- One space found is selected.
- Several open a picker of only those spaces on a terminal, which offers them
  as [Pickers](#pickers) says. JSON and noninteractive calls are refused with
  each one's number.
- None is refused, with no fallback to the current space or a picker of every
  space.

A command that acts on one space refuses a flag beside its space argument. One
that acts on several, such as `stop` and `rm`, adds the item's space to the
spaces it names.

A command whose `--pr` or `--issue` names the item it acts on keeps that
meaning, such as `start --pr`, `ci ls --pr`, `review request --pr` and
`progress --issue`. So do the commands whose subject is an issue or PR, such
as `view`, `link`, `merge` and the `pr` and `issue` groups. Those take an
issue or PR URL in their space argument instead, as does `files cp`, whose
files follow its space.

### Pickers

A picker shows the spaces' names. It offers the spaces the caller reads for a
command that only reads, and those it controls for any other. It leaves out
spaces without what the command acts on, such as an agent session for `attach` or a running agent or command
for `stop`, and says so when none is left. Spaces the command would refuse,
for their state or for running `setup` work, come last with the reason in place
of their status. The daemon of the machine each space runs on judges it from
the request the command sends for it.

A command that accepts `-A`/`--all` offers "All workspaces" as its picker's
last entry and its workspace argument's first completion. Another omitted
required argument that names an existing record opens a picker of those
records, under the same noninteractive rule; the refusal names the missing
argument and how to pass it. `config show` checks the registered checkout
before the picker, as
[Inspect effective configuration](config.md#inspect-effective-configuration)
describes.

Leaving a picker without a choice exits with status 130 and no message. A
command whose output reader closes early, such as `head`, exits with status 141
and no message.

### The last space

`cd`, `attach` and the commands that open, show or run something in one space
remember the spaces each acted on, across terminals. They take `-` for the
latest one other than the current workspace and the space the command runs in.
`cd` also remembers the space it leaves. `attach` remembers the space of each
agent session that it, or a launch such as `start` or `claude`, showed here
and left running, also on another joined machine, and of each place a focused
`start` opened.

`-` passes over removed spaces, and `attach -` over spaces without a worktree
whose agent no longer runs. A command that needs a worktree keeps a space
without one out of its history. Scoped callers keep no such history.

## List

On a terminal, bare `shoal` opens the inbox if something needs attention
and the list otherwise. Tab cycles through inbox, list and recent alerts.
Viewing alerts marks them read.

Use `shoal list --print` for a snapshot or `--json` for records including
`controls`. Children appear below their parents. The list includes visible
spaces across machines and queued launches without a space row.

- `--no-worktree` lists only the spaces without a worktree.
- `--repo <repository>` lists only that registered repository's spaces and
  queued agents.
- `--status <status>`, repeated or comma-separated, lists only the rows with
  one of those statuses, spelled in kebab case, such as `needs-input`,
  `process-running` or `queued`.
- `--machine <machine>` lists only the spaces and queued agents of that
  joined machine, named by the number, name or ID `shoal network ls` shows.
  Without a value, it lists this machine's. A start that waits in the hub's
  pool runs on no machine, so it lists only without `--machine`.
- `--hidden` also lists the hidden spaces as far as you read: space 0,
  which stands for you, the system space, which holds the machine's own work,
  and the task spaces of waiting seed builds. Other lists, the inbox and
  pickers leave them out.

`shoal list` and its picker order spaces by status, then number: working
agents and processes first, then what needs you, failures, changes under way,
queued agents, and quiet spaces last. Branches and paths are in a space's
[overview](#overviews).

### Space records

In `shoal list --json`, inspect `workdir` for the agent's directory.
Its kind is `worktree`, `checkout` or `root_dir`. A master session has
a null `repository_id`. Use `space_state` for lifecycle and retention,
`completion` for the last active completion and `links` for assignments
and related items.

### Rows

The rows of the list, the inbox and space pickers are aligned. Each starts with
a mark of what its status asks of you:

- ● your turn to answer, review or resume;
- ◐ an agent or process works;
- ○ quiet;
- ◌ changing state;
- ✗ failed.

A row then shows the space's number, its name, its repository when the rows
span several, its status, what its processes and containers use while any run,
and its status line, else the CI job, the linked issue's title or the agent.
It is cut with `…` to fit the
terminal.

Usage counts every process that carries the workspace's `SHOAL_SPACE`, with
what those processes started, even with a cleared environment, and the
children they have waited for. A process carrying another workspace's
`SHOAL_SPACE` counts there. A process that launchd adopted, when its parent
exited, keeps counting if a sample saw it, or that parent, before the parent
exited. One that both forked from an exited process and replaced its program
since the previous sample counts nowhere. So does a terminal server such as
tmux, with what it runs, unless they carry the identity themselves, and on
Linux any process init or a subreaper adopted. A process whose owner Shoal
cannot read counts nowhere, as does what it started. CPU is a percent of one core
since the daemon's previous sample, taken every ten seconds and when a
workspace's containers start. Memory is resident memory on Linux and the
physical footprint on macOS. Both include what the workspace's
[containers](resources.md#containers) use. `list --json` gives `usage` in
bytes and percent, with the process count.

### Statuses

A space's status shows its [state](../design/states.md). While the space is
not ready, it is the space's lifecycle state, or `moving` while a move carries the space to
another machine. A preparing workspace whose preparation waits for its agent's
[blockers](queue.md#preparations-that-wait) shows `preparation blocked`. A
ready space shows the first of these that holds:

- `queued (N)` while nothing Shoal started runs there and an agent, other than
  one asleep there, waits at place N in the [agent queue](queue.md#list-the-queue) to start in
  it, or `starting` once the queue admits it. Each is followed by what else it
  waits for, as `shoal queue` shows. Another status names such agents after
  it, as in `process running, queued (2)`.
- `asleep` while its agent is [asleep](sleep.md).
- `stopped` while its stopped agent waits for `shoal resume`, unless its work
  is done, which shows `finished`, or [blocked](progress.md), which shows
  `blocked`.
- `queued`, `starting` or `failed` while its agent's start waits in the
  queue, starts or failed.
- `needs input`.
- `blocked` while its progress records what blocks it.
- `finished` after `shoal done`, until `shoal done --undo` or `shoal resume`
  withdraws the completion.
- `working`, `ready` and the other [agent states](agents.md#agent-state).
- `process running` while a command, or an agent that reports no state, runs.
- `parent working` while the space has no agent of its own and the agent of
  the nearest space above with one works, as when that agent's
  subagents work in a child it created.
- `inactive`.

### Keys

The header names the keys the list binds, most used first, on as many lines as
the terminal needs. Each action returns to your shell.

- Enter enters the selection's worktree, or attaches to a space without one.
- Ctrl-T attaches.
- Ctrl-F shows the diff.
- Ctrl-V picks one of the items the space links, as `shoal view --pick` does.
- Ctrl-A adds a space.
- Ctrl-E runs Claude or Codex CLI, starts a Happy session, opens the Codex or
  T3 app, or runs a shell command.
- Ctrl-O shows status.
- Ctrl-S stops.
- Ctrl-D deletes.

## Inbox

The inbox lists what needs you, each item with its space:

- threads whose turn is yours, with their [number](threads.md#numbers);
- pending approval requests that no coordinating agent decides, including
  issue [proposals](approvals.md#approval-for-agent-issues-and-prs) whose
  workspace is gone;
- spaces whose agent needs input;
- blocked spaces, with the first of what blocks them;
- failed spaces;
- spaces whose agent is [asleep](sleep.md), with why, what wakes
  it and the commands that wake it now;
- the [ready marks](completion.md#ready-for-review) of spaces whose agent is
  not working, one row per marked item;
- running [demos](demos.md);
- Git worktrees under a repository's Shoal directory that no workspace owns,
  leaving out a repository whose worktrees' ownership is changing;
- automatic cleanup that fails other than in a workspace;
- repositories whose default branch has failed to [sync](repo.md#default-branch-sync) for 30
  minutes.

Enter acts on the item:

- a thread: shows it and reads your reply;
- a request: asks whether to approve or deny it, and refuses one that has
  replaced the request listed;
- an agent that needs input or is asleep: attaches to it;
- a blocked space: opens its actions;
- a failed workspace: shows its status;
- a ready PR or issue: shows it with `shoal view`, or `shoal status` for a mark
  on the workspace itself;
- a demo: opens it;
- an untracked worktree: adopts it with
  [`shoal worktree add --adopt`](#adopting-a-worktree);
- failing cleanup: shows Shoal's status, as `shoal status` outside a space
  does;
- a failed sync: retries it with `shoal repo sync`.

Ctrl-T, Ctrl-O, Ctrl-F and Ctrl-V act on the row's workspace, and Ctrl-A adds
one.

`shoal inbox` with `-p`/`--print`, `--repo <repository>`, `--json` or output
that is not a terminal prints the inbox. `--json` gives each item's `kind`:
`thread`, `approval`, `needs_input`, `failed`, `asleep`, `ready`, `demo`,
`untracked`, `cleanup` or `sync_failed`. The item carries its `thread`,
`request`, `workspace`, `demo`, `worktree` (`repository_id` and `path`),
`error` or `sync`, and a ready item its `mark`. A workspace process gets only
its own items, printed, and never untracked worktrees, failing cleanup or
failing syncs. After clearing its scope token it gets none.

## Status

Use `shoal status` for the current space or, outside a space, the daemon.
Use a selector for one or more rows. A hidden task needs its number.
For sets, use `--limit` and the printed `--after` selector to page.

### Where a space's details are

`shoal view <space>` shows the space's [overview](#overviews), and
`shoal view <space>/<section>` one of its [sections](#sections). Each detail
of a space is read in one place:

| Detail | Read with |
|---|---|
| State, mode, machine, the state of its own PRs, blockers | `shoal status <space>` |
| Path, branch or commit, copy source, base and stacked worktrees, readers, setup, CI job and run, last sync, worktree error | the overview's fields |
| Parent space, worktrees it reads, `disposable` | the overview's fields |
| Child spaces | `shoal status <space>/s` |
| Issues and PRs it links, with their state, checks and reviews | `shoal status <space>/i`, `<space>/pr`, and `shoal view` of each |
| Opened and related items | [`shoal view --space`](links.md#view-items) |
| Threads waiting for their holder, unread alerts | the overview's `/t` and `/a` |
| Approval requests | [`shoal approvals`](approvals.md) |
| Changes since its fork point | `/diff` |
| Files [changed on both sides](branches.md#files-changed-on-both-sides) | `/conflicts` |
| Agent, mode, turn and prompt cache, sleep, restart, queued launch, retries, terminal sessions and their places, transcripts | `/sessions` |
| Executions, processes left running, the latest turn's [tokens](#tokens-of-a-turn), CI jobs for its PRs and branch | `/usage` |
| Ports, simulators, containers, resources, related repositories, requests for them and for secrets | [`/leases`](resources.md#view-leases), or one kind such as `/ports` |
| Permissions, each with where its value comes from | `/permissions` |
| What keeps it from cleanup, grace period, completion, PR watch, cleanup errors | `/cleanup` |
| Attached files | `/files` |
| Progress and its blockers | `/progress`, `/blockers` |
| Its record, as `--json` gives it | [`shoal list --json`](#space-records) |

### Status lines

Read left to right for selector, name, state and what needs attention.
For example, `s14  Pack old history  working · m1 · blocked by i4622`
identifies a working agent on machine 1 and its blocker. A PR line shows
checks and review while open. A failed CI run names failing jobs.
A machine's or a repository's name comes first, with its selector in
parentheses: `MacBook (m1)  online`.

### Choose what a view shows

`shoal view` takes one or more [paths](#properties-and-conditions). It shows
the details of an entity when it is the only one they reach, and a
[status line](#status-lines) per entity when they reach several:

```sh
shoal view m2                 # Details of one machine
shoal view m                  # A line per machine, or details of the only one
shoal view s21/pr             # The PR that space 21 links, or a line per PR
shoal view s21/pr --full      # Details of every PR it links
shoal view m2 --summary       # The status line of one machine
shoal view m --pick           # Details of a machine picked on a terminal
shoal view s:blocked --live   # Kept current until you stop it
shoal view s:blocked/progress # The progress of each blocked space
```

`--pick` opens a picker of every entity the paths reach, on a terminal with
fzf. It shows each one's status line and previews its details. Enter shows the
highlighted entity, with the sections and properties the paths name of its
kind. Ctrl-O opens an issue, PR or CI run in the browser instead, except from a
workspace process. `shoal view --pick` picks among the items the space links.
Without `--pick`, `view` never opens a picker because a set has several
members.

`--live` keeps the view current as entities change, join and leave, until you
stop the command or its output closes. It shows every entity rather than a
page. A terminal shows the whole view again after each change, and other text
output prints what changed. With `--json`, each line is one `change`,
to apply in turn:

- `snapshot`: everything the paths reach, as `view --json` prints it. It comes
  first, and again if an update of Shoal restarts the command.
- `added` and `changed`: one entity in `view`, with all that it shows. `added`
  gives its place in the list as `index`, counted from 0.
- `moved`: the `selector` and `entity` that takes another place, with its new
  `index`.
- `removed`: the `selector` and `entity` that the paths no longer reach.
- `partial`: the sources that list only part of their members, or none once
  all do. An entity stays while the source that listed it does not answer.

A change that Shoal records shows within about a second. A view that asks a
forge reads at most every 10 seconds, so its other changes take as long: one of
issues, PRs, CI runs or repositories, one whose path passes through issues, PRs
or CI runs, or one that shows a space with its PRs. `s/name` or `s3/progress`
asks none. What another machine records of its spaces' sections, and readings
such as a machine's free memory, are read every 10 seconds, or every 30 in a
view that asks a forge.

When the paths cannot be read, such as while a forge does not answer, the view
keeps what it showed, says why in `partial` and tries again. It ends with an
error once an entity that a path names by its selector is gone. `--live` saves
no watch and wakes no agent.

`--summary` shows a line per entity and a line per section. `--full` shows the
details of every entity. A path that names a section or a property shows only
that, and paths that name several things of an entity show them together under
it. A set without members shows nothing and exits 0.

A view shows 20 entities at a time and names the selector to pass to `--after`
for the next page; `--limit` sets how many it shows. For one section of one
entity, both page [the section](#sections) instead.

`--json` prints the same shape for no entity, one or many: `views`, one per
entity, and `total`, how many the paths reach. `next` is the selector for the
next page. `partial` names each source that listed only part of its entities,
such as a hub that is offline. Each view has:

- `selector` and `entity`, which identify it. An item of a repository that no
  machine registers has no selector.
- `line`, its status line, or `details` under `overview`, `item`, `run`,
  `thread` or `review`. One section or properties alone have neither;
- `paths`, with details, the paths from it that show more;
- `fields`, the properties the paths name;
- `sections`, each with its `section`, its `entry` and `field` where a path
  names them, and `shown`: the `content`, a space's `sessions`, the `value` of
  a lease's `field`, or a `summary`.

What cannot be read says why under `unread`, or for properties in `error`. The
others stay, and the command exits 1. A view that names one thing alone fails
with its error instead.

### Overviews

Run `shoal view s12` for fields such as branch and path, followed by
relations and sections with content. Append the displayed suffix to drill
down. For example, `shoal status s12/s` lists children and
`shoal view s12/leases` shows leases. A section that cannot be read shows
`not read` and why. A failure that blocks several sections, such as an
offline machine, shows once, as in
`14 sections not read: s12 runs on m3, which is offline`, and `--json` lists
it in the overview's `unread`. The command still succeeds. The last line,
`Other paths`, lists relations and sections that hold nothing, and properties.

### Sections

`shoal view <entity>/<section>` shows one section, such as
`shoal view s12/leases`. `--json` prints the section's typed payload in its
view's `sections`. A section an entity's kind does not hold is refused, naming
those it holds:

| Entity | Sections |
|---|---|
| space | `progress`, `blockers`, `conflicts`, `edits`, `diff`, `checkpoints`, `files`, `leases` and [each kind of lease](resources.md#view-leases), `sessions`, `usage`, `permissions`, `cleanup`, `config`, `log` |
| machine | `usage`, `queue`, `leases` and each kind of lease, `config`, `log` |
| repository | `config`, `branches` |
| PR | `diff`, `commits` |
| CI run | `jobs`, `log`, `usage` |
| thread | `diff`, `code` |
| alert | `files` |

`blockers` lists what the space's progress records as blocking it or one of its
steps, and `conflicts` the files its branch and its target changed on both
sides. `usage` lists its agents' and commands' executions, the processes its
commands left running, its latest turn and the CI jobs that run or wait for
its PRs and branch. `sessions` names its agent, the mode it runs in, its turn,
sleep, pending restart, queued launch and retries, and lists
[its sessions](#the-session-section). `cleanup` gives the first reason
cleanup keeps the space, when its grace period ends, what `shoal done`
recorded, the PR watch that keeps it, in `pr_watch`, and why a step of
cleanup failed. A machine's `usage` is what it reported to
the hub, its `leases` its simulators, and a CI run's `usage` how long each job
ran. A thread's `diff` is the edits made for it, and its `code` what its posts
point at. `config` names the config files that apply, without their values,
which `shoal config` shows.

`log` shows the newest 20 entries, and a CI run's the log tails of its failed
jobs; `shoal log` follows new ones. `diff` shows 20 files at a time and names
the path to pass to `--after` for the next page; `--limit` sets how many
entries or files a section shows.

The rest of a path after `files`, `branches` or `jobs` names one entry by
its name, `/` and `,` included, and after `checkpoints` or `edits` by its
number: `shoal view s12/files/notes.md`,
`shoal view r3/branches/feature/login`. A missing entry is refused, naming
the section's first 20 entries.

This machine reads the sections of its own spaces and of itself, and the forge
of the repositories it registers. It asks the machine that runs another
machine's space for that space's sections, which that machine reads for the
caller as it would for its own. While that machine is offline, the read fails
at once, naming it. A section of another machine, other than its usage, is
refused, saying why. A section shows no more than the command that reads the
same records alone, such as `shoal log` for a log, under the caller's scope.

A space picker previews the highlighted space's overview beside the list.

### The session section

`shoal view <space>/sessions` adds what this machine finds of the space's
sessions. `--json` gives the terminal sessions of the space's agents in
`terminal_sessions`, or in `terminal_sessions_error` a failed `zmx list` or a
session zmx cannot reach, and the places their terminals opened in `places`.

`transcripts` lists every session the space's agents reported, with:

- `agent` and `session`;
- `execution`, the execution a workspace's agent ran as;
- `current`, whether the agent runs it now;
- `path`, its transcript;
- `files`, all its files, the transcript included, which Shoal finds where the
  agent's tool keeps them and never reads;
- `continued_from`, for a session a
  [handoff](modes.md#hand-the-work-to-another-tool) started, the `agent`,
  `session` and `integration` it took over from.

A session whose files are not on this machine, or of an agent whose tool Shoal
does not know, has no `path` and no files. One whose files could not be looked
for says why in `error`. Sessions the agents' hooks never reported, such as
those before a `/clear`, are not listed. The sessions that the space's last
100 [fresh restarts](load.md#shoal-restart) cleared stay listed. Another machine keeps the sessions of
the spaces it runs, so their section is refused here.

### Properties and conditions

A path names a property of each entity it reaches after a `/`, as
[Paths](../design/cli.md#paths) lists them by kind. `shoal view` of
properties prints a row per entity, a column per property, and `-` where
the entity does not record one:

```
$ shoal view m/name m/memory/free
             name    memory/free
desk (m1)    desk    12.4 GiB
laptop (m2)  laptop  -
```

A `,` between slashes names siblings, so `shoal view
s:blocked,waiting/name,priority` prints two columns. Paths that reach an
entity by several routes print it once.

Brackets keep the members of a step a condition holds for:

```sh
shoal view 'm:online/s[priority>80 & !done]/pr:failing'
shoal view 'm[memory/free<2GiB | paused]/name'
```

[Conditions](../design/cli.md#conditions) gives the operators and
literals. A step takes `:` filters or a condition, not both:
`s:-done[priority>80]` is refused, suggesting `'s[!done & priority>80]'`.

Either also follows one entity, which the path then reaches only while it is
in that state: `pr42:merged`, `s3/review2:finished,cancelled`,
`'m1[memory/free>20GiB]'`.

### Schemas

`shoal view <path> --schema` describes what may follow a path: its properties
with their types and units, its sections, steps, items and filters, and the
commands that take it:

```
$ shoal view m1/memory/free --schema
m1/memory/free  machine property, size
Comparison
  operators  = != < <= > >=
  units      TiB, GiB, MiB, KiB, TB, GB, MB, kB, KB, B
  condition  'm[memory/free<10GiB]'
Supported commands (permission is checked when one runs)
  shoal unwatch  action
  shoal view     read
  shoal watch    read
```

Append a listed path to go on, as in `shoal view m1/memory/free`, or use the
condition to keep a set's members, as in
`shoal view 'm[memory/free<10GiB]/name'`. Several paths, or siblings such as
`m/name,state`, are described one after the other. The description reads no
entity, so it is the same for an empty set and does not say whether an entity
exists. `--json` gives the same under `schemas`, each command with its
`effect`, `read` or `action`.

### Tokens of a turn

A turn's tokens come from the [usage records](../design/usage.md#a-turns-figures)
of its responses, its subagents' included. Shoal records them once the turn
ends, so a turn in progress shows no tokens yet. A space's `usage` section
names its latest turn by its place in its session, whose first prompt makes
turn 1, its main agent's model and its responses. `tokens` sums their tokens:
the input the cache did not hold, the cache's reads and writes, and the
output. `context` gives the context of its last response, its input and
output, and whether its first request read the cache. A count over a thousand is cut to three digits, as in `1.2k` and
`45k`.

`--json` gives the turn in `tokens`, with its `execution`, `session` and
`number`, its place in its session. Its `tokens` split
the cache's writes into `cache_write_5m` and `cache_write_1h`, and give the
output's `reasoning` part. Its `cache_hit` says whether the first request read
the cache, and `context` gives the context.

### Find the spaces of an item

`shoal status` with an issue, PR or CI run URL finds the spaces whose own work
the item is: those it is assigned to, then those that opened it. A space that
only relates to the item is not found. Done spaces are found until they are
removed. `shoal status i42/s` prints the same spaces' status lines.

The lookup searches every machine of the network. While the hub cannot be
reached, it searches this machine's spaces and warns that it did. Another
machine's spaces are found by the issues and PRs their machine reports, so a CI
run finds only this machine's spaces.

`resource` with a pool or member name finds this machine's workspaces that
hold it.

Each space found prints one line: its number, name, machine, state and the
relation (`assigned` or `opened`), which a resource's lines leave out:

```
52  Declare the follow-ups of shoal-spaces' writes  mini  working  assigned
```

`--json` prints the same fields as an array. `shoal status <space>` shows one
space's whole status. Scoped callers find only the spaces their scope reaches.

## Rename a branch

`shoal branch rename [WORKSPACE] BRANCH` renames the branch a ready workspace
has checked out. The workspace keeps its name, worktree path, `{worktree}`,
and the resources and settings it owns. Its uncommitted files stay. Git keeps
the branch's upstream and reflog. A remote's push refspec that maps the branch,
as one that [pushes to a fork PR's head](#push-to-a-fork-prs-head) does, maps
the new name. Remotes and the head branches of open PRs stay as they are, as do
PR watches and acknowledgements.

The new branch must be free locally and in every other workspace of the
repository; the rename picks no suffix. It refuses the default branch, a
branch checked out elsewhere and a reserved name. A scoped caller renames its
own workspace's branch while no other execution is recorded there. An unscoped
rename needs no recorded executions. The caller keeps its environment, and
new commands get the renamed identity.

An interrupted rename leaves the workspace failed until `shoal branch rename`
runs again. That run first finishes the interrupted rename when Git completed
it, or cancels it when the branch is unchanged, then renames to the branch it
is given. Normal cleanup still removes such a workspace once its worktree is
confirmed deleted.

## Create a branch

`shoal branch create [WORKSPACE] BRANCH` gives a ready
[workspace at a commit](create.md#workspaces-at-a-commit) a new branch of the
repository at its HEAD, and checks it out there. The workspace becomes a branch
workspace that pushes and opens PRs like any other. It keeps its name, worktree
path, `{worktree}`, links, agent, resources and uncommitted files. Its diff
still compares with where it started.

The branch must be a name no local branch, remote's branch or other workspace
of the repository has; the creation picks no suffix. It refuses a reserved
name, and a workspace that has a branch, unless that branch pushes to a fork
PR's head as `--head` leaves it. A scoped caller gives its own workspace
a branch while no other execution is recorded there, as a rename does.

For a fork PR's workspace, the branch starts at the fork's head with any
commits made on top, so it keeps the contributor's commits. The workspace
records that its branch builds on the fork's PR, and `pr open`'s default body
says `Builds on #<number>`. The fork's PR stays linked, as `related` instead of
`assigned`, so its merge or closing no longer decides the workspace's cleanup.
Shoal never closes it.

An interrupted creation leaves the workspace failed until `shoal branch create`
runs again with the same branch. That run finishes the creation when Git
completed it, or cancels it while the worktree is still at a detached HEAD.

### Push to a fork PR's head

`shoal branch create --head [WORKSPACE]` gives a fork PR's workspace the
branch `pr-<number>` instead, which pushes to the PR's head branch in the fork.
The PR keeps one discussion and the contributor's credit. The remote's URL is
the fork's over HTTPS, so the agent account pushes there through the
[credential helper](agents.md#git-over-https) Shoal scopes to the host.

Shoal reads the PR when the command runs. It refuses, naming
`shoal branch create <name>`, when the PR does not let maintainers push to its
head, when the fork is deleted, and on Bitbucket, which has no such setting.
GitHub calls the setting "Allow edits by maintainers", Forgejo "Allow edits from
maintainers" and GitLab "Allow commits from members who can merge to the target
branch". The PR must be assigned to the workspace.

The branch starts at the workspace's HEAD. Shoal adds the remote
`pr-<number>`, which fetches only the PR's head branch and records the commit
the workspace started at as that branch's, so it fetches nothing. The remote's
push refspec maps `pr-<number>` to the head branch, and the head branch is the
local branch's upstream, so plain `git push` updates the PR. `shoal pr open`
pushes there too, and links the PR instead of opening one. Under
`push = "propose"`, the push waits for approval as any other push does.

`shoal refresh` fast-forwards the branch to the PR's head, fetched through
the ref `origin` serves for the PR. The PR stays assigned, so its merge or
closing decides the workspace's cleanup. When the forge refuses a push there, `shoal branch create <name>`
gives the workspace a branch of its own instead, for a new PR that builds on
the fork's. The fork's PR then becomes `related`, as above.

## Adopting a worktree

`shoal worktree add --adopt <path>` takes over an existing linked worktree in
place, for your space, which holds it. The path is relative to the current
directory, with `~/` allowed, and names the worktree's root. A space with a
repository adopts only a worktree of that repository. A space without one,
such as space 0 from your terminal or an orchestrator's space, adopts it in
the repository `--repo` names, else the one whose checkout owns the worktree,
else the only one that shares its `origin` remote, else the one the current
directory is in. The worktree is named after its local branch. Adopting takes
the [`admin` permission](modes.md#permitted-actions) in the repository the
worktree goes in.

A space without a worktree with a repository adopts no worktree: a space
without a worktree that cannot move into its new worktree has that worktree
removed, which must never be yours. `--copy <path>` gives it a copy instead,
or adopt the worktree from your terminal or a workspace.

Adoption refuses a worktree a workspace records, an ownership conflict, a
main checkout, a detached or locked worktree, and a path that overlaps a
protected location. Adoption cannot repair a moved managed worktree.

At a workspace's recorded path, `--adopt` reclaims a worktree that exists but
that Shoal cannot verify it owns. Check the worktree yourself first: adopting
re-marks a linked worktree of the recorded repository on the recorded branch
that no other workspace owns, then restores it to ready. A failed setup is no
ownership failure, and adoption refuses it.

Adoption keeps commits, uncommitted files and Git settings, and runs no fetch,
setup or post-setup hook; `shoal setup w12` runs setup when you want it. The
space that adopts the worktree holds it, and the worktree lives as long as
that space: automatic cleanup leaves it alone, and removing the space removes
the worktree, with its pre-remove hook, after a checkpoint keeps its files.
`shoal restore w12` brings back one that went. A worktree space 0 holds stays
until `shoal worktree rm` removes it.

`shoal worktree add --copy <path>` creates a new branch worktree in the
repository's Shoal directory instead, copies the linked worktree's files into
it, and leaves the source in place. The copy needs no setup. Its branch is
the one named, else the source's, with the next free suffix when the source
branch is checked out.

## Stacked workspaces

A stacked change is a chain of worktrees, each on a branch built on the one
below. A `--base` that names another workspace, or its branch, locally or on
a remote, records that workspace's worktree as the new worktree's base.

```sh
shoal branch base                        # Show the base branch and base worktree
shoal branch base set feature-a          # By workspace number or ID, or by branch
shoal branch base set origin/release     # Any local or remote branch
shoal branch base clear                  # Compare with the default branch again
shoal branch base set feature-a --workspace 4
```

A workspace's base branch is what its [diff](branches.md#diff) and
[workspace reviews](reviews.md) compare with. `set` takes a workspace of the
same repository, or any branch of the repository, as `--base` names it: the
default branch, a local branch or a remote one such as `origin/release`. When
another workspace owns the branch, the workspace stacks on that workspace's
worktree. Otherwise it keeps the branch and has no base worktree. A remote
branch stays the remote one. `clear` compares with the default branch again,
without a base worktree.

Shoal refuses a missing branch, a tag or commit, a base that would make a
cycle, and a change that leaves both the base branch and the base worktree as
they are. A refusal changes nothing. Changing the base changes no files and
leaves HEAD where it is; rebase yourself when the branch should move. Scoped
callers set their own workspace's base. `shoal branch base` and its `set` and
`clear` print the base branch, and with `--json` give it as `base_ref`, next to
`base_worktree` and `stacked_worktrees`. A workspace's overview shows both
directions, each worktree by its number and branch with the spaces that write
it, as in `base  3 on fix-login, written by s12 fix-login`. `list --json` gives
`base_worktree` (`id`, `number`, `path`, `branch` and `writers`) and
`stacked_worktrees`.

Removing a base workspace moves the worktrees stacked on its worktree to its
own base worktree, or to none, and to the base branch it compared with. The
merge of every watched PR of a base workspace, with its HEAD among the merged
commits, moves them too, with or without PRs of their own. When the PR merged
into another workspace's branch, they stack on that workspace and compare with
its local branch. Otherwise they compare with the branch the PR merged into,
as their rebase command names it, such as `origin/main`, or the local branch
when Git has no such remote branch. Until they rebase, their diff and reviews
start after the merged base's HEAD, so a squash merge's copy of the base's
work stays out of them. Then the daemon also retargets the
stacked workspaces' linked PRs that still target the head branch of one of its
merged PRs, which need not be its own branch, to the branch that PR merged
into. Their next `watch` returns a `base_merged` update with the rebase
command, and the agent rebases and force-pushes its branch. Shoal retargets
the PR through the forge's API with your [token](issues.md#logins) for that
host. The update reports a failed request.

A space can write a base worktree while it works elsewhere, such as one that
[absorbed](removal.md#absorb-a-space) the space that worked there. The merge of
the PRs it watches from that worktree's branch then moves the worktrees stacked
on it the same way. Its other PRs don't count.

A workspace that you rebased yourself after its base merged may still compare
with the merged branch, so its diff and reviews include commits of the branch
it now builds on. Name that branch to repair it, such as
`shoal branch base set main` after `git rebase main`. Shoal keeps a base
branch you chose until you change it or a restack moves the workspace.
