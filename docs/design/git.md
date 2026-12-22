# Git

This file covers how Shoal uses Git: how it runs Git and reads repositories,
worktrees and their ownership, branch names, where pushes go, the default
branch, Git profiles, diffs, conflicts and local merges. The
[branches and merges reference](../reference/branches.md) says what the
commands do.

## Running Git

Every Git command Shoal runs goes through an operation of `shoal-git`, but
one: core asks Git for its system config file. The push gate's commands are
among those operations: they run without the push rewrites, so they reach the
real remote. The crate sits above `shoal-core`, so a change to it rebuilds
only the crates that run Git.

Core keeps what every process does with the Git variables it inherits. It
drops those that point Git at a repository. It asks Git for its system config
file, as [Reads in process](#reads-in-process) says, because every process
hands that answer down to the processes it starts.

Shoal's own Git commands run with `--no-optional-locks`. A background status
check therefore never holds the index lock that the user's or an agent's Git
needs.

A Git command still running after ten minutes is stopped, so a hung volume
fails the request that waits on it. Clones have no limit, since their time
grows with the repository.

The daemon's ref updates disable hooks, credential prompts and SSH askpass,
since nobody can answer a prompt there. They keep the user's SSH transport
config. Interactive Git commands keep Git's usual prompts.

Ancestry and exact-ref checks tell a negative answer from a failed command,
since reading a failure as "no" could cost work. A failed check stops what
depends on it, as [Deleting the worktree](../reference/removal.md#deleting-the-worktree)
says.

### The repository's Git gate

Creation, default-branch sync, setup, repository removal and recovery share
one Git gate per repository. Each changes the repository's worktrees or refs,
and the gate keeps those changes from overlapping.

### Pruning loose objects

[Checkpoint expiry](cleanup.md#expiry) runs `git prune --dry-run` to find
old unreachable loose objects. Only the repository path gate stays held
during this scan. Moves and removals take it before the fetch and Git gates.
Checkpoints, ref updates and fetches can finish without restarting the scan.

A snapshot can write objects before publishing its ref. A new ref can also
reach an old object after Git has walked the refs. Before deleting anything,
cleanup queues for the fetch, Git and checkpoints gates in that order.
It checks the expiry setting again and uses `git rev-list` to protect
objects reachable from current refs, reflogs and indexes.

To avoid walking shared history twice, Shoal passes up to 1024 commit tips
as extra roots to the scan and excludes those exact histories from the final
walk. The limit bounds Git's argument list. In shallow repositories the
history behind a tip can grow, so the final walk excludes nothing.

Shoal deletes only loose object files Git listed by full object ID and type.
It skips files refreshed since the scan started. The final walk and file
deletions hold the gates, so a large change during the scan or a large
number of candidates can still delay writers. External Git commands do
not take Shoal's gates.

[The pruning spec](../../crates/shoal-spaces/specs/pruning.qnt) models
writers publishing objects during the scan, path changes and cancellation.
Once cleanup dispatches deletion, the blocking task keeps all four gates
until deletion ends even if the caller stops waiting.

## Reads in process

Shoal reads a repository's location, HEAD, refs, remotes, config and
registered worktrees in process with `gix`. A Git process for each such fact
would dominate the daemon's background load.

Each read opens the repository afresh, so it catches a moved or replaced
worktree. It reads the user's and the system config as Git does, and none of
the repository variables Shoal's Git commands drop. It runs on the blocking
pool.

The daemon and each execution wrapper ask the Git on `PATH` once for its
system config file. They hand the answer down to the processes they start,
which use it while `PATH` finds the same Git. An agent's commands therefore
start no Git process to learn it.

### What Git reads

Git reads a repository that `gix` would read differently:

- one whose refs are in a reftable,
- a partial clone, whose missing objects Git fetches,
- one that enables an extension `gix` lacks,
- one whose config includes a file on a condition `gix` evaluates otherwise,
  such as one on the branch.

Git also reads for a process whose environment points Git at another
repository.

Work stays with Git where it must match Git exactly, or where a difference
could cost work:

- writes and network access,
- `status`, `ls-files` and `diff`, whose ignore and fsmonitor behaviour must
  match Git's,
- revision syntax beyond HEAD, a full ref name and a full object ID peeled at
  most once, such as a caller's `--base HEAD~2`; only those mean the same to
  both,
- the ancestry, `rev-list`, `cherry` and worktree-list checks behind removal
  and cleanup decisions.

Shoal checks branch names in Rust, by Git's rules.

## Worktrees

Shoal creates and removes worktrees with plain Git, with Git's hooks disabled.

### Ownership

A marker in the worktree's Git admin directory names the workspace and proves
that Shoal owns the worktree. Shoal writes it on creation, adoption and
verified repair.

Git keeps the admin directory across moves and makes a new one when the
worktree is created again. Device renumbering, restores and copies thus keep
ownership, and a replaced worktree loses it. A byte-for-byte copy of the admin
directory therefore counts as the same worktree.

The marker is the only proof of a worktree whose creation finished. An
unmarked admin directory needs an explicit reclaim, and Shoal never adopts a
moved or replaced directory silently. [Repair](../reference/daemon.md#repair)
says what the user does then.

### Removal

Before `git worktree remove`, Shoal marks the worktree's admin directory. No
decision then reads Shoal's own deletions as unsaved work.

A removal stopped partway checks out the `.git` link and the tracked files it
deleted again. When it cannot, it fails the workspace with a `removal stopped`
error. Startup or the next removal restores the files once the admin directory
proves the worktree is the workspace's.

A workspace that was readied or failed in another way since has lost that
error. Shoal then drops the mark, and the deletions count as the workspace's
own changes.

`git branch -D` deletes the branch only when the removal decides so, as
[Branches](../reference/removal.md#branches) says.

## Branch names

A space's name is a free-text label that may repeat. It says what the work is
and identifies nothing. A new space takes the most telling name known at its
creation, in the order [Space names](../reference/workspaces.md#space-names)
gives. Only `shoal set --name` changes it, so a name never shifts under the user.

A workspace's directory name derives from its branch. It takes a suffix while
another workspace of any repository has that name, so a collision after
[normalization](../reference/workspaces.md#worktree-directories) touches no
existing work.

`start --branch` takes the name as typed, as `git switch` does. An existing
branch opens. A new branch is created under exactly that name or refused, since
a suffixed branch is not the one the user asked for. One flag both opens and
creates, so the user never picks a spelling for a branch that may or may not
exist. [Branches](../reference/workspaces.md#branches) says how a start opens
a local or remote branch.

Shoal suffixes only the branch names it derives, as
[Suffixes](../reference/workspaces.md#suffixes) says. A suffix never changes
the space's name.

### Branch changes

`shoal branch rename` changes a ready workspace's branch in one durable
operation. `shoal branch create` gives a workspace at a commit a new branch at
its HEAD the same way, which makes it a branch workspace. Both record the
branch the workspace moves to before Git runs. A retry then reads the worktree
to finish or cancel the change, instead of running Git again.

The workspace keeps its name, path, identity, resources and links. An
interrupted change blocks reuse of the workspace until an explicit repair, or
until cleanup verifies that its worktree is deleted.
[Rename a branch](../reference/workspaces.md#rename-a-branch) and
[Create a branch](../reference/workspaces.md#create-a-branch) say what each
refuses.

A new branch takes a name no local or remote branch has, so its first push
creates a branch of its own rather than joining another. A workspace at a fork
PR's head records that its branch builds on that PR, which a new PR's default
body names. Its assigned PRs become related in the same transaction, since
their heads are not the new branch and their merges cannot complete its work.

`shoal branch create --head` instead gives a fork PR's workspace a branch that
pushes to the PR's head, where the PR lets maintainers push there. Shoal
writes the fork's remote and the branch's upstream and push settings before
it creates the branch, so a branch Git created never pushes elsewhere. The
remote records the commit the workspace started at as the fork's, rather than
fetching, since a daemon fetch from a private fork has no login. The PR stays
assigned, since its merge completes the branch's work. Such a branch takes a
new branch of its own, as a workspace at a commit does, once the fork stops
taking its pushes.

The stored intent names which change it is, since a creation from such a
branch moves a workspace that has a branch already, as a rename does.

Git moves a branch's own settings on rename, but not a remote's push refspec
that maps it, so a rename maps the new name before Git runs and drops the old
mapping after. It moves only the repository's own refspecs; one in an included
or global file is the user's. A retry of an interrupted rename settles those refspecs on
whichever name the worktree has, since a refspec whose branch is gone fails
every plain `git push`.

Whether a branch pushes to a fork PR's head is read from Git, not recorded: it
does while it builds on an assigned PR and pushes through the remote Shoal
added for that PR's fork. Recording a head the forge reports moves only that
remote's own tracking ref.

A branch switched outside Shoal, such as with `git switch` in the worktree,
shows in the daemon's sweeps as a `branch_changed` event. It changes no
recorded ownership.

## Pushes

Shoal selects the first configured remote from `branch.<name>.pushRemote`
and `remote.pushDefault`. It defaults to `origin`. Shoal uses the name
that remote's push refspecs map the branch to, otherwise the branch's own
name.
`pr open`'s push, an approved push and the PR that `pr open` finds or opens
all follow that branch.

Shoal reads every remote's push refspecs. When several refspecs map a
branch to different branches, Shoal uses the first mapping for a push or
PR. The push gate passes an agent's plain `git push` as Git sends it.
[`branch delete --merged`](../reference/branches.md#delete-branches) keeps
every mapped destination. A matching refspec (`:` or `+:`) also keeps
the branch under its own name. Without a push override, Shoal checks the
remote plain `git push` would use if that differs from `origin`. Git uses
`branch.<name>.remote` when configured. Otherwise Git uses the only
remote in a repository with one remote and `origin` elsewhere.
With `push.default=upstream` and no push refspecs, Git publishes to the
upstream branch name. Merged deletion keeps that name at the remote's
push URLs even when the fetch URL points to another repository.

Shoal reads no upstream to decide where a push goes. An upstream set by hand
to another branch, such as the default branch, would otherwise send a
workspace's commits there.

## The default branch

Shoal finds the default branch from the remote's HEAD, or from the checkout's
current branch without remotes, as
[Base branch](../reference/workspaces.md#base-branch) says. It never guesses
`main`.

A new branch starts from the local default branch as the last sync left it.
Creation thus waits on the remote only to learn a remote HEAD it has not
cached. A `--base` that names a configured remote's branch fetches it first,
and a failed fetch refuses the creation.

### Sync

The daemon fetches the default branch's remotes under a fetch gate of its own,
which moving or removing the repository also takes. Only then does it
fast-forward the local default branch, under the repository's Git gate.
Creation therefore never waits on a sync's fetch.
[Default branch sync](../reference/repo.md#default-branch-sync) says when a
sync runs and what it leaves unchanged.

The sync advances a clean registered checkout itself, since Git refuses
`git fetch` into the checked-out branch. It never pushes or moves a
workspace's branch. A workspace takes the default branch through plain Git,
`shoal refresh`, or the fast-forward an admitted agent's start makes.

Commands that only read the default branch never sync. None of them waits on a
fetch or handles a failed sync. A failing sync needs the user only once it has
failed for the stretch of awake time the reference names, so a brief outage
or a wake before the network does not reach them.

A fetch of a whole remote also deletes the tracking refs of branches the
remote no longer has. Cleanup counts commits on a tracking ref as pushed, so a
stale ref would hide commits that exist only locally.

A refresh fetches a branch into a private temporary ref, never the shared
`FETCH_HEAD`, so concurrent fetches never read each other's result.

## Git profiles

Shoal applies a [Git profile](../reference/repo.md#git-profiles) through Git's
per-worktree config. One workspace's profile thus leaves the other worktrees'
settings alone. Shoal writes it before setup, so setup's Git commands use it.

A profile changes no repository layout or extension. Shoal enables the shared
`worktreeConfig` extension only where the layout supports it.

## Diffs

`shoal diff` compares with the fork point of the workspace's recorded base, so
commits the base gains later never show as work. It runs native `git diff`, so
the user's diff settings apply. [Diff](../reference/branches.md#diff) says how
it finds the fork point.

## Conflicts

`shoal conflicts` asks `git merge-tree` whether committed HEAD merges cleanly
into a target. It writes only objects, so it changes no worktree, index or ref.

### Trial merges

The conflict checks and the [merged check](cleanup.md#merged-branches) run
trial merges in the background. A trial merge changes no workspace's files
and runs no code the repository configures.

A trial merge reads attributes from the target commit, as a merge in the
target's checkout does, rather than from a worktree. Built-in attributes such
as `merge=union` and `-merge` therefore decide its result.

Git writes an external merge driver's inputs into the directory it runs in.
In a worktree, a `shoal merge` would refuse them as untracked files, so a
trial merge runs in the repository's common directory. There each
`merge.<driver>.driver` the config names gives way to `git merge-file`, Git's
own text merge, so a slow driver cannot hold up the check. A file whose driver
would resolve a conflict that a text merge cannot is reported as conflicted.
The forge reports it the same way, since forges run no merge drivers. Merges
that Shoal performs, such as `shoal merge`, run the drivers.

### Files changed on both sides

Git merges two branches that pick the same migration or protocol version
cleanly, since their edits agree. A repository therefore lists the files that
hold such numbers as `[conflicts] sensitive` paths and globs, and `conflicts`
reports each one that both sides changed, as
[Files changed on both sides](../reference/branches.md#files-changed-on-both-sides)
says. Identical content proves nothing, since two branches that pick the
same number make the same edit. The check leaves a file out when the target
holds every commit by which HEAD changed it, under the new IDs a rebase merge
gives them: HEAD's numbers are then already the target's. A commit keeps its
author, author date and subject through a rebase, and the lines it changes
unless the rebase resolved a conflict there. The check matches a commit's
change to the file by all of those.

Ordinary changes rarely break the default branch this way, so Shoal has no
merge queue.

### Conflicts between spaces

Parallel work in one repository may collide long before either side merges,
and each late collision costs a rebase, a push, a CI run and a review. A
repository that pays much for that turns on `[conflicts] between_spaces`, and
Shoal checks its unfinished workspaces' branches against each other. It is off
by default, so a repository whose conflicts cost little pays nothing.

A workspace is unfinished while it is ready, not done and on a branch with
commits the default branch lacks. A pair where one side builds on the other,
by its history or by recorded bases, however many lie between, cannot
conflict that way and is left out.

Each machine checks only its own workspaces, at their local branches, and asks
no other machine. The other machines' workspaces come from the hub's
[directory](hub.md#the-directory-of-spaces), whose summary of a workspace
carries its unfinished branch, the stack below it, its PR and its start.
Shoal checks those at their pushed branches, which the default branch's sync
brings in. Without the hub, the check covers this machine's workspaces alone.

A stack holds every workspace a branch builds on, done ones included, since a
done workspace's stack stays until it merges.

A background pass every 30 seconds checks each pair whose heads moved since
its last check, in two stages that keep it cheap:

1. Shoal lists the paths each branch changed since the pair's merge base,
   which a merge of them compares, and keeps the list while the head stays.
   Branches forked from the same commit share that base, so a head's list
   serves every such pair. Two branches can conflict only where they changed
   the same path, where a file one changed is a directory the other changed,
   or where one changed something in a directory that holds a file the other
   deleted, as a rename of that directory or one above it does. Two branches
   that collide nowhere get no merge. Branches with several merge bases, as
   criss-cross merges leave, always get one: no single base shows what their
   merge compares.
2. The others get the trial merge of [Conflicts](#conflicts), with the
   [files changed on both sides](#files-changed-on-both-sides).

Every Git read of the check runs in the repository's common directory, never
in a worktree, and its merges are [trial merges](#trial-merges), so a
background check writes nothing into a workspace.

The store keeps what each pair's last check covered, by this machine's
workspace and the other: both heads, the branch the report went under and a
digest of the sensitive patterns. A pair is therefore checked, and reported,
once per pair of heads. It is reported again when the repository lists other
sensitive files, or when the branch is renamed, since its update waits under
the branch's name.

A pass forgets the pairs whose side is done, removed or merged. While the hub
cannot be read, it keeps the pairs with other machines' workspaces, so
reconnecting reports none of them again.

A conflict goes to each side's agent as [links](links.md#merge-conflicts)
says. The workspace started later stacks on the other, or stops until the
other merges. Of two started in the same second, the one with the greater ID
counts as later, so exactly one of them yields. Its agent decides: Shoal
changes no branch.

Only this machine's workspaces record a base, so a workspace whose older side
runs elsewhere is told to rebase onto that side's pushed branch instead.

## Merges

Git already merges and rebases a workspace onto the default branch, so Shoal
has no command for that direction.

### One merge command

`shoal merge` is one command for a space's work, whichever way it merges. The
daemon decides from the space's links. It merges the one open PR the space
links as assigned or opened on the forge, and otherwise a workspace's branch
locally.

It reads each linked PR's state from the forge, since no poll follows an
opened PR. It refuses several open PRs rather than guess one.

No flag merges locally past an open PR, since that would bypass the PR's
review. Closing the PR is that decision.

`merge` merges a space's work either way, so it is top-level rather than under
`pr`. It reads a PR it is given as the cross-kind verbs read items.

### Method

`[merge] method` sets the method of both kinds of merge, so a repository
merges the same way with or without PRs.
[Method](../reference/issues.md#method) says which method a PR merge takes
without it. A squash merge's message goes to the forge only where Shoal knows
that the method squashes.

### Local merges

A local merge is the guarded substitute for a PR. It merges by any of a PR
merge's methods. It leaves the workspace's branch as it was, as a forge's
squash or rebase merge leaves a PR's.

A squash commit is made with `git merge-tree` and `git commit-tree`, so the
merge touches no checkout. A rebase replays the branch's commits in a worktree
of its own. The default branch then fast-forwards to the commit either makes.

A merge holds the repository's Git gate for its tracked execution. The daemon
of the workspace's machine checks the merge and refreshes the default branch.
It also decides, from its own settings, whether and where the merge pushes and
whether it asks first. An operation worker there merges. A merge or unmerge of
another machine's workspace therefore runs on that machine.

### Merge queue candidates

A merge queue candidate is the commits that a batch of PRs becomes on top of
a base commit. `shoal-git`'s `candidate::build` takes the base, the PRs' heads
in queue order and the method:

- A rebase copies each PR's commits beyond the base onto the candidate so
  far, as `git rebase` picks them: merges are flattened, and a commit whose
  change the base already took is left out. A commit that changes nothing
  once copied is dropped.
- A squash makes one commit per PR from the PR's changes since it forked,
  with the message the caller gives.

A PR that conflicts with the candidate before it is left out, with its
conflicted paths, and the PRs after it replay onto the candidate without it.
For each other PR, the result names the last commit that holds its changes.

Candidates are deterministic: the same base and heads give the same commit
IDs in every clone and on every machine, so any machine can rebuild a batch
and recognize its commits. `git rebase` and `git commit-tree` would take the
committer and the time from the machine that runs them, and could sign. A
copy instead keeps the original commit's author, committer, both dates,
encoding and message byte for byte, and Git writes it as an object with
`git hash-object`. A copy carries no signature. A squash takes its author,
committer and dates from the PR's head, and its message, cleaned as
`git stripspace` cleans it, from the caller.

Each copy and squash is a [trial merge](#trial-merges): a copied commit
merges with its parent as the merge base, as `git cherry-pick` does. The
candidate's Git commands run in an empty, temporary Git directory that reads
and writes the repository's objects. They read no global, system or
repository config, no attributes but those of the merged tree, and no replace
refs, since any of these could change a merge on one machine. A candidate
writes only objects, in the repository's common directory, and changes no
worktree, index or ref.

The queue moves refs with a
[leased push](forge.md#leased-branch-updates), which updates them only
while each holds the commit the queue read.

### Recorded merges

A local merge is one of the spaces' [operation records](daemon.md#operations-recorded-in-the-store),
so it survives a restart, a reboot and the loss of its worker. The daemon
records the merge before its worker starts, with its options and the scope of
the space that asked. It records each step's state before the worker takes
the step: `merging` before the merge execution, `pushing` before the push.
The merge execution records its plan before it merges: the branch's commit,
the default branch's commit and where the merge pushes.

The push is a step of its own. The worker pushes the commit that the merge
left on the default branch, without forcing.

A worker can exit before it reports a step, or a daemon can restart. The
daemon then checks the repository before the step runs again. A default
branch that holds the planned commit, by any method, holds the merge, so the
merge goes on to its push. A remote branch that holds the merged commit holds
the push, so the merge ends. Otherwise the next worker repeats the step. A
step that reports a failure gets the same check, since a killed merge
execution can fail after it moved the default branch, and a push can be
rejected after a later push published the merge. The
registry [replaces a lost worker](daemon.md#replacing-a-lost-worker) in the
same operation. A restarted daemon resumes the merge in a new operation whose
worker acts in the recorded scope. An alert tells the space that asked, or
else the user, how the merge ended. A resumed merge whose worker does not
start stays recorded for the next restart.

The push runs outside the repository's Git gate, so `unmerge` refuses from
the time a merge of the repository plans a push until that merge ends. The
merge execution releases the gate before the merge records `pushing`, so the
refusal starts at the plan. The push would publish the default branch the
unmerge rewrites.

The merge's point of no return is the default branch holding it. A cancel
before then interrupts the merge execution and ends the merge, as
[Cancellation](#cancellation) describes. From then on, the merge finishes,
including its push.

`crates/shoal-spaces/specs/merges.qnt` models the steps, lost workers,
restarts and cancels.

### Confirmation and approval

A push publishes the merge where a local reset cannot reach it, so a merge
that pushes asks the user first. It asks after the daemon's checks and before
anything changes. The question names the direction, since `git merge main` in
a workspace merges the other way.

An agent's approval request names the method and a squash's message, so
approving a merge commit lets no squash through. The approval is the merge's
confirmation, as [Confirmation](../reference/branches.md#confirmation) says.

### Unmerge

A local merge can be undone, so `unmerge` is a command of its own rather than
a flag that flips `merge`.

The daemon records each merge with its method when the merge's execution ends.
It reads the merge from what the default branch holds, not from what the
worker reports: a squash as the one commit whose tree merges the two, a rebase
as the chain that replays the branch's commits. It drops the record of a merge
the default branch no longer holds or its upstream has.

Records follow the branch, not the workspace's ID, so the merge of a restored
workspace stays undoable. An unmerge is an operation of its workspace, so a
workspace that cleanup removed is restored first. When cleanup deleted the
branch, `unmerge` creates it again, so its commits stay on a branch.

The daemon plans an unmerge under the repository's Git gate, with the same
checks and approval as a merge. It records the plan as an
[operation in the store](daemon.md#operations-recorded-in-the-store) on the
workspace before anything changes. The plan names the merge, the default
branch's commit before the merge and its tip when planned. The daemon then
takes one step at a time, each under the Git gate, as the operation's worker
asks for it. It records the next step before it takes it:

1. When commits came after the merge, it replays them in a worktree of its
   own and records the replay's last commit as the target. Otherwise the
   target is the commit before the merge.
2. It moves the default branch from the planned tip to the target in one
   step, and rewrites the records of the merges it replayed while it still
   holds the gate. This is the point of no return.
3. It creates the branch again where it is gone.

Each step checks again that the default branch stands at the planned tip
before it moves it, so a repeated step never undoes another merge. A move
that finds the branch at its target already took effect. A cancel
before the move ends the unmerge at its next step with nothing changed. From
the move on, the unmerge finishes.

The unmerge recovers from the step it recorded when the daemon restarts or its
worker is lost, and a lost worker is
[replaced](daemon.md#replacing-a-lost-worker) under the same operation. A
recovered move reads where the default branch stands. At the planned tip or at
the target, the move step repeats, and finishes a move that took effect with
the records' rewrite. Anywhere else, something else moved the branch, and the
unmerge ends failed without changing it. Any other step repeats. After a
restart, an alert tells the space that began the unmerge how it ended.
`crates/shoal-spaces/specs/unmerges.qnt` models the steps, cancellation, worker
loss and restarts. Its invariants allow at most one move of the default
branch.

Only a revert undoes a pushed merge, so `unmerge` refuses one. It makes no
revert commit; [When unmerge refuses](../reference/branches.md#when-unmerge-refuses)
gives the revert for the user to push.

### Cancellation

A cancelled merge stops its process group first. The wrapper then rolls back
an incomplete merge, keeps a completed one and reports a recovery it cannot
make safely. An unmerge's cancel is recorded, as Unmerge says.
