# Completion and cleanup

This file covers how a space's work ends and how Shoal keeps it: holds,
completion, absorbing, removal, checkpoints, restores, kept branches and
automatic cleanup. [Completion](../reference/completion.md) and
[removal and cleanup](../reference/removal.md) say what the commands do.

## Principles

Removal is reversible. A workspace's removal keeps a checkpoint and any branch
with work no other branch has, a chat's keeps its record, and `shoal restore`
reopens either. Spaces are
therefore cheap to remove. The one exception is a disposable space, of either
kind, which holds nothing worth keeping, so its removal keeps nothing.

Users should not have to decide about branches. Removal deletes a branch only
when that loses nothing, and keeps every other.

Since removal is reversible, an agent keeps a space only through an explicit
claim on it. One that needs the user asks. A hold, a thread the space opened
that waits, a pending PR proposal or push request, and an agent launch waiting
in the agent queue each keep the space from every unattended removal,
completion and PR cleanup included.

## Holds

A hold is a named claim that someone uses a space. It is independent of
completion, so a finished space stays while someone reviews it. Holds persist
across daemon restarts. Each hold records who placed it: the user, or an app
that hosts an external session, or an agent.

Releasing the last hold makes the space eligible for cleanup again. Release
stays available through failed or active lifecycle operations and hooks, so a
hold never traps a space. Explicit removal lists the holders and releases the
holds with the space's record. A held space keeps its parent from idle and
merged cleanup, as any space below does, but never from the parent's explicit
removal. A hold never survives the space's removal. A deleted worktree goes
even while held: the cleanup sweep still forgets it.

