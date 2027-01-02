# Moves

A move transfers a space's identity. The source stops its agents so two
workspaces cannot push the same branch and two sessions of one space cannot
continue independently under one ID. A [copy](#copies) gets a new ID. See
[Moving spaces](../reference/move.md) for commands and recovery steps.

## A removal there, a restore here

Package the removal record and session files so the destination can use
the normal restore path. Keep a recovery record when delivery fails.
The point at which the source can finish removal depends on the evidence
available to it.

| Destination | Evidence | Uncertain outcome |
| --- | --- | --- |
| File or stream | Package written | A reader may already have imported it |
| SSH | Remote import succeeded | Keep agents stopped until the user checks |
| Joined machine | Hub accepted the destination's claim | Settle the move ticket with the hub |

Record parent IDs so a tree survives renumbering. Validate an explicit
[parent](spaces.md#restoring-a-space) against the destination repository
before recording anything. Persist the choice for retries. Otherwise
keep the top space's parent if available and fall back to space 0.
Children keep their links within the package.

An already removed space travels from its record. Between joined machines
the source gives up verified completion only after the destination claims
the record. Restoring clears that evidence.

## What a package carries

Each packaged space carries the last sequence number its machine issued for
[hub notices](hub.md#pending-daemon-notices) and the space's latest completion
or undo with its original sequence number. On import the new owner
continues above both that number and its own last number. This orders
thread changes even when a notice from the old owner is still in transit.
When the space awaits confirmation of an offline restore, the package also
carries the identities of its deferred thread changes. The importer reserves
their order with the hub before issuing later changes. Only the source
submits those deferred changes.
A copy gets new space IDs and needs no such ordering.

### Attached files

The package takes the space's attached files with their contents, and the files
other spaces attached to posts of its [threads](#threads). Those become the
moved space's, since their owner stays where it is.

A record's ID counts on one machine only, so the importer gives each file a new
one and points the posts at it. The file's place below the attachments
directory is the same on every machine. So a file that returns to a machine
that still has it finds its old record, and the alerts and threads there keep
naming it. Files left here by an earlier stay that the package lacks stay
attached too. They may have been deleted elsewhere, but one never packed would
otherwise be lost.

The importer records the files in the transaction that records the removal
record, with the same expiry. The normal restore then gives them to the space.
An import that fails first deletes only the copies it made.

An unreadable file of the space refuses the move before any agent stops, since
nothing would bring the file later. Another space's file only warns, because
the user may not control that space. So does any file of a removed space and of
a [package on the hub](hub.md#packages-on-the-hub), which must not go missing
over one file. From the move's record until the space ends here, a request that
adds or deletes one of its files is refused with `move_in_progress`.

The source keeps its copies as those of a removed space. The removal record
moves, so the hub sends a request for a removed space's files to the machine
that has the record.

### Threads

The machine that runs a space numbers and stores the threads numbered in it,
and the hub routes a request for one by its space. So those threads travel in
the package, open or resolved, and keep their numbers. A space's items
otherwise stay where they were made. The threads of other spaces that the space
took part in stay, with the space as a party on another machine.

The importer records the threads as those of a removed space, without a number,
in the transaction that records the space's removal record. The restore numbers
them as it numbers threads that outlived a removal here, and reopens those that
the space's own removal closed, as in the package of a removed space. As where
the space stays, a thread stays closed while another party is removed, which
the package tells of when that happened on the source. A thread that another
party's removal closed before packing arrives closed, since no removal here
closed it. They replace any threads of the space that an earlier stay left on
this machine. Thread numbers come from the space's item sequence, which counts
the arrived threads, so a new thread or approval never takes one of their
numbers.

The package carries what belongs to the thread: its posts with their files and
the code they point at, its holders and its holds. It leaves out what belongs
to other spaces or to this machine:

- Links and the numbers other spaces gave the thread. They are records of
  those spaces, which stay. Those spaces reach the thread by the moved
  space's number.
- Edits, which belong to worktrees on this machine.
- Alerts, which record delivery on this machine. The agent reads the thread
  where it arrives.
- The review a finding came from and a settlement proposed for the finding,
  since reviews stay. The finding stays open, and a new settlement starts
  over.
- The comments of a review not yet sent, which go with that review.

The source closes none of the threads. Once the removal ends the space here,
it deletes the threads numbered in it, without a closing post. It gives up
the numbers the space gave other threads, and keeps the space's holds as
another machine's. From the move's record until the space ends here, a
request that changes one of its threads, such as a post, a resolution, a
settlement or a forward, or that opens a thread in the space, is refused with
`move_in_progress`, since the package would lose the change.

The completion, removal, undo and restore of another party still reach the
threads. They close and reopen threads by
[hub notice](hub.md#pending-daemon-notices), which reaches each machine in
order, each at its own pace. The source applies a notice it takes after packing
only to its own copy, and the destination may take one before the threads
arrive or before the restore numbers them. Each machine keeps the last number
of each kind of change of a party, which tells where the party stands. The
package carries, for each other party of the threads, the last number the
source had taken and the state that left. When the restore here knows a later
number and a different state, it brings the threads to that state: open while
the party works, else closed for whichever of its completion and removal came
first, with Shoal's closing post. Changes this machine made to the party that
the hub has yet to order, as while it is out of reach, follow what either
machine heard, since the hub orders them last. A thread something else resolved
stays. A reopening drops Shoal's posts since the closing, as it does where a
thread stays, so the threads end with the posts they would have had there. The
`carried_threads` spec of shoal-hub checks that.

A thread follows its party's state that way only if it opened while the party
worked. One opened to a party that had already finished may end otherwise
than the notices, applied one by one, would have left it. While the destination
has heard less of a party than the source had, a notice it then takes may
close a carried thread until the next one reopens it. Between machines that
share no hub, no notice reaches the threads after the move, and a change the
source made after packing is lost. The removal of a disposable space in which
no agent started tells no machine
([#6845](https://git.henriknordvik.com/HN05/shoal/issues/6845)).

A copy carries no threads or attached files, since it is new work under an ID of
its own.

### The spaces below

Package descendants in parent order so each parent exists when its
children open. File and SSH exports reparent children left behind and
preserve any branch they build on.

Joined machines can keep parent links across a move because the hub
routes events by ID. Detach children left behind during removal so they
survive it. Record which links to restore so a restart can finish the
job.

### A workspace

The export writes the workspace's removal record and a Git bundle of its
checkpoint. It checks the destination before anything ends. The import
records both as a removal in the matching repository, the ref before the
records, then runs the normal restore.

The bundle leaves out the commits of the default remote's default branch. That
branch only advances, so the importer fetches it when it lacks the commit the
bundle builds on.

Match repositories by origin. A user import or a move between joined
machines can clone a missing repository. A [scoped import](../reference/move.md#who-moves-spaces)
can use only the caller's own repository and cannot clone.

### The format

A package names the Shoal version that wrote it. Another version refuses it,
since the shapes it holds change freely between versions.

## Copies

A copy leaves the space running. It keeps one workspace per branch by
becoming new work under an ID of its own.

A workspace's copy is one of its checkpoints. The import opens it as a new
workspace on a branch of its own. It links the original's issues, but not its
PRs or CI runs, which belong to the original's branch.

Every copied agent starts from a fork of its session under a new ID. So the
original conversation never changes, even on the same machine.

A copy of an earlier checkpoint carries sessions newer than its files. The
export, the import and the forked agents are each told so.

## The move operation

The caller chooses the destination for an explicit move. A daemon
[operation](daemon.md#operations) owns the transfer so
closing the terminal does not abandon stopped agents. The daemon checks
the batch, saves sessions, packs the spaces and finishes removal when
[delivery](#delivery) commits.

### Consent

The worker checks every space before any ends. Ending spaces besides the one
named, or releasing holds, needs the user. The worker then ends nothing and
asks. The command, or an app, starts the move again with consent to what the
question listed.

### Several spaces

Exporting every workspace of a repository checks each one before it removes
any. So one workspace that cannot leave refuses the set, and all stay. A
failure once removals begin leaves the exported spaces moved and the rest in
place, each reported.

Copying several spaces needs no such check, since a copy removes nothing. A
space that cannot be copied is reported, and the rest are copied.

### A move of the caller's own space

A move that would stop the agent that asked for it waits for that agent's turn
to end, as a conversion does. Stopping the agent mid-turn would cut off the
command that asked. The daemon records the move as waiting, so a restart keeps
it, and starts it once the turn ends. When the space stays here, its agent
hears why.

### Agents during a move

Block registration and queue admission for every included space while
the move record exists. Keep pending launches so a definite failure can
restore them locally. A copy leaves launches with the original.

A packaged launch keeps priority, forge blockers and blocking space IDs.
Moves can cross networks, so a launch waiting on a space arrives failed
for `shoal resume` to check. A [hand-over](hub.md#hand-over) stays in the
network and can restore that wait automatically. Only the original
queue can follow an entry without a space ID.

A local launch waiting on work that moves could mistake departure for
completion. Check for these waits before stopping agents, again after
waiting for the caller's turn and in the transaction recording the move.
Then reject new waits until the move ends. Copies leave the dependency
intact.

### Attaches during a move

Both existing and new attaches wait while the move holds back local
restore. Follow the space by ID if the hub lists a new owner. If the
source queues a restore after failure, an attach can start it immediately.
Allow time for a new owner to report before giving the user the command
to run on the destination.

### Recovery

Persist each transition before its external effect. A lost reply can hide
a successful import. Use the move record under the daemon run’s exclusive
claim to decide which steps can safely run again.

#### The source

Record the destination's permanent identity, a fresh ticket and the spaces
involved before stopping agents. Save stopped work and checkpoints as
packing advances. From packing onward block label edits to spaces and
worktrees because the package would lose later edits.

| Recorded state | Recovery |
| --- | --- |
| `waiting` | Wait for the requesting agent's turn to end. |
| `packing` | Pack again. If a reader holds the package, wait for it or keep the space here on expiry. |
| `delivering` | For a joined destination, settle with the hub. After uncertain SSH or stream delivery, leave agents stopped. |
| `settling` | Keep agents stopped and ask the hub again. |
| `delivered` | Finish local removal. |

Take the daemon run's exclusive [claim](daemon.md#claims) before reading
the step. Check the worker order and ticket under that claim, including
when a reader takes or returns a held package. Startup releases earlier
runs' claims. A surviving worker or delayed reader must never act on a
later move of the same space.

#### The destination

Record the imported removal record and pending ticket together before
claiming the space. Exclude competing moves and restores during the call.
Discard the imported record on refusal. After acceptance keep it even
if setup fails. If the answer is lost, retain both records so restore
repeats the claim with the same ticket before opening the space.

#### The hub

Settle each space separately, even when several share a ticket.
Check the recorded outcome, claims and owners. A space
reported as moved away no longer belongs to that machine. If the
destination has yet to claim it, fence the ticket before releasing the
source. Otherwise a delayed import could succeed after local recovery.
The hub keeps outcomes for 30 days. Repeating a claimed ticket succeeds
and a fenced ticket always fails while retained.

#### The spec

[moves.qnt](../../crates/shoal-spaces/specs/moves.qnt) checks all three
parties across lost replies, restarts and competing restores. The agent
must never run on both machines. The space must remain recoverable and
neither side may commit the transfer before the claim.

## Delivery

### To a file

The daemon writes a file on the caller's machine. For standard output
or a remote source, hold the package for its reader until it reports the
result. Writing a stream proves nothing about a downstream import.

### Over SSH

Check remote Shoal before stopping work. Batch SSH streams the package
to the ordinary import command. A definite refusal before recording the
space lets the source queue restores. A disconnect can hide a successful
import. Check the worktree again after removal hooks even on success,
since those hooks can change files after export.

### To a joined machine

Wait until the hub lists the parent or abort and restore locally. A
recently created parent could otherwise disappear on import. The hub
streams the package to the destination, which follows the
[ticket protocol](#recovery) to [claim ownership](hub.md#one-machine-per-space).

Queue the move alert before agent restoration so the first prompt names
the source. Only the initial import knows that source. Copies and later
restores get no such alert.

#### Removed spaces

A removed space's record moves through the same delivery and claim. It goes in
one daemon request, since no agent runs and nothing ends here. The
destination's daemon records the space as removed without opening it.

The source records, on each record the package holds, that it goes before the
package leaves, and that it settles when the destination cannot say whether
it claimed it. It forgets the record once the claim stands, or once the hub
says it does. A record the destination did not claim stays here. A source that
stops before it learns keeps the record, still settling. A restore of a record
that settles asks the hub first, and opens it only once the hub says the space
stayed here. So does another move of the record, before it starts. The source
forgets a record only while the move the hub settled still moves it, so a
record a later move brought back here stays.

## The import

Validate the entire package before recording any space. Record all spaces,
open the root and let the caller open descendants in parent order. Use
the destination directory when resuming an agent because its stored
session can still refer to paths on the source.

### Spaces without a worktree

Launch a space without a worktree in its mode under a free name in the
repository checkout or `root_dir`. [Reader access](spaces.md#readers) stays on
the source.

## Sessions

Agent conversations are the agent tools' private files, which Shoal never
reads or changes. The daemon reports the sessions a space's agents reported.
The client finds each session's files by ID where its tool keeps them, under
the client's environment or one the repository's agents ran with. An agent
served over ACP keeps them in its space's directory of Shoal's state, which the
lookup for that space alone reads.

The export copies each reported session's files unread, each with the space
whose agent reported it, since ACP agents in two spaces can report one session
ID. The import puts them at the same path under the importing agent's session
directory, which for an ACP agent is the directory of the space that opens
there. It replaces a file
there only with one that continues it, as a session that went away and came
back does. A development build leaves placing them to the installed Shoal.

A session whose files cannot be read is left out with a warning, and its agent
starts over. A space whose agent reported no session moves with a warning,
whatever its kind. Its agent starts as a new one there, told the space moved.

### Placing the files

A workspace's configuration may define its agents. So a workspace's session
files go in place only once the restore that opens it reads that
configuration. The daemon keeps them with the removal record until then. It
deletes them once the client has placed them. Files the client could not place
stay, listed for the workspace's next removal record.

### Session IDs

The export records the agents' sessions with the exporting machine's ID when
it has one. An import keeps the session IDs on that machine, where the
package carried the session's files, or when told to keep sessions. The agents
resume those sessions from any directory. The import drops another machine's
terminal places and waiting wrappers.

Resuming skips the launch's trust setup. So every reopen trusts the
workspace's path for the agents that resume there.

Otherwise the moved recovery records drop their session, place and wrapper.
`shoal resume` then starts each agent through the fresh-agent launch, with its
trust setup and guidance, told the space moved.

## Who moves spaces

A move of another joined machine's space goes through the hub to that machine.
That machine runs it as it runs its own. A space that another machine runs goes
there even when this machine keeps a removal record with the same ID, as it
does after retiring its copy of a space taken over while it was offline.

A move to a joined machine stays within the hub, so it takes no permission
key. A space's agent moves every space its scope reaches there, from any
machine, as it renames or converts them. A copy of its own space is the
exception: the copy opens beside the space, where a scoped caller creates
nothing. So that copy takes the `admin` permission.

A scoped caller's move of another machine's space, to a file or a joined
machine, has its scope checked on that machine, as for a space of its own.
The caller's machine, which has neither the space nor its removal record,
checks nothing first.
[Who moves spaces](../reference/move.md#who-moves-spaces) gives the
permissions each destination takes.

`ssh` reaches outside the hub's trust. So only the user moves another
machine's space over SSH.
