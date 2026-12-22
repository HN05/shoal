# Workspaces

This file says how `shoal start` opens workspaces from links and branches, how
commands select a space, and what `list`, `inbox`, `status`, `set`,
`branch rename`, `branch create`, `worktree add` and `branch base` do.

```sh
shoal start my-project --branch fix-login
shoal start my-project --branch fix-api -a codex --prompt "Fix the API timeout"
shoal start https://forge.example/team/repo/issues/34 -- --model fast
shoal start --ci 2765                    # Start where a CI run ran
shoal list                               # Spaces, children below their parent
shoal inbox                              # What needs you
shoal status s3                          # s3's status line
shoal view s3                            # Its overview: fields, relations, sections
shoal view s3/sessions                    # One section: its agent, sessions and transcripts
shoal status pr12                        # pr12's status line
shoal status i42/s                       # The status lines of the spaces working i42
shoal status resource devices            # The workspaces that hold a devices lease
shoal set s3 --name "Login retries"      # Name the space in lists and tabs
shoal set s3 --request-name              # Ask its agent to choose the name
shoal branch rename 3 fix/login          # Rename its branch; its name stays
shoal branch create 7 fix/pr-12          # Give a workspace at a commit a branch
shoal branch create --head 7             # Push to its fork PR's head instead
shoal worktree add --adopt ../existing   # Take ownership of a linked worktree
shoal branch base set feature-a          # Record the workspace this one builds on
```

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
opens an open issue's workspace. A number names an issue in the repository
`--repo` names, else that of the current registered checkout or workspace, else
one a terminal picks. `--issue` also takes `--branch`. A start on [an issue another space works](links.md#an-issue-another-space-works)
asks first, and `-y`/`--yes` starts it anyway.

The workspace already associated with the issue reopens. Otherwise the start
opens the issue's branch as an existing `--branch` opens, or creates it. The
branch is `<number>-<words>`: up to three title words, without filler such as
"a" and "the", within 32 characters. A title without ASCII words gives
`issue-<number>`. A failed lookup or ownership check creates nothing.

The agent's [first message](modes.md#what-an-agent-is-told) includes the
issue before any task you give with `--prompt`.

### Pull requests

A PR link, or `--pr` with a PR's number or URL, opens the PR's head branch against
the PR's base, freshly fetched from the remote. Without a number, a
terminal picks among the open PRs, those carrying the `label` of the mode
`--mode` names where it has one. The start reuses a workspace that owns the
branch, and links the PR once the workspace is ready. A refused link only warns.

A PR from a fork has no branch in the repository. It opens in a
[workspace at a commit](create.md#workspaces-at-a-commit) at its head, below the space running
`shoal start`, or else top-level. The workspace takes the PR's title as its
name and `pr-<number>` as its directory. Shoal fetches the head from the ref
the forge serves it under, `refs/pull/<number>/head`, or
`refs/merge-requests/<number>/head` on GitLab, and refuses the PR on a forge
without one. Setup and the diff, `{diff_base}` included, compare against the
PR's `origin/<base>`. The workspace's agent has no branch, so it cannot push or
open a PR. Such a start refuses `--path`, `--git-profile` and `--base`, which
apply to a branch.

A PR has at most one workspace: a start reuses the one made for it or linked to
it. When the PR's head moved, the workspace moves to the new head; a workspace
with commits or changes of its own refuses that. An agent reuses the PR's
workspace only when it is below its own space.

### CI runs

A CI run link, or `--ci` with a run's URL or the number in it, starts where the
run ran, whatever its state. A number names a run in the repository `--repo`
names, else the current one. Without a run, a terminal picks among the newest
run of each workflow and ref whose latest attempt failed.

- A run for a PR opens as that PR's link does.
- A run on a branch other than the default branch opens that branch as
  `--branch` does.
- A run on the default branch, a tag or no branch names no work, so the start
  begins as a chat in its mode.

A mode that starts a chat starts one on any run. The mode is `--mode`'s, else
the default; a PR's labels choose none. A run refuses `--issue`, `--pr`,
`--branch`, `--copy`, `--in` and a second link.

The new or reopened space links the run as related, so its watch reports later
attempts. Its agent starts on the run: its workflow, number, ref, URL, commit,
state and failed jobs, with a pointer to `shoal view ci` for their logs. A chat
on a run is named `<workflow> run <number> on <ref>` unless `--name` names it.
A scoped caller's run of another repository is refused as
[`shoal link ci`](links.md#select-items) refuses it.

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

A start that names no branch, issue, PR or copy begins as a [chat](chats.md) in
its mode, `worker` by default, under the chat's default name. This includes the
picker's "Create a new branch" and a start without a terminal. The mode tells
its agent to give the chat a worktree with
[`shoal worktree add <branch>`](chats.md#give-a-chat-a-worktree)
once it knows the work, before it changes any files. Flags that only a new
branch takes, such as `--base`, are refused there.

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
resolved base for `shoal diff`.

`--base` also takes a space of the repository, by its number or ID, and the
new branch then starts from that space's branch and
[stacks](#stacked-workspaces) on it. A number or an ID always names a space:
write `refs/heads/1234` for a branch named `1234`, and `1234567^{commit}` for
a commit whose short ID has only digits.

`--base` resolves when the worktree is created, which for a start the
[queue](queue.md#preparations-that-wait) holds is once the start leaves it.
A space's branch is read then, as it is at that moment. Until the space has a
branch with a worktree, such as a chat that has yet to become a workspace or
a workspace still preparing, the preparation waits. A space removed before
then fails the creation, which the new workspace's coordinator hears of, as a
base ref that is gone does. The space must run on the caller's machine, where
the start then stays.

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
- For a chat, `<repo> <mode>`; for a master session, its mode, such as
  `orchestrate`.

Only `shoal set --name` changes it later. A branch rename leaves it as it is, and
`shoal restore` gives a workspace back the name it had.

### Labels

Give a workspace or chat labels when you create it. Repeat each flag to
add or remove several labels in one edit.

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
[agent tiers](agents.md#agent-tiers) for a workspace or chat you
control. The space can have an agent in any state or no agent at all. Without a target, Shoal uses the current space
or opens a picker on a terminal. Without an edit, Shoal prompts for a name.

```sh
shoal set --name "Fix admission"
shoal set s119 --name "Fix admission" --priority urgent
shoal set s119 --priority 70 --recursive
```

Shoal checks the whole edit before changing the space. Omit a field to leave it
alone. With `--recursive`, only the priority reaches the spaces below the
target.

The tabs, windows and blocks Shoal opened for the space, and those its agents
run in, take the new name wherever the command runs, while they still show the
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

`shoal worktree add [BRANCH]` adds a worktree for your space, on a new branch
unless another option below says where it starts.
The branch takes a suffix when the name is taken.
Its setup runs before the command returns, unless `--skip-setup`, after which
`shoal setup w12` runs it. `--space` names the space that adds it, by default
your own: an agent's space, or space 0, which stands for you, from your
terminal.

`--at` checks out a branch, tag or commit instead, with no branch of its
own, for comparisons and research. `--path` makes the worktree at a new
directory instead of the repository's default, and `--git-profile` applies
a named [Git profile](repo.md#git-profiles) instead of the repository's.

`--copy` starts the new branch from a copy of a workspace's files,
uncommitted and untracked ones included: the current workspace's without a
value, else one picked, or with `--checkpoint` one of its checkpoints, even
a removed workspace's. The copy's branch is the one named, else the one
`--issue` names, else one named after the copied workspace's, and a space
without a repository adds it in the copied workspace's repository. A value
with a `/`, or one that starts with `.` or `~`, names a linked worktree
Shoal does not own instead, which `--copy` copies and `--adopt` takes over
in place; see [Adopting a worktree](#adopting-a-worktree).

A space with a repository adds the worktree in that repository. One that
works in a worktree writes and holds the new one, while its agent goes on
working where it does. A chat works in the new worktree from then on: its
agent restarts there once its turn ends, resuming its session in the mode and
agent tool it has. `shoal convert agent` changes the tool.

A space without a repository of its own, such as space 0 or an
orchestrator's chat, may add a worktree in any repository: the one
`-r`/`--repo` names, else the one the current directory is in. It holds the
new worktree. A space with a repository refuses another `--repo`.

`--issue` names the branch. It also links the issue to the space and assigns
it, as `shoal link` does, before the worktree is made. Another space that
works the issue refuses it until a terminal confirms or `--yes` shares it.
A space without a repository takes the issue on in the new worktree's
repository. Without a branch or `--issue`, the issue the space links names
the branch.

## Read another space's worktree

```sh
shoal read 7 9          # This space reads the worktrees of spaces 7 and 9
shoal unread 9          # It no longer reads space 9's
shoal read 7 -s 12      # Space 12 reads space 7's worktree
shoal start -m chat --read 7 --prompt "Why does the build fail?"
```

`shoal read SPACE... [-s READER]` makes a space a reader of the worktrees of
the spaces it names, and `shoal unread SPACE... [-s READER]` ends that. The
reader is the space this runs in, else the one `-s/--space` names, else one a
terminal picks. `shoal start --read SPACE`, repeatable, makes the new space a
reader from its start. Each command prints the worktrees the reader reads
then, with their paths.

Any space reads the worktree of a ready workspace on its machine, but its
own. A scoped caller names only spaces it reads itself, as its
[`read_any_space`](../design/permissions.md#reaching-any-space) permission
decides. `unread` refuses a space the reader does not read, before it ends
any.

A reader keeps its own working directory. Its agent tool gets each worktree
it reads as a readable directory, and its rules list them; an agent that is
running gets a new one when it next starts. Its Shoal commands read a space
it reads, such as `shoal diff --space`, `shoal status` and `shoal view`, and refuse any change to it.

Removing a space, converting it into a chat or moving it to another machine
ends every reading of its worktree. Each reader's agent hears of it as a
`read_ended` alert. The reader stays. Removing or moving the reader ends what
it reads, and `shoal restore` brings none of it back.

## Space numbers

Every space, a workspace or a [chat](chats.md), has a number that no other
space holds on any machine of the same
[network](network.md#space-numbers-across-machines). It is the smallest free number
when the space is created. It stays through renames and stops, and
a later space may take it once the space is removed. Its status line shows it
as its selector, such as `s3`, and `list --json` gives it as `number`.

A removed space has no number, and its ID selects it. While its log keeps the
removal, a command that needs the space to exist is refused, saying it was
removed, and naming the repository when removing the repository took it.

## Select a space

Every argument that takes a space selects it by its
[selector](../design/cli.md#selectors) or ID, such as `shoal attach s3`, or
`shoal attach 3` and `--space 3`, where the argument takes only spaces, or by
`-` for
[the last space](#the-last-space). An issue or PR URL selects the space whose
own work the item is, as in
`shoal attach https://git.example.com/owner/repo/pulls/21`. Where a PR URL
fits, `pr.` names the [current PR](../design/cli.md#current-entities).
The spaces `start` takes, such as `--parent` and `--in`, take no
item URLs. In `shoal diff`, a PR's URL names [the PR's diff](branches.md#a-pr).
Other text is
refused with "a space is selected by its number or ID, or an issue or PR URL".
`--add-blocker` is the one exception, where a bare number names an issue.

A [set](../design/cli.md#sets) of spaces also selects spaces, such as
`m1/s`, `s3/s:-done` or `i42/s`, the spaces working issue 42, and a chain of
steps such as `i42//i/s`, the spaces working a sub-issue of issue 42 at any
depth, or `s3//s`, every space below space 3. A command that acts on
several spaces, such as `rm` or `stop`, acts on every member, and first lists
them and asks; `--yes` answers where the command has it, and without a
terminal it is needed. A command that acts on one space takes the
set's only member. None is refused, and several open a picker of them on a
terminal and are refused without one, listing each.

A command that acts on one space takes it as an argument, or with
`-w`/`--workspace`, or `-s`/`--space` where it also acts on chats. Without one,
it acts on a scoped caller's own space, else opens a picker on a terminal, and
without a terminal it is refused. On the user's terminal,
`.` or `s.` names the workspace whose worktree contains the current directory,
and `..` that space's parent, as
[Current entities](../design/cli.md#current-entities) says. A deleted current
directory names no workspace. An invalid target or other invalid argument
fails without a fallback, before any prompt for the omitted ones.

Worktree commands use the innermost managed worktree containing the
current directory for users and agents alike. These commands are `run`,
worktree `diff`, `conflicts`, `edit`, `setup`, `refresh`, `branch base`,
`branch create`, `branch rename`, `checkpoint`, `restore --checkpoint`,
`pr open`, `merge` and `unmerge`. On a terminal, Shoal names the inferred
workspace and asks before running a command or changing the worktree.
Outside managed worktrees, pick a workspace on a terminal or name one
explicitly. [Listing commands](run.md#run-a-command) still works outside.
Explicit PR and thread operations keep their own targets.

A scoped caller reads every space its
[`read_any_space`](../design/permissions.md#reaching-any-space) permission
allows. It controls its own space and the spaces below it, such as
[child workspaces](create.md) and those a chat below opened, and beyond them
what `control_any_space` allows. For a scoped caller, `.` and `s.` name the caller's
own space even inside a child worktree.
Agent hooks always report for the caller's own space. `--all`, the
inbox and the lease listings of every workspace keep to the spaces it
controls.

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
remember the spaces each acted on, across terminals, workspaces and chats
alike. They take `-` for the latest one other than the current workspace and
the space the command runs in. `cd` also remembers the space it leaves.
`attach` remembers the space of each agent session that it, or a launch such
as `start` or `claude`, showed here and left running, also on another joined
machine, and of each place a focused `start` opened.

`-` passes over removed spaces, and `attach -` over chats that no longer run.
A command that acts only on workspaces keeps a chat named to it out of its
history. Scoped callers keep no such history.

## List

Bare `shoal` on a terminal opens a picker on the [inbox](#inbox) when
something needs you, searching for the current workspace's items when it has
any, and otherwise on the list. `shoal inbox` and `shoal list` open it on
their own view. Tab cycles through the inbox, the list and recent alerts. Showing the alerts marks them read, as `shoal alert list` does, and
Enter on one enters its workspace. Workspace processes see only the list.
Without a terminal, bare `shoal` prints the commands grouped by task and a
starting workflow, as `shoal --help` does. Commands that only Shoal, its agent
hooks and integrations run live under the hidden `shoal internal`.

`shoal list` with `-p`/`--print`, a filter, `--json` or output that is not a
terminal prints the list instead. It lists the workspaces and chats the caller
reads on every machine, its own space and the spaces below it first, each chat
with its agent, and each space followed by the spaces below it. `--json`
marks each space with `controls`, whether the caller controls it. Under
`read_any_space = "propose"`, it lists the spaces below the caller's own and
those an approval granted its command. It also lists
each agent waiting to start in a workspace the list has no row for, such as a
new one, with its place in the queue and what it starts.

- `--chats` lists only the chats.
- `--repo <repository>` lists only that registered repository's workspaces,
  chats and queued agents.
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

The space records of `list --json` give their
`repository_id`, null for a space without a repository. A space with a
worktree adds the worktree's fields, such as `path`, `branch` and `state`.
Their `workdir` says where the space's agent works, with its `path` and its
own `kind`:

- `worktree`, with the `workspace` that owns it, for a workspace;
- `checkout`, for a chat in its repository's registered checkout;
- `root_dir`, for a chat without a repository.

Their `reads` list the worktrees the space reads, each with its space's
`id`, `number` and `name` and its `path`.

Their `links` hold the assigned issues in `issues`, first assigned first, the
assigned PRs in `prs`, and the items recorded as opened or related in `opened`
and `related`. Each item has `kind`, `url` and `title` when known. An
acknowledgement without a PR URL leaves `links.prs` empty.

Their `space_state` holds the space's [state](../design/states.md) by region:
its `presence`, its own `agent`, its `work` and the `retention` claims that
keep it from cleanup. Their `completion` holds what `shoal done` recorded,
until `shoal done --undo` withdraws it. Their `started_at` says when the space
was recorded, which a conversion keeps.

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
and the linked issue's title or the CI job. It is cut with `…` to fit the
terminal.

Usage counts every process that carries the workspace's `SHOAL_SPACE`, with
the children those processes have waited for. CPU is a percent of one core
since the daemon's previous sample, taken every ten seconds and when a
workspace's containers start. Memory is resident memory on Linux and the
physical footprint on macOS. Both include what the workspace's
[containers](resources.md#containers) use. `list --json` gives `usage` in
bytes and percent, with the process count.

### Statuses

A space's status, a workspace's or a chat's, shows its
[state](../design/states.md). While the space is not ready, it is the
workspace's lifecycle state, or `moving` while a move carries the space to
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

- Enter enters the selection.
- Ctrl-T attaches.
- Ctrl-F shows the diff.
- Ctrl-V lists the workspace's linked issues and PRs in its repository, where
  Enter shows one with `shoal view` and Ctrl-O opens it in the browser with
  `shoal view --web`.
- Ctrl-A adds a space.
- Ctrl-E runs Claude or Codex CLI, starts a Happy session, opens the Codex or
  T3 app, or runs a shell command.
- Ctrl-O shows status.
- Ctrl-S stops.
- Ctrl-D deletes.

## Inbox

The inbox lists what needs you, each item with its workspace:

- threads whose turn is yours, with their [number](threads.md#numbers);
- pending approval requests that no coordinating agent decides, including
  issue [proposals](approvals.md#approval-for-agent-issues-and-prs) whose
  workspace is gone;
- workspaces and running chats whose agent needs input;
- blocked workspaces and chats, with the first of what blocks them;
- failed workspaces;
- workspaces and chats whose agent is [asleep](sleep.md), with why, what wakes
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

`shoal status [SPACE]` prints the [status line](#status-lines) of one space
the caller reads, a workspace or a [chat](chats.md), running or stopped, on
any machine of the hub: the one named, else the current one. A hidden task
space, such as a waiting CI job's or a seed build's, has a status line only
by its number: `shoal status 9` names it a task, with the state of its queue
entry or build. No set or relation holds a hidden task space.
Outside any space, it shows the [daemon](daemon.md#daemon-status).

`shoal status <selector>` with a [set](../design/cli.md#sets) of any kind, or
one entity of another kind than a space, prints one
[status line](#status-lines) per entity: `shoal status m1/s:working`,
`shoal status r12/pr:failing`, `shoal status ci2765`. It shows 20 members,
newest first, and how many there are, with the selector to pass to `--after`
for the next page; `--limit` sets how many it shows.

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
| Holds, ports, resources, simulators, containers | `/leases` |
| Permissions, each with where its value comes from | `/permissions` |
| What keeps it from cleanup, grace period, completion, PR watch, cleanup errors | `/cleanup` |
| Attached files | `/files` |
| Progress and its blockers | `/progress`, `/blockers` |
| Its record, as `--json` gives it | [`shoal list --json`](#space-records) |

### Status lines

A status line starts with the entity's selector and name, then says its state
in a few words, and ends with what needs attention when something does:

| Entity | Line |
|---|---|
| space | `s14  Pack old history  working · m1 · pr4652 open, checks passed · blocked by i4622` |
| task space | `s9  ci-test  task · queued` |
| machine | `m1  MacBook  online · 3 agents · 12 GiB free` |
| repository | `r12  shoal  4 spaces · 7 open PRs` |
| issue | `i4445  Make a change log  open · 3 spaces` |
| PR | `pr4652  Pack old history  open · checks passed · review pending` |
| CI run | `ci2765  ci.yml  failed · test, clippy` |
| thread | `t5  Lease race  request · waiting on s14` |
| post | `s3/t2/post1  from s6  Postgres or SQLite?` |
| alert | `a7  from s3  unread · Network is back` |
| approval request | `s3/ap4  push fix-login  pending` |
| review | `s3/review2  fix-login  finished: 1 blocker` |

A space's line names its mode where it is not its kind's usual one, `worker`
for a workspace and `chat` for a chat, its machine, the PRs it links as
assigned or opened and what its [progress](progress.md) records as blocking
it. A machine counts the
spaces on it whose agents run and the memory new work may use, and a
repository counts its spaces and, where this machine reads its forge, its open
PRs. An issue counts the spaces whose own work it is. A PR's line leaves out
the checks and review of a PR that is no longer open. A failed CI run names
its failed jobs.

Only a machine that registers a repository reads its forge, so another
machine's issue, PR or run says why it has no state on its line instead.
`--json` gives each line's fields, under the entity's `kind`.

### Overviews

`shoal view <entity>` of a space, machine, repository, alert or approval
request shows its overview: its status line, then a line for each relation
that holds entities and a line for each section with content. Each line starts
with the relative selector that shows more:

```
s12  Store change log rollout  chat · working · m1
  /s         2 spaces, 1 blocked or waiting
  /t         3 threads, 1 waiting
  /progress  #4450 merged; #4451 and #4453 can start
  /edits     14 edits, 3 mixed
  /leases    2 leases
  /log       2026-12-12 14:02  Agent idle
```

A relation counts its members and those that need attention: blocked or
waiting spaces, waiting threads, unread alerts and offline machines. A step
whose records Shoal does not keep yet is left out. An issue, a PR, a CI run
and a thread keep their own views, which [View items](links.md#view-items)
and [Threads](threads.md) describe.

A space's overview also lists the fields it records that no relation or
section holds, by name, under its status line: a workspace's `path`, `branch`
or `at`, `copied from`, `base`, `stacked`, `readers`, `setup`, `job` and
`run`, `last sync` and `error`, and any space's `parent`, `reads` and
`disposable`. `--json` gives them in `fields`, a workspace's under `worktree`:

```
s7  fix-login  working · m1 · pr12 open, checks passed
  path       /work/fix-login
  branch     fix-login
  setup      finished
  last sync  2 minutes ago
  /pr        1 PR
  /diff      3 files
```

### Sections

`shoal view <entity>/<section>` shows one section, such as
`shoal view s12/leases`. `--json` prints the section's typed payload under
`section`. A section an entity's kind does not hold is refused, naming those
it holds:

| Entity | Sections |
|---|---|
| space | `progress`, `blockers`, `conflicts`, `edits`, `diff`, `checkpoints`, `files`, `leases`, `sessions`, `usage`, `permissions`, `cleanup`, `config`, `log` |
| machine | `usage`, `queue`, `leases`, `config`, `log` |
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
of the repositories it registers. A section of another machine's space or of
another machine, other than its usage, is refused, saying why. A section shows
no more than the command that reads the same records alone, such as
`shoal log` for a log, under the caller's scope.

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
  [handoff](chats.md#hand-a-space-to-another-agent-tool) started, the `agent`,
  `session` and `integration` it took over from.

A session whose files are not on this machine, or of an agent whose tool Shoal
does not know, has no `path` and no files. One whose files could not be looked
for says why in `error`. Sessions the agents' hooks never reported, such as
those before a `/clear`, are not listed. Another machine keeps the sessions of
the spaces it runs, so their section is refused here.

### Properties and conditions

A path names a property of each entity it reaches after a `/`, as
[Paths](../design/cli.md#paths) lists them by kind. `shoal view` of
properties prints a row per entity, a column per property, and `-` where
the entity does not record one:

```
$ shoal view m/name m/memory/free
    name    memory/free
m1  desk    12.4 GiB
m2  laptop  -
```

A `,` between slashes names siblings, so `shoal view
s:blocked,waiting/name,priority` prints two columns. Paths that reach an
entity by several routes print it once. `shoal view s:blocked/pr`, a set
without a property, prints status lines, as `shoal status` does. `--limit`
and `--after` page the rows. A path that reaches nothing prints nothing and
exits 0.

Brackets keep the members of a step a condition holds for:

```sh
shoal view 'm:online/s[priority>80 & !done]/pr:failing'
shoal view 'm[memory/free<2GiB | paused]/name'
```

[Conditions](../design/cli.md#conditions) gives the operators and
literals. A step takes `:` filters or a condition, not both:
`s:-done[priority>80]` is refused, suggesting `'s[!done & priority>80]'`.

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
has checked out. The workspace keeps its name, worktree path, `{workspace}`,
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
path, `{workspace}`, links, agent, resources and uncommitted files. Its diff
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
such as space 0 from your terminal or an orchestrator's chat, adopts it in
the repository `--repo` names, else the one whose checkout owns the worktree,
else the only one that shares its `origin` remote, else the one the current
directory is in. The worktree is named after its local branch. Adopting takes
the [`admin` permission](modes.md#permitted-actions) in the repository the
worktree goes in.

A chat with a repository adopts no worktree: a chat that cannot move into
its new worktree has that worktree removed, which must never be yours. `--copy <path>` gives it a
copy instead, or adopt the worktree from your terminal or a workspace.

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
shoal branch base                        # Show the current workspace's base worktree
shoal branch base set feature-a          # Record it by workspace number, ID or branch
shoal branch base clear                  # Remove it
shoal branch base set feature-a --workspace 4
```

The base must be another workspace of the same repository and must not make a
cycle. Setting the current base, or clearing none, fails. Scoped callers set
their own workspace's base. A workspace's overview shows both directions, each
worktree by its number and branch with the spaces that write it, as in
`base  3 on fix-login, written by s12 fix-login`. `list --json` gives
`base_worktree` (`id`, `number`, `path`, `branch` and `writers`) and
`stacked_worktrees`.

Removing a base workspace moves the worktrees stacked on its worktree to
its own base, or to none. So does the merge of every watched PR of a base
workspace, with its HEAD among the merged commits. Then the daemon also
retargets the stacked workspaces' linked PRs that still target the head branch
of one of its merged PRs, which need not be its own branch, to the branch that
PR merged into. Their next `watch` returns a `base_merged` update with the
rebase command, and the agent rebases and force-pushes its branch. Shoal
retargets the PR through the forge's API with your
[token](issues.md#logins) for that host. The update reports a failed request.