Scoped callers hold and release the spaces below their own directly, so a
coordinator keeps what its children need. Holding their own space is an
approval request, which approval carries out, since an agent keeps its own
space only through a claim another grants. Agents release the holds agents
placed, and the user's as their `user_holds` permission allows
([permissions.md](permissions.md#creating-and-removing-spaces)).

## Completion

### What completes an assignment

Only an explicit `done` completes an assignment. Closing an issue or merging a
PR does not; [merged cleanup](#merged-cleanup) removes unused merged
workspaces from their state instead. Agent instructions make `done` the last
step of every assignment.

Shoal persists a completion apart from the space's lifecycle state. The
completion binds to HEAD and notifies the space's coordinator, or else the
user. It does not claim that the work merged.

A `done` that would change nothing fails, and so does an `--undo` without a
completion. A misplaced signal is then reported instead of passing silently.

`done` stops the space's demos after it records the completion, under a
[claim](daemon.md#claims) on the space's items. Completion cleanup claims
them too, so it cannot remove the space before the demos stop. A demo that does not stop leaves the
completion in place, since the work is finished either way. `done` reports
the failure and names `shoal demo stop`: running `done` again would change
nothing, so it cannot retry the stop.

Withdrawing a completion keeps links and merge requirements but never defers
cleanup. Only the claims under [Principles](#principles) keep a space.

### Results

An assignment that ends with a finding rather than something to merge hands
back files with its completion. They are the space's results among its
attached files. Attached files outlive the space, as
[coordination.md](coordination.md#retention) describes, so the user or the coordinator's
agent reads them after the worktree is gone.

### Chats

A chat's `done` records its completion on the chat as a workspace's does, with
cleanup by the same setting. Only a workspace's completion reads a branch,
verifies a worktree or takes `--integrated`, since a chat has no branch another
could integrate. A done chat's agent keeps running until completion cleanup
removes the chat after the grace period. The chat shows as done until `--undo`
withdraws the completion.

### The completion hook

The daemon runs `hooks.post_done` after it persists the completion and before
cleanup. The hook comes from the normal config layers and receives the space's
hook identity and the keep or cleanup choice. It runs where the space's agent
works: a workspace's worktree, or the checkout a chat runs in. A
chat without a repository runs the global config's hook in `root_dir`.

The hook is bounded in time and excludes lifecycle and permit changes. A hook
that fails to start, fails or runs out of time fails `done` and sends an
alert. It neither undoes the completion nor blocks cleanup. Each explicit
`done` runs the hook again. Shoal neither queues hook events nor replays them
on restart.

### Serialization

Completion and PR cleanup serialize per workspace through a
[claim](daemon.md#claims) on the workspace's items. A cleanup sweep holds a
workspace's claim only while it handles that workspace, its forge lookups and
removal included, so commands for one workspace never wait for another's.

The claim covers the completion hook, so the hook must not call Shoal
mutations of its own workspace's items. A completion without a hook takes no resource
guard, so an agent-exit hook may run `done`. A configured completion hook
cannot nest inside another guarded hook.

### Completion cleanup

`[cleanup.done] enabled` decides whether `done` requests cleanup, and
`done --cleanup` requests it regardless. A completion without cleanup keeps the
space from idle and PR cleanup until another completion requests cleanup or the
user removes the space. Merged cleanup still applies.

Without a PR registration, completion cleanup needs clean files and every
commit kept, or a completion marked integrated. The integrated mark says that
another branch has HEAD's work under commits whose patches were edited. No
check can match those commits, so only the agent that took them can say so. The
mark binds to HEAD like the completion. It keeps the branch, since no remote or
default branch has its commits.

With a PR registration, completion cleanup waits for the
[PR's merge checks](../reference/completion.md#watched-prs). A registered
workspace stays out of idle cleanup until the registration clears or the
workspace goes. `[cleanup.pr] enabled = false` pauses PR cleanup without
touching links, which serve more than cleanup.

Completion cleanup stops tracked executions through the shared removal path. It
then checks the files and HEAD again, after the removal hooks too. A changed
HEAD keeps the workspace until a new `done`. A tracked agent's exit wakes the
cleanup sweep after its exit hook, without waiting for the polling interval.

A done space's completion takes the spaces below it even while something
keeps the space itself, such as a hold or a PR watch. The end of an agent
that cleanup's removal stopped
[alerts no one](../reference/alerts.md#agent-stops-and-exits), since the
removal's own notice reports it. Otherwise each agent's exit would alert the
coordinator a second time, and wake the done space's agent for work that is
finished. A removal someone asks for sends no notice, so the end of the agent
it stops still alerts.

## Absorbing

`shoal absorb` is how a coordinator takes a finished space's work into its own
space, instead of merging it with Git and removing the space. It needs no
permission of its own, since it ends in removing a space below the caller,
which scoped callers may do. It takes only done work unless forced, because
absorbing ends the space.

Code goes only where a branch of its repository can take it. Absorb uses the
local merge `shoal merge` uses, generalized to a target branch in its own
worktree. That worktree need not be clean: every merge method makes its commit
without touching a checkout, then the target fast-forwards, and Git keeps the
worktree's other changes. Uncommitted files arrive as uncommitted changes for
the taking agent to review, never as a commit.

Absorb checks everything before anything moves. It withdraws what binds to the
absorbed branch, PR proposals and push requests, instead of rebinding it. The
removal path takes the space last, so its checkpoint and branch keep what was
left behind. The space's children move up one level through one operation,
which a general reparenting command can reuse.

## Removal

### The removal path

After stopping the agent and before deleting the worktree, Shoal checks
completion against the current HEAD. A chat needs only its completion.
A move or conversion keeps the work alive. Shoal saves a verified ID in
`completed_removals` before deleting files. A retry rechecks a remaining
worktree. If Git has removed the worktree or left its directory without
its registration, Shoal keeps the verified result. The hub report
only includes IDs after the live space record goes. That evidence
survives expiry of the restore record so a late blocker check can release
the wait. Creating a space under the same ID clears the evidence.

Manual and automatic cleanup share one removal path for every space. It runs
the space's steps, and the worktree's steps where the space has one:

1. Establish ownership.
2. Stop the owned executions, saving the agent sessions but no commands. A
   worktree whose directory is gone keeps no sessions.
3. Remove the spaces below.
4. For a worktree, run the removal hooks.
5. Keep the space's [removal record](#removal-records), with a checkpoint of
   its worktree.
6. For a worktree, take down the owned containers, remove the owned simulators
   and remove the worktree.
7. Release the leases with the space's record.

A failure keeps what a retry needs. Each inspection covers a different
interval, even when the caller passes `--yes`.

- The CLI asks what removal would discard. The daemon checks again after
  reserving the space, before stopping anything. A user may have edited
  files or switched branches since the CLI asked.
- Stopping commands and agents can write files. The daemon checks again
  before removing children or running hooks.
- Children, hooks and remaining processes can change files or commit work
  as they stop. The daemon checks ownership and policy again after they
  finish. This inspection decides whether to keep the branch.
- The [checkpoint](#what-a-checkpoint-holds) reads the files afresh.
  Recording usage and preparing the checkpoint can take time, and the
  reservation leaves users free to edit files.

Manual removal asks before it deletes uncommitted or untracked files, or
commits on a detached HEAD, since no branch keeps those. It also asks when it
removes spaces beyond those named: the spaces below one, and every member of a
set, as [Confirmations](cli.md#confirmations) says.

### Started removals

A removal that passes its first checks has made its decision: it goes on to
stop the space's agent, and a failure or an interruption after that leaves a
space nobody uses. Shoal therefore carries such a removal through. Before it
changes anything, the removal records a started removal with its cause and
the attempt's number and start. The record goes with the space. The cleanup
sweep retries the removal once the retry delay after its latest attempt has
passed: a minute after the first, doubling up to an hour. A retry counts as
an attempt when it begins, so one that fails its first checks waits too. A
failure, the daemon's stop and work that ends early all leave the record in
place, so the next sweep after the delay tries again, whatever kind of space
it is. A check that refuses once the attempt is recorded, such as finding
unsaved work the user did not confirm or a changed HEAD, ends the started
removal instead: no retry removes what a check kept. A failure to carry the
removal out, such as a Git or file error, leaves it for a retry. A retry of a
manual removal takes only the spaces below that its caller confirmed.

A retry is the space's removal again, as its parent's removal takes it. It
neither waits out a grace period nor rechecks what the first attempt
decided, and a worktree goes with its unsaved files once a checkpoint keeps
them, so `shoal restore` gives back what changed meanwhile. Something that
takes the space back into use after the latest attempt began ends the
started removal instead: an agent's start, an undone completion, a space
created below it or a new hold. A retry of automatic cleanup also takes only an unused worktree, as
the cleanup did, so a process working there ends it too. The retry checks
this again once it holds the space, so nothing takes the space back while it
goes.

The user hears of a removal that keeps failing once, after its third attempt,
as a `removal_failed` alert with its error. Removal errors that say what
finishes a removal name no space, since a restore gives a space a new
number.

The removals of a parent's children, of a deleted directory, a conversion,
`shoal worktree rm`, a move and a repository's removal record none: the
parent's record covers its children, the sweep forgets a deleted directory
on every pass, and the others keep the space or end with the operation that
made them.

### Manual removal in the background

Manual removal answers its request once it has reserved the space and passed
the checks it makes before it changes anything. The rest goes on in the
background, unless the caller waits for it, so the caller does not wait for
stops, hooks and the worktree's deletion. A daemon update waits for that work.
A later failure keeps the space and reaches the agent that asked, or else the
user as an alert, which says when Shoal [tries again](#started-removals).

### What Git leaves behind

Git forgets a worktree once it starts deleting the worktree's files. Removal
therefore deletes what Git could not. When that fails, or a checkout fails, a
later removal deletes what is left without Git, as it deletes a disposable
workspace.

That removal must prove the directory is the workspace's own. The `.git` link
proves it while it names a deleted admin directory of the repository. Git may
delete that link, and `git worktree prune` the admin directory, before a removal
stops. The directory's identity then proves it, which every removal records
before Git begins deleting.

Git no longer has the workspace's HEAD, index or ignore rules at that point.
For a workspace that is not disposable, removal reads the files left against
its branch's commit and takes the commit's missing files as unchanged. The
files that differ are unsaved work, which the checkpoint keeps laid over that
commit.

## Checkpoints

### What a checkpoint holds

A checkpoint is a commit of a worktree's HEAD plus the unsaved files Git does
not ignore. Shoal builds it with a temporary index, keeps it under
`refs/shoal/checkpoints/<commit>` and records it in the store under its
worktree, whose numbering outlives the worktree, so a number never names a
second checkpoint.

Every snapshot, a checkpoint or an [edit snapshot](coordination.md#snapshots),
leaves out two kinds of untracked files that Git does not ignore. One is build
output in a directory holding a valid `CACHEDIR.TAG`, which Cargo writes into
every target directory whatever its name. The other is a file over 100 MiB.
Each rebuild changes build output, so storing it would grow the repository's
object store on every pass. Returning to a checkpoint leaves both kinds in
place, as it leaves ignored files, and refuses to overwrite a large file with
a version the checkpoint holds. Removing the worktree deletes build output.
A large file is no one's to rebuild, so a checkpoint that leaves one out
counts as omitting files: automatic removal keeps the workspace, and a copy
refuses it.

A ref is named by its commit, so it belongs to whichever records keep that
commit. Moving checkpoints to another worktree therefore changes only records.
Shoal deletes a ref that no record keeps. It writes the ref before the record,
so a record never names an unreachable commit. The checkpoints gate excludes
expiry while Shoal writes the pair.

For a worktree Git still tracks, the checkpoint reads Git status between
its two HEAD checks. The same list of changes tells Shoal whether it needs
a new commit and whether it can keep the files. A deletion or an empty
untracked file needs a commit even though it adds no bytes.

A checkpoint keeps HEAD only when the unsaved files include an untracked nested
repository or a changed submodule, whose files it cannot hold. It keeps the
other unsaved files beside an untracked file too large for a snapshot, and
counts as omitting files. A snapshot fails
when HEAD or the branch moves while Shoal takes it, so its record's HEAD always
matches its files.
A snapshot also fails when the repository lacks the commit HEAD names, since a
ref to a missing object breaks every fetch in the repository.

### When Shoal takes one

Shoal takes a checkpoint on request, when an agent exits or is stopped while
the workspace is ready or stopping, before a restore to a checkpoint, on
removal and when a copy starts. Each one but a requested one extends the newest
checkpoint instead when it would keep the same branch, HEAD and files. An
agent's checkpoint waits until the processes the agent left are proven stopped.

`[cleanup.restore] archive_max_mb` caps only the checkpoint of an agent's exit
or stop. That checkpoint's files stay in the worktree, so leaving them out
loses nothing. Above the cap it keeps HEAD only, unless the files are a copy's
starting ones. The cap bounds the time each agent stop spends hashing large
untracked files, and the versions a large changing file would pile up. Every
other checkpoint was asked for or may hold the files' last copy, so it keeps
them whatever their total size.

### Expiry

Checkpoints expire after `retention_days`, and so do those of a worktree that
neither exists nor has its removal checkpoint in a removal record. A copy's starting checkpoint expires only once the copy is
gone.

Deleting a checkpoint ref or changing a code version ref requests a
[scan for unreachable loose objects](git.md#pruning-loose-objects).
Large loose blobs alone never start Git's automatic gc. Shoal uses the
repository's `gc.pruneExpire` with Git's default of two weeks. `never`
disables pruning. Shoal leaves packed objects to the user's gc.

Foreground work can run throughout the scan. Cleanup retries a failed
prune on the next pass that can take the gates, even if no more refs
changed. The daemon remembers the repository ID in memory. After a
restart another ref change requests pruning again.

Checkpoint objects stay in the repository's object store, since checkpoint refs
also keep a removed workspace's HEAD reachable after its branch is deleted.

### Returning to a checkpoint

Restoring a checkpoint reserves the `restoring` lifecycle state, which excludes
other lifecycle operations and holds new executions until it ends. The restore
first keeps the current state in a checkpoint. It then cleans untracked files
under the current ignore rules, resets the branch and applies the snapshot's
files without staging them. Scoped callers may restore their own workspace's
checkpoints, since the replaced state stays a checkpoint.

## Restores

### Removal records

Every removed space keeps one removal record, but a disposable one and one
whose worktree's directory was gone, whose agents saved nothing. It holds
what every space has: its parent, links, mode, permissions, the directory it
ran in without a repository, and the recovery records of its stopped agents.
Where the space had a worktree, the record's worktree part holds its base, its
branch and the checkpoint the removal took. One restore path reopens the
space, then its worktree where the record keeps one.

The record persists before removal deletes any of the worktree's files, so an
interrupted or failed removal stays restorable. Shoal does not offer the
records of spaces that still exist, and a restore takes the record in the
write that records the space. A retried removal replaces the record with
a new checkpoint, and the earlier checkpoint stays. When the removal's
checkpoint keeps HEAD only, merged cleanup keeps the workspace instead.

A record with a worktree part expires with its checkpoint. A record without
one expires with the space's attached files.

Core keeps the part of a record that other subsystems read: the space, its
repository and when the record expires. `shoal-spaces` keeps the rest, which
goes with that part.

A record also keeps the space's threads, changes, handoffs and the session
files of its [ACP agents](agents.md#acp-agents), which go once neither the
space nor its record is left. The threads lose the space's number
until a restore gives it one.

### Reopening a space

A restored space keeps its ID and takes a new number, so its checkpoints,
events, files and proposals are its own again without rewriting. A workspace
converted into a chat leaves the chat its ID. The conversion therefore records
the workspace, with its checkpoints, under an ID of its own, and its restore
opens it under that ID beside the chat.

A restored space goes below its recorded parent while that parent takes it, and
else at the top level with a warning. It restores alone: the spaces removed
with it keep their records.

A restore reopens every space on one path: its record, its links, its threads
and its agents' recovery records. `shoal resume` restores those agents as a
stopped space's, since reopening is a step on the way back to the work. The
write that records the space takes its record. Once the files are back, one
transaction deletes what keeps them from expiring.

Only the worktree step depends on what the space had. A space without a
worktree goes back where it ran. For a space that had one, the step records
the space with its worktree, as a start's does, and reopens its branch through
the existing-branch path. It creates the branch at the removed HEAD when the
branch was deleted, and takes a branch named after the short commit when it no
longer contains that HEAD. It then applies the snapshot's files without
staging them. The caller requests setup on the machine that reopened the
worktree, including [across a hub](hub.md#requests-across-machines).

A restore first claims the record, which keeps the record, its checkpoints and
its files from expiring for an hour while the restore runs. A restore excludes
link changes, like other lifecycle operations.

A scoped caller restores a removed space only below its recorded parent, which
must exist within the caller's scope, as it creates children only there. The
daemon decides, and lists a scoped caller only what it may restore.

## Branches

### Merged branches

A branch is merged when the local default branch, or its remote-tracking
branch:

- records HEAD's tree,
- contains HEAD,
- takes HEAD's [trial merge](git.md#trial-merges) without changing its tree,
  as after a squash merge, or
- has an equivalent patch for every commit since the fork point, as after a
  rebase merge.

A trial merge runs no merge driver. A squash merge whose driver resolved a
conflict therefore leaves a branch that none of these tests finds merged.
Merged cleanup skips such a workspace. Completion cleanup removes it once
its merged PR contains HEAD, or once `shoal done --integrated` records its
work as integrated.

Merged commits count as kept. So do commits whose changes the branch the
workspace builds on has: its base workspace's branch, or else the local branch
it was created from. Those count for completion and idle cleanup, but are
neither merged nor enough to delete the branch.

### Which branches removal deletes

Every removal deletes a branch whose commits a remote-tracking branch or the
default branch all have, since deleting it loses nothing, and keeps any other.
It always keeps the default branch, and every branch while the default branch
cannot be resolved.

### Kept branches

Shoal remembers each branch a removal kept, at the commit removal left it on.
The cleanup sweep deletes a kept branch once a remote or the default branch has
all its commits, without notifying anyone.

A kept branch never expires, and the expiry of the removal's checkpoint
notifies no one of it. Its commits are nowhere else, and checkpoint expiry
prunes unreachable objects, so expiring the branch would lose that work for
good.

The sweep decides only from a default branch fetched in the last ten minutes,
and fetches it when the background sync has not. At most every ten minutes, it
asks every remote which branches it has. Only those answers count, never
remote-tracking refs, which a narrowed fetch mapping or a deleted remote branch
can leave stale.

Shoal forgets a kept branch that moved or went away, is the default branch, or
belongs to a workspace again. One that is checked out, or the start or target
of a rebase or bisect elsewhere, waits. Removal records name the branches kept
before Shoal remembered them.

`shoal cleanup` deletes the kept branches the user picks. It first checks that
each is still at the commit removal left it on and not checked out.

## Automatic cleanup

Automatic cleanup removes only clean, idle worktrees whose commits are all
kept, with no executions, directory users, leases or permits. It checks these
again immediately before deletion, without fetching. User requests and disk
pressure remove at once.

A space's `cleanup` section reports the first reason cleanup keeps a space, from the same checks
the sweep runs, so the two cannot disagree. A sweep finds directory users with
one scan of the processes' working directories, read from the kernel, which
every workspace it checks shares. Removal scans again.

### Grace period

Every unattended removal except one for disk space first waits
`[cleanup] grace_minutes`, because removal stops an agent the user may still
want to continue. The first attempt that passes removal's initial checks
persists an end time. Each sweep pass claims that time again while some rule
still removes the workspace. The pass ends the periods no attempt claimed, so
they restart instead of carrying over to a later eligibility.

### Idle cleanup

Idle cleanup removes a workspace once its HEAD, recorded activity and file
metadata stayed unchanged for the idle period. While the timer runs, each sweep
compares HEAD and activity and checks recorded state and directory users. It
inspects Git state and walks the tree only when the timer starts, when it
expires and after the removal hooks. A file's change time only moves forward
and cannot be set, so one walk at expiry finds every change made during the
period.

Idle cleanup counts a coordinator's running agent as use of the spaces below
it that are its work, as [spaces.md](spaces.md) describes. A space below a
space keeps it, as [A child's lifetime](spaces.md#a-childs-lifetime) says. A
request to clean up removes the deepest spaces first, so a parent whose
children all go in the same run goes too. An assigned issue keeps a workspace
from idle cleanup, but not from merged cleanup. Idle cleanup keeps saved agents
and stopped commands.

Idle cleanup keeps its timers in memory, so a daemon restart starts its timers
and grace periods over. Resuming them would need the snapshot from before the
restart to prove that nothing changed.

### Merged cleanup

Merged cleanup decides from the workspace's state instead of its assignment: a
merged branch, and nothing using the workspace for the idle period.
[Merged workspaces](../reference/removal.md#merged-workspaces) lists what keeps
one. A link, a watch or a recorded `done` does not.

A new branch can already match the default branch before the agent starts
work. If the agent waits on a blocker and the branch has no commits of its
own, cleanup keeps the workspace so the agent can resume.

Merged cleanup is on by default. An agent that crashed, was killed or was quit
leaves its merged workspace to no other rule: completion and PR cleanup wait for
`done`, and idle cleanup keeps a workspace with an assigned issue or a saved
agent. Its removal loses nothing: the checkpoint keeps uncommitted files and
`shoal restore` reopens the workspace.

Merged cleanup persists idle time, so restarts do not reset it. It walks a
worktree again only once the newest change its last walk saw is older than the
idle period, since change times only move forward.

It decides only from a default branch fetched in the last ten minutes, by the
background sync or by a sync it runs itself, so a failed fetch keeps the
workspace. It drops queued restores and keeps the agents in the removal's
record for a restore.

### Cleaning up by hand

`shoal cleanup` is the one command for what Shoal left behind: the candidates
of both rules, kept branches and shared caches. It offers the candidates
without their idle periods, and also where their rules are disabled. It lists
everything with nothing selected, since deleting a kept branch loses its
commits, and removes what the user picks. Naming a kind acts on that kind
alone. Scoped callers reset [outputs](repositories.md#resetting-outputs)
in spaces they control. Other cleanup requires their `admin` permission.

### Cleanup on a joined machine

The daemon sends an online request with the [original caller's
permissions](hub.md#vouching-for-callers). The destination plans output
resets or shared cache cleanup. It reads the state filesystem and those of
the selected resources. The plan names eligible resources by stable IDs
and paths. Cache estimates count allocated bytes of singly linked files.
Sharing extents can reduce the actual savings.

The client returns the plan on confirmation, as the
[cleanup spec](../../crates/shoal-daemon/specs/machineCleanup.qnt) models. The destination checks its
machine identity, access, selection and eligibility again. Only the
confirmed worktrees and output paths or cache directories can change.
A new execution can still block each action. The destination samples free
space again even after individual failures. A store failure never grants
permission to discard data. [Disk protection](protection.md#disk-protection)
continues to decide when work resumes.

## Failures

A failed cleanup keeps the workspace's ownership, work and leases, and reports
why. Cleanup decodes every record strictly. One writer builds each record
from a typed value, and a migration refuses a stored record that does not fit.
A record that still fails to decode is a store defect, so the sweep fails and
reports it instead of passing over the record. An approval request is the
exception: lists leave out one whose record does not decode, as
[a record that does not decode](permissions.md#a-record-that-does-not-decode)
says, and the sweep goes on without it.
A failed sweep step does not skip the others. Background loops restart after a
panic, and a failed daemon log write never stops them.

A step's failure in a workspace, including one that keeps the step from reading
the workspace's state, shows in that workspace's status. Other failures, and a
stalled loop, show in Shoal's `status` and the inbox. Each notifies once per
run of failed passes, about its workspace where it has one. The log records a
pass's failures only when they differ from the pass before.

## Lost worktrees

A moved worktree stays unresolved until restored. Any other ownership failure
is recoverable by explicit reclaim, which adopts the worktree's recorded path
again. A human requests it after checking the worktree. Reclaim re-marks a
linked worktree of the recorded repository, at the recorded path and on the
recorded branch, that no other workspace owns, then repairs it normally. It
never runs on its own, since [git.md](git.md) accepts only an ownership marker
as proof. Scoped callers request it only as their `admin` permission allows.

A deleted directory means the user removed the worktree. The cleanup sweep then
forgets the workspace through the shared removal path, releasing its leases and
keeping its branch, unless it has commands Shoal cannot verify stopped.
