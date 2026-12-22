# Moves

This file covers moving spaces to another machine, or through a file, as
packages. [Moving spaces](../reference/move.md) says what `shoal move` and
`shoal restore --from` do; this file gives the reasons.

## A removal there, a restore here

A move ends a space on one machine and continues it on another. The package
holds the space's removal record, its agents' sessions and the sessions'
files. The import records the space as removed, then restores it as
`shoal restore` does. So importing is a form of `shoal restore`, which
`--from` names.

The restore keeps the space's ID. By default it opens the space below its
recorded parent when the importing machine or its hub knows that parent.

When the caller [chooses a parent](spaces.md#restoring-a-space), the import
checks that parent against the destination repository before recording any
space. It records the chosen parent for the package's top space so a retry
keeps that choice. The other spaces keep their links within the package.

A package names each space's parent by ID, as it was when the space left.
Space IDs are unique across Shoal networks, and space 0 has one ID
everywhere, so the spaces below the top space find their parents in the
package. When the recorded parent is unknown on another network or while
the hub is offline, the default import opens the top space below space 0.

Workspaces and chats move through one path. Export, copy, move and restore
differ by kind only in a workspace's worktree step: its checkpoint and its
branch.

### Why a move ends the space

A move ends the space where it was, rather than copying it. That keeps one
workspace per branch, so two agents never push the branch or watch its PRs.
The source keeps the removal record, so the space stays restorable there when
the transfer fails.

Moving a chat ends it too, stopping its agent. A session that kept growing here
would fork from the one that continues there.

A space already removed exports from its removal record, a chat's as a
workspace's. The record stays, so the space stays restorable here.
A move between joined machines carries verified completion with the record.
Once the destination claims the record, the source forgets its completion.
Restoring the space on the destination clears that evidence.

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

### The spaces below

Removing a space takes the spaces below it, whatever their kind. So its
package carries them. One walk down the parent links gives them parents
first.
Each then opens below its parent again.

`--no-recursive` leaves the spaces below here instead, so they keep running as
they were. With `-o` or `--ssh`, each moves up one level through the tree's
parent link. The removal keeps the branch a staying workspace builds on.

`--machine` leaves the spaces below by default. The moved space keeps its ID on
the other machine, so the hub routes their events there. They need no new
parent. The removal here would take them along, so they are detached while it
runs. Its record holds them until they are linked again. A daemon restart
during the removal finishes linking them.

### A workspace

The export writes the workspace's removal record and a Git bundle of its
checkpoint. It checks the destination before anything ends. The import
records both as a removal in the matching repository, the ref before the
records, then runs the normal restore.

The bundle leaves out the commits of the default remote's default branch. That
branch only advances, so the importer fetches it when it lacks the commit the
bundle builds on.

An import finds the repository by its origin. It registers an origin no
registered repository has as a clone, as `shoal start --machine` does. So a
package needs nothing set up before it arrives.

### The format

A package names the Shoal version that wrote it. Another version refuses it,
since the shapes it holds change freely between versions.

## Copies

A copy leaves the space running. It keeps one workspace per branch by
becoming new work under an ID of its own.

A workspace's copy is one of its checkpoints. The import opens it as a new
workspace on a branch of its own. It links the original's issues, but not its
PRs or CI runs, which belong to the original's branch.

Every copied agent, a chat's included, starts from a fork of its session under
a new ID. So the original conversation never changes, even on the same
machine.

A copy of an earlier checkpoint carries sessions newer than its files. The
export, the import and the forked agents are each told so.

## One command for every destination

`shoal move` is one command whose destination is a flag: `-o`, `--ssh` or
`--machine`. The space selection, `--keep`, `--checkpoint` and `--recursive`
mean the same for every destination. A new destination is one more flag.

Each destination sets whether the spaces below go by default. Every
destination accepts both `--recursive` and `--no-recursive`.

Without a destination, a terminal asks for one. A joined machine comes first
while another one is online, since the hub needs nothing set up between the
machines. Without a terminal, the move is refused. So an archive reaches
standard output only through `-o -`.

A move always names its machine. A placement policy chooses where a new space
starts, never a move's destination. Deciding when and where to move work
belongs to a caller outside the core.

## The move operation

A move runs in the daemon as an operation the command follows, as creation,
`pr open` and merge do. So a move finishes even after the terminal that
started it closes. Every destination takes this one path, and only the
delivery differs.

The move's worker checks the spaces as a batch does. For each space, the
daemon stops its agents, saving their sessions, and writes the package. The
worker delivers the package. The daemon ends the spaces here once their
destination has it.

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

The record names every space the move takes: its own and those it carries.
While it stands, no agent of those spaces starts here. The agent queue keeps
their waiting entries, held back by the move, and an agent's registration is
refused. The move's stop
leaves their queued launches in the queue, so a move that fails starts them
here as before. The package carries the launch of each space's agent that
had yet to start, as a [removal record](../reference/removal.md#removal-records)
keeps it, and the destination's restore keeps it as the record says. A copy
carries none, since the original still starts it.

The launch keeps its priority, forge blockers and blocking space IDs.
A move can leave the network, so a launch waiting on a space stays failed
for `shoal resume`. A [hand-over](hub.md#hand-over) stays on the same network
and resumes that wait automatically. Only the original queue can follow a
queue entry that has no space ID.

A launch that stays here and waits for a space a move takes, or for the
agent queued there, would see its wait clear as if the space were removed.
A move other than a copy refuses that before anything stops, naming each
wait, since a queue cannot yet wait for a space on another machine
([#4344](https://git.henriknordvik.com/HN05/shoal/issues/4344)). A move that
waits for its caller's turn to end checks again when it starts, and a
refusal then reaches the caller's agent. The move checks again in the write
that records the spaces it takes, after which the queue refuses a new wait
for them, so no wait queued meanwhile slips through.

### Attaches during a move

A move stops the agents of the spaces it takes, which ends the sessions an
attach shows. The attach asks the daemon what takes the agent elsewhere, as
after a conversion. A new attach to a space a move takes asks the same before
it wakes the agent, and waits the same way. While a move record takes the space, the attach waits
without starting the agent's restore, which the queue holds back. Once the
hub lists the space on another machine, the attach follows it there through
the hub, as an attach to another machine's session does. A move that fails
leaves the space here with its agents' restores queued. An attach that saw
the move starts one of them at once. The hub lists a space only once its
machine reports it, so an attach that finds the space neither here nor at the
hub waits briefly before it ends with the command to run where the space went.

### Recovery

Each side of a move records its part as one state, before the effect that its
step starts on another machine. A failure then leaves each side in a state
that says what may have happened, and the daemon finishes the move from there
instead of guessing. [The spec](#the-spec) models the three sides together.

#### The source

The daemon records each space's move as an operation of the spaces'
operations kind before any agent stops. Its record holds the destination,
the move's ticket and the stopped work the spaces saved, and once the package
is written, its checkpoints. A record of its own names each space the move
takes, and goes with the move. Other records name the spaces below that a
move to a joined machine leaves here to link again. Its state is one of:

- `waiting`: the move waits for the turn of the agent that asked for it, and
  nothing has stopped.
- `packing`: the agents stop and the package is written. Nothing has left
  this machine.
- `delivering`: the package goes to its destination, which may import it.
- `settling`: whether a joined machine claimed the space is unknown until the
  hub settles the move.
- `delivered`: the destination has the package, so the spaces end here.

From packing until the move ends, the source refuses label edits on each
space the move takes and on its worktree. An edit after packing would
disappear when the source removes the space and the destination restores
the earlier labels.

The move ends from any state. Its spaces end here, or stay here with their
agents' restores queued, or, when the destination may have them, stay with
their agents stopped.

A [claim](daemon.md#claims) of the daemon run carries out each step. The
daemon checks the exclusive claim against the spaces in the worker's
order. In the same write it records the claim on existing moves and the
worker ID on a move that waited for a turn. A worker that starts after a
turn or finishes an interrupted move requires a matching order. A failed
start leaves any replacement order in place. The daemon holds the claim
until the worker and each step it asked for end. A read of a package Shoal
holds for its reader, and the end that the command or machine that read it
asks for, each wait for and run under a claim the daemon takes for the
step. Startup releases the claims of earlier runs,
and the daemon finishes each move that no claim carries from its state, in a
worker of its own. It takes the move's claim before it reads that state:

- A waiting move starts once the agent's turn ended.
- A move that packs packs again. One whose package waits for the joined
  machine or the command that reads it waits as long as Shoal holds the
  package for that reader, then stays here.
- A move that delivers over SSH, or to what read its package, leaves the
  agents stopped on both machines, since the import may have happened, as a
  dropped connection does.
- A move that delivers to a joined machine, or settles, asks the hub.
- A delivered move ends the spaces here.

A worker that outlives a daemon restart carries no claim of the new run, so
the daemon finishes its move as any other, and refuses each step the old
worker asks for. Each step names its move's ticket, which the worker chose
when it recorded the move. So does a reader's read of a held package, and
its giving the move back. Each checks the ticket again once it holds the
move's claim. So a step that waited, or that the old worker still asks for,
finds its own move where the new run left it, and never acts on a later move
of the space.

#### The destination

The destination records, with the space's removal record, that its import
claims the space with the move's ticket, before it claims it at the hub. It
holds the record's claim until the hub answers, so no restore or move of the
record runs meanwhile. The operation ends once the claim stands, and goes with
the record when the hub refuses it. When the claim's answer never came, both stay. A restore of the
record then claims the space again with the ticket first, so the hub's answer
says what the first claim did.

#### The hub

The hub records each ticket's outcome as an operation of its own: claimed,
once the destination claimed the space with it, or fenced, once the source
settled the move before any such claim. A claim repeated with a claimed ticket
stands, and a claim with a fenced one is refused. A settle reads the ticket's
outcome before it fences it. The hub keeps each outcome for 30 days, far
longer than an import takes.

#### The spec

`crates/shoal-spaces/specs/moves.qnt` models one move of a space between
joined machines: the three sides' states, the claims that carry the source's
steps, a lost answer, a restart and a restore on either side. Its invariants
say that the space's agent never runs on both machines, that the space is
never lost, and that neither side ends or opens it before the hub records
the destination's claim. A scenario covers each failure a review found in
the moves before their states were recorded. The spaces spec imports the
move's states and decisions from it.

## Delivery

### To a file

`-o <file>` has the daemon write the package. `-o -` hands the package to the
command instead. Shoal holds the package for the command as for a joined
machine that reads it, and the command ends the spaces once it has copied it.

`-o` writes where the command runs. When another joined machine has the space,
or keeps its removal record, that machine only packs it. It holds the package
for the command's machine to read through the hub.

Export and import move work through any byte stream. The user runs both
halves and chooses their order.

### Over SSH

`--ssh` pipes the package into `shoal --json restore --from -` over `ssh`. So
the other side stays a plain command. `ssh` runs in batch mode, so the host
must take a key that works without a prompt, as Git's fetches need.

The move first checks that Shoal answers there. It ends a space here only once
the import there succeeded, since a chat keeps no record once it ends:

- When the import failed before it recorded anything, the agents' restores are
  queued here, and no file is kept.
- When the import may have recorded the space, the agents stay stopped here. So
  the space's agents never run on both machines.

A space can fail to end here after its import, such as a workspace that changed
since its export. Shoal checks again once the space's removal hooks have run.
The space then stays, existing on both machines, rather than losing the newer
work.

### To a joined machine

`--machine` streams the package to the other machine's daemon, over a duplex
stream of the hub's links. That daemon pipes it into
`shoal internal import-moved`, the same restore path. So that side too is a
plain command.

The destination's claim of the space at the hub commits the move. The
destination records the space as removed, then claims it. A refused claim
forgets the record. Once the claim stands, the record stays there for
`shoal restore` whatever fails after it. [One machine per
space](hub.md#one-machine-per-space) says how the hub keeps that claim.

The daemon queues a `space_moved` alert for each space the move's import
claimed as the space opens, before the import queues its agent's restore. The
restore's command resolves with the alert waiting, so the agent's first prompt
says where the space moved. The daemon keeps the move's source machine only
while the import runs, so a space that `shoal restore` opens later is not
told. A copy's agents are not told, since the originals run on.

The source sends the package only once the hub lists the space's parent, as a
start there waits for it. The destination drops a parent it finds neither
there nor at the hub, so a parent created just before would otherwise be lost.
When the hub does not list the parent in time, the space stays here, its
agents restored.

The daemon resolves the machine a move names to its ID when it takes the
move, and records that ID. Each later step, delivering and settling alike,
goes to that machine, though another one come to have its name.

Each recorded move holds a ticket, which its destination's claims carry. A
source may fail to learn whether the destination claimed the space. It then
records the move as settling and asks the hub to settle it. The hub answers
from the ticket's outcome, or else from its claims and owners. An owner that
last reported the space moved away has it no longer. When the destination
has not claimed the space, the hub fences the ticket and refuses its later
claims. So an import still running there cannot take the space
after its source restored it.

While the hub cannot be asked, the source keeps the agents stopped and asks
again instead of guessing. So the agents never run on both machines.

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

The daemon reads a package itself, from a file or from the bytes a client
streams on its connection. It checks the package whole before it records
anything. So every import takes one path, whether a terminal, another daemon
or the hub delivers it.

The daemon records every space the package carries along with the package's
own space, and opens its own. The caller opens the rest in order, each after
the space above it.

An import resumes the agents of every space it opens, a chat's as a
workspace's, unless `--no-resume` leaves them stopped. It does so over SSH as
from a file, so a move behaves the same whatever carries it.

The built-in Codex resume commands pass `--cd .` so Codex uses the directory
where Shoal starts it. The session may still name a directory on the source
machine.

### Chats

The import starts a chat through the chat launch, in its mode, with the
agent's resume arguments. The chat opens in the repository's checkout, or in
the importing machine's `root_dir` without a repository. It reads no worktree
there, as [Readers](spaces.md#readers) says.

The chat takes a free name, since its own may be taken there. It starts in the
background when no terminal attends the import, as queued agents start.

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
