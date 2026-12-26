# Child workspaces

Use `shoal start` for a separate agent. Use
[`shoal worktree add`](workspaces.md#add-a-worktree) for another checkout
that the same space can use.

```sh
shoal start --issue 43 --agent claude
shoal start --parent 3 --branch part-two --base fix-api
shoal start --branch api-part --fork --prompt "Move the API client into its own crate"
```

Choose the options that match the work.

| Option | What the child gets |
| --- | --- |
| `--parent 3` | A place in space 3's subtree |
| `--base fix-api` | Committed work and a [stack](workspaces.md#stacked-workspaces) if a workspace owns the branch |
| [`--copy 7`](#copies) | Space 7's files, including local changes |
| [`--fork`](#fork-the-parents-agent) | Conversation history |

## Where a child goes

An agent starts children below its own space even after changing directory.
From outside a space, starts are top-level. Use `--parent` to choose another
parent you control or `--parent 0` for the top level.

A workspace parent must be ready. Children stay in the parent's repository.
From a [master session](chats.md#master-session), name the repository or
let the copy source or current checkout supply it.

`--issue` reopens the workspace that already links the issue, as
[issues](workspaces.md#issues) says. When that workspace is the parent or a
space above it, the start is refused and names the workspace, since a
workspace cannot go below itself. `--branch` beside `--issue` creates a new
workspace for the issue instead.

## The child's agent

Use `--agent` to choose the tool and `--prompt` to assign the task.
The [queue](queue.md) starts the agent with the child's own scope once
preparation finishes. A child chat opens in the [background](chats.md#place).

### Fork the parent's agent

`shoal start --fork` starts the parent's agent in the new space, a workspace or a
chat, from a fork of its session. The child's agent begins with the parent's conversation, then
the task you give it with `--prompt`. The parent's session stays unchanged.

The parent is the space, a workspace or a chat, that `--parent` names, else the
current one. Run from an agent, `--fork` forks that agent's session. Otherwise
it forks the session of the parent's only running agent, which must have
reported its session through its hooks.

The agent copies the session when it starts, so a queued fork includes what the
parent did meanwhile.

`--fork` is refused before the child is created for an agent without
[`fork`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
arguments, and for one an app such as Happy runs.

## What a scoped process may do

A process can coordinate its descendants. [Permissions](modes.md#permitted-actions)
govern access outside the subtree and removal of spaces with user holds,
including holds on descendants.

## Workspaces at a commit

`shoal start` in a mode with
[`branch = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules),
such as the built-in `audit`, starts its agent in a new workspace at a commit,
without setup: a worktree at a detached HEAD, with no branch and nothing to
push. Use one to compare with another commit, or to read and run older code
without touching the parent's worktree.
[`shoal worktree add --at`](workspaces.md#add-a-worktree) adds a worktree at a
commit that a space holds.

### Starting commit

`--base` resolves as for a branch. It defaults to the refreshed default branch.
When a tag or commit does not resolve, Shoal fetches origin with its tags once
and tries again. Naming the parent's branch starts the workspace at the
parent's commit without stacking it. A `--base` that names a space starts at
that space's branch, which must exist then.

`shoal diff` compares with the starting commit.
[`shoal refresh`](branches.md#refresh) moves that commit to a PR's new head or
a branch's new tip.

### Name and place

The workspace is named after what it starts at: a branch with its short commit,
such as `main at 3f2a9c1`, a tag or a commit. Its directory takes the same
name, such as `main-3f2a9c1`, with the usual suffix when taken.

A space's process creates it as a child of its own space, or of the space below
it that `--parent` names. You create it as a child of `--parent` or of the
current space. Outside a space, you create a top-level workspace of the
repository you name or the current one.

### Work in it

Its owner, a CI job, a reviewer or you run things in it with `shoal run`,
`shoal demo` or a shell. `shoal start --in` starts an agent of its own there.
That agent's opening says that it needs a branch to push or open a PR, and
names `shoal branch create`.

Commands that need a branch refuse it, saying it is at a commit, such as
`pr open`, `merge`, `branch rename` and CI runs on its branch. Every other
command works as in any workspace.
[`shoal branch create`](workspaces.md#create-a-branch) gives it a branch of its
own, after which those commands work too.

`{branch}` is empty for it in configured commands and agent templates. Place
names use its name instead.

### In its overview

Its [overview](workspaces.md#overviews) shows `at` with its commit and what it
was made for, where a branch workspace shows `branch`. `list --json` gives
`at` in place of `branch`, with:

- `commit`;
- `made_for`: `{"ref": name}` or `{"pr": number}`.

## Activity of the spaces below

Issue and PR updates go to the nearest agent, starting with the space itself.
Queued and saved agents count. A stopped child keeps its updates until resume.
Discarding its agent with `shoal restore --discard-agent` passes responsibility
to the parent.

## Coordinators

A space's coordinator is the nearest party above it with an agent: a
workspace's or a [chat](chats.md)'s agent, or else the user, whom space 0, the
root of the tree, stands for.

The coordinator receives, as alerts naming the space:

- the alerts the space's agent sends with `shoal send`, and the threads it
  opens;
- its completion;
- its ready marks, which reach a space's agent only;
- the merge or unmerged close of a PR it is assigned, while it has an agent of
  its own, which reaches a space's agent only;
- the daemon's reports that its agent exited or was stopped.

The user also receives what an agent coordinator could not, as while its
unread alerts are full.

A space where no agent of its own runs is its coordinator's own work, so what
a process does there reaches the party above the coordinator.

A coordinator answers a thread opened below it with
`shoal send <thread> "<answer>"`, or passes it up with
`shoal thread forward <thread>`.

## Parents and children in lists

`shoal list` lists children indented below their parent. A space's overview
names its parent and counts its children, which `shoal status <space>/s`
lists. `list --json` gives, for workspaces and chats alike:

- `parent`: its `id`, `name` and, for a space with a worktree, `worktree` with
  its `branch`, or null;
- `children`: the spaces below it.

## Move a space in the tree

```sh
shoal reparent 7 3    # 7 and the spaces below it go below 3
shoal reparent 7 0    # 7 becomes top-level
```

`shoal reparent <SPACE> <PARENT>` moves a workspace or chat, with the spaces
below it, below another space. `0` as the parent makes it top-level. The
parent takes it as it takes a new child: a ready workspace or a chat of the
same repository, or a chat without a repository, on this machine or another
of the hub. It is never the space itself or one below it. A space already
below the parent stays as it is.

Only its parent changes, as [Reparenting](../design/spaces.md#reparenting)
says; [`shoal branch base set`](workspaces.md#base-branch) changes the base.
That section also says which pending approval requests go to the parties
above the space now. Its agent and the coordinators it leaves and gains get
an alert, except the party that moved it. `shoal log` shows the change as
`parent_changed`.

A removal or move of the space, its old parent or its new parent refuses the
command until it ends. Scoped processes move only the spaces below their own,
into a parent their scope reaches; one outside it follows
[`control_any_space`](../design/permissions.md#reaching-any-space).

## Cleanup and removal

A child keeps its parent from [idle](removal.md#what-keeps-a-workspace) and
[merged](removal.md#merged-workspaces) cleanup, until the child goes through
its own cleanup. The parent's completion and PR cleanup follow its own state.

### Remove a parent

Move children you need to keep with [`shoal reparent`](#move-a-space-in-the-tree)
before [removing a parent](removal.md#remove-a-space). Removal takes the
subtree deepest first. A child that cannot go keeps the parent. Restore each
space separately. Disposable spaces have no restore record.

### A parent's completion

While a parent's `done` with cleanup stands at its HEAD, each workspace and
chat below it goes after the [grace period](removal.md#grace-period), whatever
its own work. Its `cleanup_reason` is `ancestor_completed`, and its removal
records the cause `parent_completion`. A chat goes with its agent stopped.

These of its own keep it:

- a hold;
- a waiting thread it opened;
- a pending PR proposal or push request;
- a queued agent launch;
- a space still below it, until that space goes.

`shoal done --undo`, a commit after `done`, or a `done` without cleanup leaves
the children. A child's own `done` follows the usual
[completion](completion.md) rules.

## Subagents in a child

Claude Code launched in a workspace runs `shoal internal worktree-create` and
`worktree-remove` as its `WorktreeCreate` and `WorktreeRemove` hooks. A
worktree it creates, such as one for a subagent with `isolation: "worktree"`,
becomes a child of the workspace that contains its directory. The child's
branch is named after the worktree, and Claude Code enters the worktree once
setup finishes.

The subagent then works in that child, which has no agent of its own. So the
child's activity reaches the agent that started the subagent.

Removing the worktree marks the child done. Claude Code removes none when a
subagent finishes, so the child stays until `shoal done` or merged cleanup.

Claude Code and Codex launched in a workspace also run
`shoal internal subagent-start` as their `SubagentStart` hook. It tells each
subagent which workspace it works in:

- the child whose directory it starts in;
- for one that starts in the agent's own workspace, as a Codex subagent does
  with the agent's instructions, the child its brief names. The agent's own
  workspace stays for the agent to finish.

## Copies

```sh
shoal start --copy                       # A copy of this agent's workspace, with an agent of its own
shoal start --copy 7 --fork --prompt "Try a queue instead of polling"
shoal start --copy 7 --checkpoint 3      # From live space 7's checkpoint 3
```

Use `--copy` for a writable experiment. Without a value, it copies the current
workspace or offers a picker. For a removed source, use its ID and
`--checkpoint NUMBER`. Find both in `shoal restore --json`.

Omit `--base` when copying. The copy starts at the source HEAD and follows
the usual parent rules.

### Branch

A copy goes on a new branch at the copied HEAD. The branch is the one given,
else the copied branch's name with `-copy` added, suffixed as usual when taken.
For a workspace at a commit, the short HEAD takes the branch name's place.

A start in a mode with `branch = false` refuses `--copy`.

### Copy current files

A copy of current files is a linked worktree that Git creates without checking
anything out. Shoal copies the source's index and worktree Git config into it
and clones its files, so `git status` and `git diff` match the source's.

Shoal clones each file the cheapest way the filesystem allows:

- an APFS clone on macOS;
- a reflink on Linux;
- a snapshot of each top-level entry that is a btrfs subvolume holding no
  other, as a [warmed cache's](setup.md#warmed-caches) output is;
- otherwise a plain copy.

The source must be ready, its worktree must verify, and no Git operation may be
under way there. An agent running there does not matter, since the copy only
reads the source.

Shoal refuses a source with files a checkpoint cannot hold, or Git metadata the
copy would share:

- an untracked nested repository;
- a changed submodule;
- a checked-out submodule;
- a worktree inside an ignored directory.

### Copy a checkpoint

A copy of a checkpoint checks out the checkpoint's HEAD and writes its files as
uncommitted changes, as `shoal restore` does. It does not tell staged changes
from unstaged ones. A checkpoint that kept HEAD only is refused.

### When the copy is made

A start the [agent queue](queue.md) holds makes its copy when it leaves the
queue, so it copies the files of that moment. `--now` copies them at once. To
keep an earlier moment, take a checkpoint with `shoal checkpoint` and copy it
with `--checkpoint`.

`shoal start` returns before the copy is made. The new workspace's preparation
makes it, checking the source's files as it copies them. While the source
still prepares or stops, the preparation waits until it is ready. `shoal setup`
retries a copy that failed, copying the source's files as they are then.

### Setup

A copy of current files takes its source's ignored files instead of the
[warmed caches'](setup.md#warmed-caches) clones and `setup.copy_ignored`. A
copy of a checkpoint holds no ignored files, so it starts from the warmed
caches like any new workspace. The rest of setup runs as for any workspace.

### What a copy takes

A copy takes its source's diff base: its base ref, base commit and base
workspace, or a removed workspace's from its removal record. So `shoal diff`
and `shoal conflicts` show the source's work and the copy's own.

A copy of current files keeps the source's worktree Git config, and so its
[Git profile](repo.md#git-profiles), unless `--git-profile` names another. A
copy of a checkpoint gets the profile a new workspace gets.

A copy takes none of the source's links, leases, holds, threads, ready marks or
checkpoints, and no agent session. `shoal start --copy --fork` starts the
copy's agent from a fork of the copied workspace's agent's session, which stays
unchanged. `--fork` does not combine with `--checkpoint`.

[`shoal refresh`](branches.md#refresh) copies the live source's files into the
copy again.

### Starting checkpoint and cleanup

Once its files are in, a copy takes a checkpoint of itself, its starting
checkpoint. The starting checkpoint keeps every unsaved file and does not
expire while the copy exists. A later checkpoint, an agent's included, keeps
those files too, whatever their size, while they still match it.

The commits up to the copy's HEAD count as kept, and files that still match the
starting checkpoint count as unchanged. So
[automatic cleanup](removal.md#automatic-cleanup) removes a copy with nothing of
its own, as it removes an empty workspace. Commits on top and files that differ
are the copy's own work.

Removal still deletes the copy's branch only when a remote or the default
branch has all its commits. Otherwise it [keeps](removal.md#kept-branches) the
branch.

### Who copies

Workspace processes copy only their own workspace and the workspaces below it.
They never copy from a removed workspace's checkpoint.

### Copies in the overview

A copy's overview shows `copied from` with the workspace, and
`(checkpoint <n>)` for a copy of a checkpoint. `list --json` gives
`copied_from`, with:

- `workspace`: its `id`, `name` and `branch`, or null once it is removed;
- `checkpoint`, the copied checkpoint's number, for a copy of a checkpoint;
- `starting_checkpoint`, the number of the copy's starting checkpoint;
- `head` and `commit`, that starting checkpoint's HEAD and the commit that
  keeps its files;
- `index`, the tree of the index the copy started with.
