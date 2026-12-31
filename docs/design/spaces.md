# Spaces

A space identifies **who** is doing the work. A worktree identifies **where**
the files live. Keep three relationships independent when changing
`shoal-spaces`.

| Question | Record | Why it matters |
| --- | --- | --- |
| Who coordinates this space? | Parent link | Moving a subtree changes scope and alert routing. |
| Which files may it use or keep? | Worktree access and hold | Several spaces can use one worktree. A space can keep several. |
| Which branch does this work build on? | Worktree base | Reparenting leaves the Git stack intact. |

The [command reference](../reference/workspaces.md) covers selection and
branches. See [children and copies](../reference/create.md) for launch options
and [cleanup](cleanup.md) for deletion and recovery.

## Numbers

Use IDs for durable references. Names can repeat. The hub allocates short
[space numbers](hub.md#space-numbers) across repositories and machines.
Removal frees the number, so restoring a space requires its ID. A removed
worktree reserves its own number while its restore record exists.

In messages and suggested commands, show the space number. Use the ID
only when the space has no number.

Space and worktree labels belong to their respective IDs. Carry both sets
through moves and restores. A child inherits neither set from its parent.

### Hidden spaces

Lists, pickers and the inbox use the stored `hidden` flag so they agree
even as task spaces change roles. The daemon hides space 0, the system
space and task spaces. A CI claim makes its task visible. Hiding a space
leaves its number reserved.
`shoal list --hidden` still checks read access.

## The tree of spaces

### Space 0

The user is the root and the final coordinator. Every other space has one
parent link, stored with the child. The parent can live on another machine,
so the link names it by ID. Space 0 can hold worktrees in any repository.

### The system space

Each machine puts its own work under a hidden, unnumbered child of space 0.
The fixed [system mode](permissions.md#the-machines-own-work) denies permissions
and approvals. Jobs and seed builds run with their space's token and cannot
start children, hooks or demos. Otherwise a PR could supply a command for
the daemon to run as the user. They [tell no
one](permissions.md#the-machines-own-work) either.

### Task spaces

A task space gives a queued seed build or CI job a number without giving it
an agent or ownership of the seed files. Record it before enqueueing. On
startup, discard task spaces that neither a queue entry nor a claim references.
Queued seed builds disappear on restart, but CI entries and claims survive.

A CI claim exposes the space and can turn it into a workspace under the same
ID. Releasing the claim before execution returns it to the queue without a
worktree. Jobs that need no checkout run in the task space. The task's end
frees its number. Ordinary cleanup must leave it alone.

### Where a new space goes

Use the caller's space unless it chooses a parent it controls. A repository
parent takes children only in that repository. A workspace must be ready.
Space 0 and [master sessions](chats.md#master-session) can coordinate across
repositories. Reopening an existing agent in place preserves its parent.

### Restoring a space

A restore checks a chosen parent as a [reparent](#reparenting) checks its
destination. The restore records the parent when it opens the space, so the
space starts under the chosen coordinator. Only a restore that uses the
recorded parent can fall back to space 0. [Permissions](permissions.md#scope)
covers who can choose a parent.

### Reparenting

Reject cycles and moves out of the system subtree. Check the child and both
parents for move or removal reservations. Otherwise a removal could miss a
child or delete one that just left.

Commit the parent link, journal entry, alerts and pending approval routing
work together. Notify the space's agent and its old and new coordinators
once each, excluding the caller. Permissions follow the new ancestry.
Open threads keep their parties until explicitly forwarded.

Reroute approvals after commit because the new ancestry and permissions
may require remote reads. Ask the hub which machines have descendants.
A cached tree can miss hidden or recently created spaces. When descendants
run elsewhere, wait for the hub to show the new parent before each machine
reroutes its own requests.

Keep the work until every affected machine answers. A buffered hub message
could expire while a machine is offline. Retry after restart and on a growing
delay capped at ten minutes. Reconnection alone does not wake the retry.
A later move replaces the work and resets the delay.

Until rerouting finishes, an earlier decider may still act. Leave requests
with deciders who remain ancestors. When writing a new route, recheck that
the request is pending and the new decider is still above the requester.

### An agent of its own

A space has an agent of its own while one runs, is recorded, waits in the agent
queue or is saved for `shoal resume`. An agent Shoal did not launch counts while
it reports its turn state. One rule decides this for every space, whatever its
kind. A stopped space thus keeps an agent of its own. A space whose agent was
discarded has none, until another starts there.

### Coordinators

The nearest ancestor with an agent coordinates a space. Space 0 always
qualifies. If a process acts in a space without its own agent, treat the
action as the coordinator's and report it one level higher. Send undeliverable
alerts to the user.

### A space's news

Log every event of a space's life in the space's own log: its creation,
setup, agent, blockers, marks, alerts, moves and removal. The log is the one
record that whoever follows the space reads, so an event that only an alert
reports would be lost to them. Tell the coordinator alone, since it answers
for the space.

A space that moves keeps its log on the machine it left. The machine it
arrives at logs the move, with the machine it came from, so its log there
doesn't begin without a reason.

News of the machine a space runs on is [no news of the
space](coordination.md#machine-news).

### Alerts in the spaces' writes

A change to the spaces records the alerts it causes in its own transaction,
so a failed write leaves no alert and a stop after the commit loses none.
An alert for a space's agent queues as the agent's message, with the wake
its kind or its writer chooses. One that goes up the tree routes through
`Alerting`, as coordination routes its own, by the agents that ran here as
the write began and the conversions the write reads. These alerts commit
with their change:

- a space's [blocked notice](progress.md#editing-space-blockers), and the
  agent's notice of blockers that moved or went, or that a coordinator or the
  space's issue dependencies changed;
- the end of a reader's access to a worktree that a removal or conversion
  takes;
- the notice that the user's prompt dropped a turn's alert mark;
- a [reparent](#reparenting)'s alerts;
- the [completion](cleanup.md)'s notice to the coordinator or the user.

A notice of an outside result follows that result, such as a final message
that failed to send.

### Activity of the spaces below

Route issue and PR updates to the nearest agent, starting with the space
itself. A stopped agent keeps its backlog. Discarding the agent passes
responsibility to its coordinator.

The child's agent handles comments, reviews and CI. Its coordinator still
needs to know when an assigned PR merges or closes unmerged. Space 0 gets
no notice because the user sees the result on the forge.

The first poll to observe the PR's end records the result and notification
in one transaction. Queue the message locally or write an event to the hub
outbox for a remote coordinator. Otherwise a crash could lose the notice
after the poll recorded the result, leaving later polls nothing to report.

### Approvals

Route a permission request to the nearest ancestor with an agent and that
permission at `direct`. Even `decide` cannot supply a missing permission.
For other requests, start with the coordinator. The requester's machine
records the decision. If it cannot verify a remote grant, the parent can
still deny or forward the request. Reroute outstanding decisions when a
chat stops or a decider disappears.

A request records the coordinator that acted for a requester without an
agent of its own when it was first routed, and every later walk skips that
party. The tree alone cannot tell it from a party the requester reaches
because its own agent stopped since. A decider that ends gives its pending
requests to space 0 in its own write, which records with each request the
party above the decider that the walk goes on from. The daemon passes them on
after commit, and again from its start, so a crash in between leaves none
with the user that a party above could decide. A request keeps that record
until it passes on. While the hub cannot answer for the parties above, as
before its link opens, a party on this machine that may decide the request
takes it at once. Otherwise the daemon retries with a growing delay, since
the walk would end at the user. A decider on another machine
that the hub no longer lists has no place in the tree to walk from, so its
requests walk up from the requester past it, as past a decider that leaves.

### A child's lifetime

Idle and merged cleanup wait for the last child to go, including remote
children. Explicit removal takes the subtree deepest first. A failed child
removal keeps the parent. [Completion cleanup](../reference/create.md#a-parents-completion)
can also take descendants, so move any child that must survive first.

### Subagents in a child

A [subagent](../reference/create.md#subagents-in-a-child) can use a child
worktree without a separate Shoal agent there. Idle cleanup counts the
coordinator's running agent as use of that child. Otherwise it could remove
the checkout during delegated work.

## Launches

### Settling a start

The daemon resolves a launch in stateless rounds. The client resubmits
the launch with its answers. Each round returns a refusal, the next open
choice or a settled request. This lets the hub forward each round without
pinning a session to a machine.

Resolve source spaces before repository and placement, since a copy or fork
can supply context. Use the destination's settings for the remaining choices.
If only the mode determines whether a repository is needed, ask for the mode
first. Validate again at execution because a selection can go stale.

### What the CLI keeps

The CLI supplies the directory, environment and terminal capabilities,
reads standard input once for `--prompt -` and asks for any choices the
daemon leaves open. The daemon decides placement and queues every agent.
For an attached launch, check the agent on the caller's search path.
A forwarded launch runs in the background on the destination machine.

When the caller hosts the agent, the CLI holds the queue entry while it
follows preparation, then claims it for launch subject to admission.
Otherwise the queue starts the agent in the background. The CLI can return
the space and queue entry immediately unless `--wait` asks it to follow
preparation. Interrupting the CLI cancels preparation. Losing the terminal
alone leaves it running.

### Warnings and failed starts

Send warnings to the coordinator even when the terminal is about to host
the agent. If the agent never starts, keep the failed launch for
`shoal resume`. It cannot be admitted automatically and does not block cleanup.

## Preparing a workspace

Record the workspace and its creation plan before touching Git. A caller can
already refer to the space by number while preparation waits. Until a worktree
exists, reject operations that need its files. A creation failure leaves
the plan for `shoal setup`, including when a restore already consumed its
removal record.

### Preparations that wait

Wait for blockers before resolving the base. A preceding task may create
the branch. A base space without a branch keeps preparation waiting, while
a removed base fails it. Recheck when dependencies change and on dispatcher
wakes so disk and remote changes can release a wait.

### Creation claims

An active worktree creation holds an exclusive `Creation` claim keyed by its
worktree ID, so a space can create several worktrees at once. Immediate
creation records the claim, workspace and worktree plan in one transaction.
A deferred plan has no claim until a transaction checks the plan and moves the workspace to `Preparing`. A competing attempt leaves
the active claim and plan intact. Adoption in place creates no worktree and
needs no creation claim.

The creator carries the claim through Git work, seeding, a copy's starting
checkpoint, recording success or failure and cleanup. It releases the Git
gate before seeding and never reacquires the gate while holding the claim.
An early error or cancellation releases the claim too. Startup releases an
earlier daemon run's claims through [claim recovery](daemon.md#claims);
the pending plan remains available for retry.

Setup waits for the claim, takes its Git gate, checks the claim again and
reads the workspace again. Manual removal waits for the claim and reads the
workspace again. Only a pending worktree needs the Git gate and a second
claim check: a deferred creator may start after the first check and release
the gate to seed. If the recheck finds a creator, drop the gate before
waiting and retry. The build that supplies the seed needs the same gate.
A created worktree has no creation left to start. Its
removal reserves the lifecycle before stopping executions, since a merge can
hold the Git gate until that stop.
Lifecycle reservations refuse an active creation in their write transaction.
Repository removal checks all worktrees under the Git gate. If it finds
a creation, it ends the worker's seed wait, gives up the repository gates
and resumes seed builds before waiting for that claim and retrying.
`Preparing` alone does not mean a creation is active: a blocked or interrupted
workspace without a claim remains removable.

### Recorded steps

Persist the next step before dispatching it. Creation, [setup](setup.md),
PR linking and the post-setup hook precede agent admission. A failed setup
leaves the launch waiting without consuming an agent slot.

The end of the post-setup step lets the waiting launch go. So a preparation
an agent waits for always takes that step, which runs no hook in a workspace
that skips setup, such as a reviewer's. On upgrade from 0.28.13, restore
the missing step in saved plans before resuming them. At startup, release
waits for skipped setups that already finished without reporting their end.

* Before queueing, treat cancellation as failure of the interrupted step.
  Once queueing begins the agent may already be running.
* On worker loss or restart, accept reports only from the replacement.
  Finish an already queued launch without starting a second agent.
  Otherwise respect a recorded cancellation or repeat the recorded step.
* An old worker can outlive its daemon. Refuse overlapping setup executions
  and serialize post-setup hooks with the lock in Git's admin directory.
  A hook may run again after interruption.

### Ending a lifecycle operation

Finish only the transient state the operation reserved. If another path
already reached the intended state or removed the workspace, there is
nothing left to write. Report any unexpected state. In particular, a late
setup result must leave a concurrent removal in control.

If a worker panics or its final transaction rolls back, fail the workspace
only while that operation still holds it. A reservation that never committed
cannot justify a failure. Queue the failure as the operation ends and retry
storage errors until it persists. Otherwise callers could wait forever for
an operation that no longer exists. An interrupted removal can then resume
with `shoal rm`.

A space's removal also holds a worktree that another space keeps, without
changing its files. Record the worktree's state with that hold. When the
removal ends early or the daemon restarts, return the worktree to that state
with the error it had, instead of failing it.

### Cut-short creations

Keep the creation plan and partial results until the store can record both
the base and Git admin directory. Git may have created files before Shoal
recorded the directory. On retry or removal, apply these checks.

1. For a pending creation with no recorded admin directory, look for one
   whose `gitdir` names the planned path. Never take a directory marked for
   another workspace. Without a match, treat the worktree as absent.
2. If Git still marks the add in progress, retry from scratch only when the
   directory contains just the `.git` link. Other files may be user work.
3. Checkpoint existing files before retrying a step that writes into the
   earlier checkout.

Only a completed creation has enough evidence to detect a move. If someone
moves a pending checkout, removal forgets the record and leaves the moved
files and branch intact.

## Issues and links

Require an open issue and record its canonical URL before setup or agent
launch. On reopen, follow the association first, then look for a local
branch with the derived name. Repeating an association is safe. Never
replace one silently or hide a conflict behind a branch suffix.

A [CI run](../reference/workspaces.md#ci-runs) on the default branch, a tag
or no branch identifies no working branch. Start a chat for that run.

## Stacks

Record a base separately from the parent. A base has two parts that change
together, in one transaction and one journal entry: the branch the
workspace's diff and reviews compare with, and the worktree it stacks on
while a workspace owns that branch. Keeping them apart let a merged base's
branch stay the comparison after the stack moved on, so reviews counted the
target's commits as the workspace's own.

When a base goes away, move dependents to its base worktree and the branch it
compared with. When all watched PRs merge and cover HEAD, update the stack
before cleanup and [retarget PRs](../reference/workspaces.md#stacked-workspaces).
The move compares with the branch the rebase command names, or with a
remaining base workspace's local branch. It also records the merged base's
HEAD: until the workspace rebases past it, its diff starts there, since a
squash or rebase merge leaves the base's commits outside the new branch, and
moving the comparison first would count them as the workspace's own. A
manual base change drops that floor. It applies only
while the workspace still builds on the merged base, so a retry or a manual
change made since keeps the newer choice. Leave rebases to the agents: a base
change writes records only. Shoal never infers a base from Git history, since
that would guess between branches the user chose apart.

## Adoption

Adoption takes ownership in place and skips setup. Refuse a managed worktree
or its marker. A repository chat cannot adopt because rollback of a failed
conversion could delete the user's existing files. Use [reclaim](cleanup.md#lost-worktrees)
to repair ownership at a recorded path.

## Workspaces at a commit

A detached checkout can inspect a fork or tag without disturbing a branch.
Count its starting commit as safe even if no remote retains it. Later commits
need protection on removal. Preserve detached HEAD on restore.

## Creation options

`--skip-setup` bypasses readiness steps and their corresponding teardown
hooks. The worktree can still be set up later.

`--disposable` belongs to the space. Preserve it across conversions and
package imports. Removing the space skips the unsaved work check and keeps
no checkpoint or removal record. Removal deletes the disposable workspace's
branch. A same-named branch on the destination may belong to someone else,
even if it matches the packaged HEAD. Reserve a fresh branch on restore or
import. Only a retry may reuse the branch it already created.

## Copies

A [copy](../reference/create.md#copies) gives the files a new worktree ID.
Keep a starting checkpoint so cleanup and refresh can distinguish inherited
changes from the copy's own work. Forking an agent session is independent.
Retrying a copy of an unmanaged linked worktree reads the source again and
fails if it disappeared.

## Refresh

Refuse to overwrite local work or change files under a running agent or
command. Fast-forward a branch and advance its recorded starting commit
when it still matched the old tip. Otherwise merged cleanup could mistake
upstream commits for local work. A copy without commits of its own can follow
a rebased source after checkpointing its previous HEAD. Refresh replaces
ignored files in the copy too.

## Conversion

Keep the space ID, tree, links and agent context when changing the working
directory, mode or agent tool. Persist the handoff so a restart can finish it.

### The agent moves after its turn

Wait for the requesting turn to finish before stopping the agent. If creation
fails, try once to undo the new worktree and restore the chat. A failed undo
leaves a failed workspace. Once a retry takes over, never run the old undo
against the retry's files. After creation, a setup failure waits for repair.

A conversion's record is its place in line. The request returns once the
transaction checked and recorded it, and later events carry it on: the
turn's end, a set up worktree, a failed setup or a stop. While it waits for
one it holds no claim, so [`shoal view`](../reference/chats.md#follow-a-conversion)
names the event instead of a request hanging on it. A worktree that needs no
setup is ready before its post-setup hook runs, so the agent also stays where
it is until the request recorded that preparation. Each conversion runs in
a task of its own, since one that waits for a worktree or a claim must not
hold back the others.

Replacing an agent claims the hand-over of that space alone. A repository's
removal or repair takes several spaces, so it claims all their hand-overs in
one step and reads the spaces again under the claim, since a child may have
started or a directory moved meanwhile. The holder passes the claim's
authority to the stops it makes. An authority covers the spaces its claim
names, so a stop of any other space cannot pass as covered.

A stop records that it holds the agent down before it waits for anything.
The conversion's launch checks that record in the transaction that queues or
admits the agent, together with the conversion and the execution it expects
to replace. A launch prepared before the stop is refused there, whichever
comes first. The stop then waits for a worktree the conversion makes, since
stopping half a creation would leave files no record names.

Capture the leaving session before removing its execution. Record the restart
in the handoff transaction and fork the session into the new directory.
A queued or running restore prevents a duplicate restart. An explicit stop
or failed post-setup hook leaves the agent stopped.

A mode change restarts the agent from a fork of its session, since its rules
are system text a running session cannot replace. It leaves the worktree
alone. A mode's `worktree` setting is about what a start opens, and removing
or making a worktree has commands of its own. It may raise
[no permission above the caller's](permissions.md#converting-to-another-mode).

A tool change records the previous session until the new tool reports its
first session. This supplies the continuation link between transcripts.
When a usage limit triggers a [profile switch](../reference/agents.md#switch-when-a-profile-runs-out),
a different harness uses this handoff. The same harness can resume the
existing session.

A directory change moves a space into a worktree it has access to, or into
its repository's checkout. While the space's agent runs, it records the move
and moves the space once that agent's turn ends. The agent restarts there
from a fork of its session in the same mode. A space whose agent is stopped
moves at once: its saved session forks into the new directory, and the agent
stays stopped, so nothing waits on the space. A space that lost its access
meanwhile stays where it was, and Shoal tells the user to resume its stopped
agent. The [conversion model](../../crates/shoal-spaces/specs/conversions.qnt)
checks that an agent never runs outside the directory its space works in.

A space moves only into a worktree that no other space works in, because
a worktree's removal moves only one worker out. #6543 lifts this limit.

The space record keeps the worktree or checkout the space left in its last
directory change, so the agent's `shoal cd -` moves it back there. A shell
keeps its own history of the worktrees its `shoal cd` entered and left,
which its `shoal cd -` follows instead.

## Worktree access

Each space has at most one grant per worktree. Read or write determines what
it may do. A hold determines whether the files must stay. A reviewer can
hold read access. A workspace normally holds write access to the worktree
where its agent runs and can hold others. Setup, refresh and checkpoint
restore require write access, except a [replica's](#replicas) setup. The Git admin directory's ownership marker
names the worktree ID.

### Changing access

`shoal worktree read` and `write` record a grant, or replace the space's
grant, with an optional hold reason. `shoal worktree release` ends it.
A worktree goes once no space works in it or holds it, so each decision
reads in its transaction whether another space keeps the worktree. A change
that drops the last hold is refused. The last holder's release runs the
removal for every space instead, which ends its hold only when the worktree
goes, so a failed removal leaves the hold. The space working in the
worktree keeps its hold and write access. Its release moves it into its
repository's checkout first, as a directory change, which ends the access
in the move's transaction when another space keeps the worktree. A last
keeper's hold stays until the move ends, and its release then removes the
worktree for every space. A stopped agent's space moves at once, from a
fork of its saved session, and its agent stays stopped. The [removal model](../../crates/shoal-spaces/specs/worktree_removals.qnt)
covers releases and changes interleaved with removals.

### Removing a worktree with a space

Plan across the entire subtree. Keep a worktree if a surviving space works
there or holds it. Stop the departing worker's processes and release its
resources even when the files stay. Its restore can rejoin that worktree
only if it still exists and no other worker took it.

Reserve a departing worktree as removing to block new grants. Recheck a
decision to keep it in the deletion transaction. A concurrent removal may
have taken the last other holder. Never replace a grant in a way that
silently drops its hold. See the [removal model](../../crates/shoal-spaces/specs/worktree_removals.qnt).

Keep the checkpoint with the removed worker. If the worker already left,
the first departing holder nearest the root references a separate worktree
removal record. Refuse machine moves that would strand shared or workerless
held worktrees. A move leaves a replica behind, which goes.

### Removing a worktree

Require read access and control of every holder. A holder outside the
caller's subtree, such as space 0, thus needs `control_any_space`. Refuse
deletion under a dependent stack and keep the branch.

* With a worker, convert it to a chat after its turn. Preserve a stop.
* Without a worker, reserve removal and check again that no restore has
  supplied a worker. Run teardown as a space with access. That space
  survives, so stop only processes tied to this directory or program.

Key the removal record by worktree ID because the space still exists.
After checkpointing and before Git deletion, save the checkpoint number,
branch, base, worker, accesses and holds. This applies even to a disposable
worker when only the worktree goes. If deletion fails and the directory
remains, discard the record to prevent a second checkout. If the directory
is gone, retain the record for retry.

### Restoring a removed worktree

Require control of a surviving accessor. Restore grants and holds to
surviving spaces. Refuse a plan without a worker or holder.

A former worker can return in its previous mode if it is still a chat and
its agent never ran. Otherwise a holder opens the worktree, and a worker
that still works in its checkout then moves back through a
[directory change](#the-agent-moves-after-its-turn) in its previous mode.
A running agent follows once its turn ends. A stopped agent's saved session
forks into the worktree at once, and the agent stays stopped. A failed move
leaves the worktree restored and warns.

Without a returning worker, prefer the caller if it held the worktree,
then the first surviving holder. Run setup as the space opening it.

Record the worktree and grants and consume the removal record atomically.
Before commit, the record protects the checkpoint for a retry. After commit,
retry failed creation from the live plan under the same ID and number.

## Readers

Grant read access to ready workspaces within the caller's
[read scope](permissions.md#reaching-any-space): on the same machine, or on
another through this machine's [replica](#replicas). A writer already
has access. A reader keeps its working directory and receives the new
directory through the agent tool at its next launch. The grant alone gives
no authority to change or retain the worktree.

If a worktree disappears between validation and grant, warn and continue
the launch. Losing a worktree ends access and alerts the spaces that had
it, on machines with a [replica](#replicas) too. Moving or
removing a reader ends its own read grants. Restoring the reader does
not recreate them.

## Replicas

A replica is one machine's copy of a worktree whose home is another
machine. It has the home's worktree ID and
[number](hub.md#worktree-numbers).
Its record names the home and the snapshot it was made from, and file sync
records the files it last took. The home
lists the machines with a replica, which [file sync](#file-sync) keeps
current.

A machine makes a replica when a space there gains access to a worktree
whose home is elsewhere: through `shoal worktree read` and `write`, through
`shoal cd` and `edit`, from a start with `--read` that runs on another machine,
or from a start with `--write` that another fact, such as `--machine` or
`--in`, sends away from the home. That machine
asks the home for it with the replicas it already has of the home's
worktrees. The home checks that the caller may give that access. `cd` and
`edit` ask for the widest access the caller may have. A caller that already
has the access to the machine's replica passes it on without the home, so an
offline home stops only the first. If the asking
machine has a replica, the home answers with the worktree ID and the new
space gets access to that replica. Otherwise the home takes a snapshot: its HEAD
with its uncommitted and untracked files, never its ignored ones. It
carries in a bundle what the origin's default branch lacks of that commit,
unpushed commits included. A machine without the repository registers it by
its origin URL, as [moves](moves.md) do. The replica starts detached at the
home's HEAD with the snapshot's files, which keep their carried ref while
the replica lasts, and runs the repository's setup. It records the home's
branch, which branch sync (#5266) checks out. A replica is its machine's
own copy, so any space with access sets it up. Each ask also tells the home
which of its replicas that machine has given up.

A home stays while a space holds it. A replica stays while any space on its
machine has access to it. The release or removal of the last one removes it
for every space. Its removal keeps no record to restore, since it never
opens without its home. The next space with access gets a new replica. So a
removal refuses a replica with work its home lacks until that work is
discarded there. Confirming a reader's removal does not confirm it, as the
confirmation shows only the reader's own work. A removal that deletes all
unsaved work takes it. The files it last took from its home are not its
own work, so a replica that still holds them goes.

When a worktree goes from its home, by a removal, conversion or move, the hub
tells each machine with a replica that it lost its home. The machine records
that, and its cleanup removes the replica as a removal for every space does,
which ends the accesses and alerts their spaces. A replica with work of its
own stays with its accesses. Its spaces hear once why, and cleanup removes the
replica when that work is gone. A space that works in one without such work
becomes a chat. Cleanup asks it only once, since each attempt stops its agent,
so after a failure the replica stays while a space works there.

## File sync

A worktree's home and its replicas keep the same files. Tracked and
untracked files sync, with their deletions, modes and symlinks, but never
ignored files or the build output and large files
[every snapshot](cleanup.md#what-a-checkpoint-holds) leaves out. A rename
syncs as the deletion of one file and the creation of another.

The home orders every change. Each replica syncs only with the home, over
the hub link. A round's request and answer cross it as delivered files, so
a round has no size limit beyond the files it carries. The home's own saves come first: at each round, it takes
what changed since its last scan as one change set. A file's version is the
sequence number of the change set that last wrote it. A replica's round
sends each file it saved with the version it was based on. The home applies
a change based on the file's current version, as one change set for the
round, and answers with the outcome of each change and every file the
replica lacks. A change based on a stale version loses. The home keeps its
own file, and the replica keeps its save aside under
`refs/shoal/kept/files/<worktree>/<n>` and takes the home's file. Each space
with access to the replica receives a `saves_kept_aside` alert that names
the files, up to ten, and the ref, from which
`git restore --source=<ref> -- <file>` restores one. A save that deleted a
file is missing from the ref, and deleting the file again restores it. The
ref lasts the repository's restore retention, as a checkpoint does. Each
copy keeps the tree its sync record names under
`refs/shoal/sync/<worktree>/`, so Git's pruning leaves it while the record
lasts. The home remembers the change it last applied of each file
from each replica, so a round resent after a lost answer finds its
changes applied.

Sync decides from a scan, but files change after it. So each write, on
either copy, reads the path on disk just before it replaces it, and goes
ahead only where the disk holds content sync may replace: what the copy
last recorded, what a replica sent or the content arriving. A save made
since the scan, or a file or directory of the copy's own in the way, stays.
At the home, a replica's change that fails this check loses, as a stale one
does. At a replica, the file is held back: the save stays, and the replica
asks for that file again in its next round, which sends the save. A save
kept aside whose path stays blocked, as by a directory where the file goes,
is kept and told once: the replica records it, and sends or keeps it again
only once its content changes. Its file stays held back, and since the
save is kept, the home's content may replace it once the path clears. The
outcome of a replica's own applied change is recorded without a write, so a
save made over it since stays and goes in the next round. A file that
leaves the scan, because the copy now ignores it or a snapshot leaves it
out, is not deleted on either copy.

Each copy watches its files, so a save starts a round once a burst of saves
settles. A change only to ignored files or build output starts none. The
home tells each replica when it has changes the replica lacks. A replica
also asks every 30 seconds, so one whose home was offline sends its saves
once the home is back. Until then it keeps working on its own files.

A replica that no space on its machine writes is read-only. It takes the
home's changes, and keeps any save made in it aside as a lost change.

A replica made before its copies synced names no version of the home's
files, so none of its saves can be ordered. Its first round keeps each of
them aside as a lost change, and the home answers with every file it holds,
which the replica takes, deleting those the home lacks.

`Spaces::await_saved` waits until the saves on this machine's copy before
the call are at another copy. The source runs a round, so the home orders
its saves, and takes the home's sequence number then as the target. The
destination acknowledges once it took every change up to the target and
names the files it held back from them, since its own saves of them have
not reached the home. Later saves raise only later targets, so they never
extend a wait. The wait reports the saves that lost to the home's, even
when a round already running sent them. Both steps retry while a copy
cannot reach the home.

[worktree_sync.qnt](../../crates/shoal-spaces/specs/worktree_sync.qnt)
models the rounds, acknowledgments, lost answers, an offline home and saves
made between a scan and a write. It checks that no content is replaced
without being applied or kept, that a lone writer never has a save kept
aside, that a kept save was never applied, that a read-only replica writes
nothing, that the copies converge once quiet and that a finished wait
reports what its destination took. Its traces replay
against `worktree_sync::decide`.

## The crate's boundary

`shoal-spaces` owns space records, the tree, worktree access, lifecycle and
recovery. The daemon dispatches requests, checks targets and orders cleanup
across subsystems. Use [interfaces](daemon.md#interfaces) to include another
subsystem's records in a space transaction.
