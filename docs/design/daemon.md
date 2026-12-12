# Daemon

This file covers the daemon process, held in `shoal-daemon`,
`shoal-daemon-base` and `shoal-store`: its state directory, connections and
limits, log, slow record, operations, composition, store, journal, startup, exits,
service and updates, and how it proves that processes ended. [Daemon](../reference/daemon.md) says what
each command does; this file gives the reasons.

## State directory

The state directory holds only what Shoal keeps to run and to record its runs.
Only Shoal writes, changes or deletes anything there. Shoal never gives the
user or an agent a file there to work with, though it may name its own logs
there for reading.

A file the user, an agent or a reviewer works with lives in the directory of
its repository, or in `root_dir` when it belongs to none. It sits in a
directory marked as Shoal's.

Writable state stays outside the binary's directory, so replacing the binary
never touches it.

## Connections

The daemon accepts every connection, whatever its requests hold. It raises its
open file limit at startup to make room for them. An accept failure that
clears on its own, such as running out of descriptors, is retried. Any other
stops the daemon with a log line.

### Frames

Each protocol message is one frame of at most 64 KiB: its length in 4 bytes,
big-endian, then its MessagePack, which
[Why MessagePack](hub.md#why-messagepack) explains. The socket compresses
nothing, since its peers share a machine.

A list too large for one frame goes in pages, and each frame but the last is
marked as continued. A streamed listing sends its frames, then `ok`. Any other
reply too large for one frame goes as pieces of its encoded bytes, marked the
same way, such as a thread whose surfaces outgrew a frame. The reader joins the
pieces and decodes them.

A connection whose first byte is `{` opens with a line of JSON; no length up
to 64 KiB starts with that byte. Only a member's hub link opens so, over
`shoal daemon connect`, since its opening is one every release reads, as
[Hub](hub.md) says. The daemon answers any other request that opens in JSON
as unreadable.

### Request limits

Requests that answer once share a fixed limit. Executions, waits and streams
take a separate share of the remaining descriptors. Neither kind can thus
block the other. Daemon administration takes neither, so a full daemon can
still be inspected and stopped.

A request past its limit is refused at once, with the requests that hold it.
When the long-lived share is full, a request that its client sends again after
the daemon closed its connection, as across a restart, is closed unanswered.

The daemon logs a request that runs past a minute, and again when it ends.

### Hangups

A request that only reads state is cancelled when its client hangs up. A
request that changes state finishes, so a hangup never leaves it half done.

### Subscriptions

Subscriptions and listings read one shared view of protocol records. A
stored change costs work in proportion to what it changed, done once for
every subscriber.

#### Two layers

The store's [record kinds](#live-state) are private to their subsystems.
The protocol records the subscription topics carry are a separate layer:
repositories, spaces with their `SpaceState`, links, reported sessions,
threads, approval requests and alerts. A protocol change is a put of a
record, with the spaces it belongs to, or a removal of a key. A batch of
changes names the machine and the change log's sequence number.

`shoal-protocol`'s `Replica` is the one apply for protocol changes. It
keeps the records of a selection by key, with each machine's last
sequence number. A snapshot replaces only the records within the
selection, and a record that leaves it is dropped, not removed at its
machine. The view and each subscription apply changes through it. It
builds for wasm32, so a client's cache can apply them too.

#### The view

The view lives in `shoal-daemon`, since its records compose several
subsystems'. It holds every protocol record of this machine, unscoped, with
the spaces each belongs to: a space's own records belong to it, a thread
to each space that takes part in it, a request to the spaces that made,
proposed and decide it, and an alert to its recipient. It holds resolved
threads, decided requests and read alerts too, which the listings show. Repositories and the user's alerts belong
to no space.

Each record kind's `affects` names what a change of one of its records
affects: by default the records of the space the record belongs to, or a
thread, a request, an alert or a repository. A change of a space's name or
number affects every record that shows it.

Each commit that changes records publishes a batch: the state it left and
the kind and key of each record it changed. For each batch, the view:

1. maps the changed records, before and after, to what they affect;
2. derives those records again from the batch's state;
3. compares them with what it holds;
4. broadcasts the changes with the batch's sequence number.

A derivation reads the batch's state and, for a thread's edits, the bodies
of their entries in the log. Those never change, so the view keeps each
thread's bodies once read, and drops them with the thread. A view that
falls behind the store's batches derives every record again and compares.

A sleeping agent's record also shows what the config and the time decide,
such as its OOM backoff, which change without a commit. Each batch derives
the records of the spaces whose agents sleep again, as does a refresh 30
seconds after the view’s last change while any agent sleeps. The view reads
the recovery setting and time once per catch-up or refresh so incremental
updates and their consistency checks use the same inputs.

A record names a removed space by the name its removal event keeps, while
the journal keeps that event. Event expiry forgets a space's events in
writes that publish no batch. So expiry runs before the view applies
another batch, and the view then derives again the records that name the
forgotten spaces.

A test build derives every record again after each batch and aborts on a
difference, naming the record. Every daemon test thus catches a kind whose
`affects` misses a record its changes affect.

#### Subscribing

A subscription's first snapshot comes from the view, filtered by what its
caller sees: the topics it asked for, the spaces its scope reads and
controls, and the user's alerts as its `notifications` permission allows.
It carries open threads with a post, requests that wait for a decision,
and unread alerts to spaces' agents. It then receives the view's
changes. It waits `SETTLE` after the first, and
sends each changed record's latest value the caller sees, or its removal.
When the caller's reach changes, or the subscription fell behind the
broadcast, it compares what it sent with the view's records instead. A
scoped subscription checks its token once after its snapshot and after
each stored change, since a revocation changes no view record. A revoked
token ends it.

A space's log, the open items of repositories and other machines' copies of
the user's alerts are not view records: the log is history, the open items
come from forges and the copies from the hub. A subscription reads them
again after a change and sends what differs.

A daemon restart closes a subscription. `shoal_client` then subscribes
again and reports the new snapshot as a resync.
[Follow changes](../reference/apps.md#follow-changes) says what a
subscription follows.

#### Listings

`shoal list` and the listings of threads, approval requests and alerts read
the view, each filtering by state, status or read state. A request records
the order requests were made in, which its listing keeps. A listing of the user's
alerts merges other machines' copies, as a subscription does. The store's thread
publishes a batch before the write's caller hears its result, and the view
applies every published batch before a read. A listing thus never misses a
write that committed before it, and waits on no revision. Listings add the
in-memory values they show beside the records, such as workspace usage,
coordinator turn states and runner jobs.

### Names and errors

Resource protocol methods name the domain, then the verb, as the CLI's
operations do.

The client keeps a daemon error's typed code and message without changing the
wire format. It keeps an unfamiliar code verbatim, so it can show an error
from a daemon of another release.

## Log

The daemon's log is the stream of `tracing` events it writes to stderr, which
the service manager keeps. One subscriber, which the daemon installs as it
starts, writes them. It is a value set once at startup, and its level filter
is the one part that changes. `log!` emits an event at the info level, so a
call site needs neither a level nor fields until code around it gives them.
A call that gains fields, such as the space, request or machine it concerns,
uses `tracing`'s macros, and the line shows each field after the message.

Each line holds the event's local time, its level and its message. An event
of a library names its target, so a line says which library wrote it. The
subscriber also takes the records of the `log` crate, which some libraries
still use, as events.

`[machine.log]` sets two levels: one for Shoal's own events, whose targets
start with `shoal`, and one for every library's. Config sets them rather than
an environment variable, so a service the user cannot easily restart with a
new environment changes them with `shoal config reload`. The daemon applies
the levels from each published config.

A line the daemon cannot write, as on a full disk, is dropped. The task that
logs must not end because the log failed.

## Slow record

The daemon times all its work, so that a slow moment in real use leaves a
record to read afterwards. It times each request, execution event, hub link
call it answers, subscription refresh and background pass as a unit of work.
Each unit tallies the time of its steps per kind:

- a store operation's wait for the store's thread, and its run there;
- a wait for a gate, and the time the gate was held;
- a subprocess;
- a hub link call, until its reply.

The tally also keeps the unit's few slowest steps. A store operation names its
caller's source line, a gate its name, and a subprocess or call its command.
The tally has a fixed size, so timing allocates nothing on the common path.

Timing keeps these tallies rather than `tracing` spans. A step on a span that
a layer times costs many times a tallied step and allocates, so spans would
break that promise. [The benchmark on #4718](https://git.henriknordvik.com/HN05/shoal/issues/4718)
measured both.

Steps count toward the unit whose task takes them. A spawned task works for no
unit, so each background loop's pass is a unit of its own.

A unit is slow when it takes longer than 100ms, a constant in
`shoal-protocol`'s `slow_units`. A request that keeps its connection open, such
as a wait or a stream, counts only its steps, never its open time.

An execution's registration and each [event](agent-lifecycle.md#one-decision-per-event)
on its connection are separate units. The relay starts timing when it takes
an event, before it reads the records. It counts the decision and its steps,
including completion for the last event. Waiting for the next event counts
toward no unit. Each event acts for the execution's space.

On a hub link the daemon times each call. A request acts for the space it
names by ID, or else for its caller's space. A forwarded request acts for
the same space on each machine it crosses.

The daemon keeps its last 1000 slow units in memory, never in the store, and
logs a line for each. At most ten lines a minute go to the log; the next line
says how many were left out. `shoal daemon slow` reads the record. The user
reads every unit. A space's process reads the units for the spaces it sees and
those for no space.

The daemon owns the record, and every service that times its work shares it.

`SHOAL_PROFILE=1` adds timing lines to stderr, which
[profiling](../profiling.md) describes. It changes nothing the record keeps.

## Operations

Workspace setup with its post-setup hook, `pr open`'s push and `merge` are
operations. The daemon runs each in a worker process of its own, detached as a
queued agent's start is. The work thus goes on when the CLI or app that asked
for it goes.

The general start path accepts preparation, opening a PR, merging and
unmerging. Each new worker specification must say whether that path can
start it. An approved push, a move, a move finisher and a revert require
their own records.

The registry reserves an ID that counts as running. It uses the record
owner that the daemon supplied at startup to write the ID or claim.
Only after the store commits does the registry return a worker the caller
can start. Starting consumes the reservation, the order and any claim
together. The caller cannot substitute another order.

A failed write or start drops the reservation and wakes its followers.
A restart can leave a recorded ID the daemon does not know even if the
worker never started. The owners recover [approved pushes](permissions.md#approval-runs-the-push),
[moves](moves.md#recovery) and [reverts](forge.md#reverts) from their records.

A client follows an operation by its ID: its typed steps and output as they
come, then a result or a typed failure. The CLI starts and follows operations
through `shoal_client`, as an app does, so the CLI and apps cannot drift.

The daemon keeps an operation in memory until ten minutes after it ends, so a
client follows it again by its ID from any event. A restart forgets it, and
setup and merges fail with their daemon.

The worker acts with the caller's scope. From the CLI, it also takes the
caller's environment, without the secrets an agent launch exported. It runs
the tracked executions and hooks the CLI ran, under the same checks. What it
and its processes write becomes the operation's output.

A scoped process follows an operation of any space its scope reaches. It also
follows one its own space started, whatever became of the space the operation
works in. A move's operation thus stays visible once its space left this
machine and before the hub lists it at its destination.

## Composition

`shoal-daemon` composes the daemon. Its `Manager` holds each subsystem's
service and implements every interface they declare. The daemon keeps:

- request dispatch, with each request's scope and target checks,
- the connections and subscriptions requests arrive on,
- startup and shutdown,
- the work that spans subsystems, such as the cleanup sweep's order, freeing
  disk space, clearing blockers and what a sleep or shutdown does.

`shoal-daemon-base` holds what more than one subsystem uses. Examples are the
log, who sends a request, the approval requests the daemon makes, the
operations it starts in workers and the global config it runs under. It also
holds the [claims](#claims) and gates that order conflicting work, the
journal, the signals that wake waits, the alert record and the numbers of
threads and approval requests.
It reaches the forges for the daemon: the accounts its requests act as, which
forge serves each host, and what the forge says of the items that block work.
What the base reads of the rest of the daemon, such as a space's coordinator or
a repository's retention, is an interface the base declares. `Manager` holds
the base's types as fields.

`shoal-store` holds the store: its schema, its migrations and the row mappers,
reads and guards that every subsystem shares, such as what a space records of
its worktree and that worktree's state. It keeps the parent links of the
tree of spaces as records, which `shoal-spaces` alone writes, walks the tree
up and down over them and tells whether a space on the way has an agent.
Every subsystem that follows the tree takes these walks in its own
transactions.

## Interfaces

A subsystem declares what it needs of the rest of the daemon as interfaces:
one trait per capability of the subsystem that provides it, such as what the
hub reports of other machines or the queue of agents' alerts. Its `Daemon`
trait offers one accessor per interface, such as `daemon.hub()`, so each call
names the provider it reaches. `Manager` returns itself from each accessor.
What a subsystem reads and writes of other subsystems' records in its own
transactions is a `Records` trait of the same shape. AGENTS.md states what a
method of an interface may be.

Each interface carries `#[interface]`, from `shoal-interface-derive`. Under
`cfg(test)` or its crate's `test-support` feature, the attribute implements the
trait for `shoal_daemon_base::Absent`, whose every method panics, naming the
trait and the method. A subsystem's test fixture holds one implementation per
interface, `Absent` unless the fixture's own records stand in for it or the
test supplies one. A test that reaches an interface it did not supply thus
fails there. A test that relies on an empty answer, such as that of a machine
in no hub, supplies a stand-in that gives it. The hand-written stand-ins keep
only behaviour some test relies on, one module per interface under the crate's
`stand_in/`.

## Store

The daemon owns the SQLite state, allocation, lifecycle transitions and
recovery.

SQLite runs in WAL mode. One dedicated blocking thread holds the one reusable
connection that writes, and a query-only connection for reads. Its queue holds
128 operations, and callers wait for space in it. A read runs after every
write queued before it, so it reads what they committed. An admitted
operation runs once, even when its caller disconnects. Shutdown drains the
queue before it releases daemon ownership. Reads of the
[change log](#change-log) take one of a small pool of read-only connections
instead, so they run beside the writer rather than wait in its queue.

Reads keep a connection of their own because switching `query_only` on a
connection expires every statement it keeps parsed: a read on the writer
would make the next query of each statement parse it again.

The writer keeps foreign keys on, and every connection a five-second busy
timeout. A panic discards the thread's connections before the next operation,
and an unfinished transaction the connection it ran on.
The first commit after a checkpoint has copied the whole WAL into the database
truncates it to 16 MiB. A WAL that grew while reads held checkpoints off thus
shrinks once they end.

The store keeps incremental auto-vacuum, so the file shrinks once history
goes. A new database takes it before its first table, and an older one with
one `VACUUM` as it migrates. After each cleanup sweep, which deletes what has
expired, the store gives the freed pages back with `PRAGMA incremental_vacuum`.
It frees a few MiB in each write, so other operations run between them.

### Spaces

Every space has one record of core's `spaces` kind, and every worktree one
record of its `workspaces` kind, which keeps the worktree's number. Core
keeps both kinds, which most subsystems' records name, and `shoal-spaces`
alone writes them. A space reaches a worktree through a record of the
spaces' `worktree_accesses` kind, as [Worktree
access](spaces.md#worktree-access) says. A worktree's record is keyed by
the worktree's own ID and keeps its repository, and a space's record names
the worktree its agent works in, which core's reads of a space's worktree
follow. A space without a worktree runs in its repository's
checkout, or else in the `root_dir` its record keeps. The writer of a
space refuses a worktree for a space without a repository. A pending
worktree's plan is a record of the spaces' `pending_plans` kind until Git
creates the worktree.

A column that names a party, such as an alert's recipient, records the user
as [space 0](spaces.md#space-0)'s ID, never as `NULL`, so a query compares it
like any other space.

### Transactions

Every store operation runs in a transaction, so its writes commit or roll back
as a whole. A write takes an immediate transaction that commits when the
operation succeeds and rolls back when it fails. A read takes a deferred
transaction on a query-only connection, so a write inside a read fails instead
of turning it into a write. An operation that decides its own outcome takes
the write transaction itself: committing keeps its changes, and dropping it
rolls them back. Only the store's own code, such as the migration, reaches the
connection outside a transaction.

A write hands its operation a `Write`, which only the store begins, and a
read hands it a `Read`. A function that writes takes `&Write`, so the
compiler refuses it inside a read. A function that only reads tables takes
the connection, which both deref to, so it runs in either. The store's journal
functions keep the connection, since its triggers call them on it.

An operation that must not let one failure undo another, such as delivering
each space's turn retry, runs one transaction for each.

An atomic claim takes a short transaction. Slow operations stay outside
transactions. Failures and migrations keep ownership as it was.

The writer for a kind of change, such as `record_completion` or
`threads::close`, returns what follows that change with its result. Every
write path that makes the change goes through that writer, so its follow-ups
are stated in one place. Each subsystem declares one `#[must_use]`
`FollowUps` value, so clippy refuses a dropped one, and tests compare it. It
holds the `Wakes` that `Signals::wake` wakes, a set over the closed set of
waits the signals wake, and the subsystem's calls, such as passing a thread's
alert to another machine. `Signals` offers no other wake, so no write path
wakes a wait by hand. Decisions and operations pass follow-ups on, and
never list them themselves. The operation returns them from its
`store.write` and runs them after the commit through the one method of its
service that runs a `FollowUps`. A change that writes another
subsystem's records in its transaction, as completion closes a space's
threads, holds that subsystem's `FollowUps` among its own calls. A follow-up
that writes the store of another subsystem, such as an alert, is declared and
run after the commit like the others. A follow-up whose own write has
follow-ups, such as a dependency write that records progress, returns them to
that method, which runs them next. A wake or call that follows no write, such
as a hook's failure notice, goes through the same method.

A write decides from what it reads in its own transaction. A decision read in
one store call and written in a later one, after an `await`, acts on state
that may have changed in between. A writer therefore takes IDs and inputs,
and reads the rows its decision rests on itself. It never takes a record, or
a boolean, that a caller checked in an earlier store call.

A precondition that several writers share is a named check over `Write`
that returns a typed outcome, such as `shoal_store::spaces::work` for
whether a space's work is done. A writer whose precondition no longer holds
does nothing when its outcome was already reached, and otherwise refuses,
naming what changed.

A lifecycle column, such as `workspaces.state`, changes only through the
transition `shoal_store::lifecycle!` declares for it with its legal moves.
The transition sets the column to its new state only while the row holds one
of the states it moves from, and refuses a move the declaration lacks. It
reports whether the row moved, holds another state or is gone, and the
caller handles each outcome. Columns written along with the state, such as an
error, are written after the move in the same transaction. The move's own
statement sets instead a column that a `CHECK` ties to the state, such as a
failed review's failure, or that a trigger on the move reads: SQLite checks
each statement, and a trigger sees only the row that statement wrote. A new
row's insert picks its first state.

Every `state`, `status` or `phase` column is declared either as a lifecycle
or as an observation, which code recomputes rather than moves, such as
`pr_activity.state`, and writes freely. `scripts/state_columns.toml` lists
the observations. CI's `scripts/check_transitions.py` refuses any other write
to a lifecycle column, and any column declared neither way.

### Functional core

Shoal's state has a functional core and an imperative shell. A decision is a
pure function over what its operation read inside its transaction, and the
request or event. It returns the record changes to make and the follow-ups
to run. The code is thus easier to reason about: a decision's inputs and
outputs say everything it does. Bugs are easier to catch, since a test
covers each case of a decision without a store or a daemon. An action of
[the spec](states.md#the-spec) follows the decision function that makes its
decision, so a reader compares the two side by side.

The shell stays imperative. It reads the snapshot a decision takes, applies
the changes it returns and runs the effects after the commit. An effect that
depends on an observation, such as that a process still runs or that a
worktree is clean, checks it again at the edge, since the world may have
changed since the decision.

A follow-up that must survive a crash, such as a step on another machine, is
recorded in the same transaction as the change it follows. One that a sweep
recovers, such as a wake of the cleanup sweep, runs from memory after the
commit.

An operation that waits on I/O between steps, such as a removal, a move or
setup, records each step as a state before the effect that the step starts.
The effect's result arrives as the next event, which the next decision
reads. Each step is safe to repeat, so a daemon that crashed between them
picks up where it stopped.

A record that a decision reads lives where a restart treats it right. One
test decides where: does losing it on restart change an outcome the user
sees, or one the spec models? When it does, as with the spaces whose
takeover the hub tried or the posts the reviewer answered, the record lives
in the store, and the decision reads it inside its transaction. When it does
not, as with a backoff, a retry delay or CPU samples, it stays in memory.
The service owns it, reads it, and passes its value to the decision, which
reads no lock itself. The connections, streams and reply channels of the
process are no such records, and nor are the locks that order changes,
which [claims](#claims) replace.

New code and refactors follow this design. Code that only builds a value
from its inputs, such as a record copied from a request, may stay in the
shell or on its type: a pure function for it would decide nothing.

Existing code changes over when a change touches it.

### Claims

The store orders what conflicts. A decision that runs inside its write
transaction needs no lock: the store runs each write in an immediate
transaction on one thread, so the transaction orders it.

An operation that spans I/O, such as a forge call or a worktree's creation,
records a claim in the store before its I/O starts. A conflicting decision
reads that claim in its own transaction, then refuses or waits. Where a
lifecycle state already records the operation, such as a workspace being
removed, the decision reads that state, and no claim is needed. A claim
covers subjects of one kind, such as spaces or issues, and takes them all at
once, so claims over overlapping sets cannot deadlock. A shared claim admits
other shared ones; an exclusive one admits none.

Claims are records of a core kind that only `shoal-daemon-base` writes, so
a record of any schema can refer to the claim that carries out its step,
such as an operation's. A claim's release clears each such reference.

A claim names the daemon run that made it. Startup releases the claims of
earlier runs before it serves requests, so a crash never leaves anything
claimed.

Before trying to take a claim or write while its subjects are free, the
caller subscribes to releases through `Signals`. Each release wakes every
waiter. A waiter checks the [live state](#live-state) and skips the write
while any subject still conflicts. The write checks again in its transaction
because another caller can take a claim after the read.

A release the store refuses, as while the disk is full, fails only the
operation that released it. The daemon then tries the release again, backing
off up to half a minute, until the store records it. A claim the daemon kept
would hold back every operation that waits for it until the daemon exits.

The gates of `shoal-daemon-base` keep only what orders side effects outside
the store, such as Git, simctl and file writes, and the daemon's exits.

### Announced changes

Each commit that changes a row announces the change. The announcement wakes
every wait on the store's changes, such as the agent queue and the hub
report. A transaction that only takes or releases claims announces
nothing: a wait for a claim wakes through `Signals`, and no wait on the store's
changes reads claims. Claims change far more often than what those waits
read, so announcing them would keep the waits running with nothing to do. A
transaction that writes a claim beside other records, such as an operation's
step, announces them as any other commit does.

A pass of a background loop, such as the agent queue's, a watch's poll or a
cleanup sweep, reads first whether it has anything to change, and claims
nothing when it has not. An idle daemon thus writes nothing, and what
records work later wakes the loop again.

### Operations recorded in the store

A workflow that takes several steps and must survive a restart, such as a
conversion, a space's move, an agent's restart or a repository's move or
removal, records its progress as an operation in its subsystem's operations
table. A workflow whose steps all fit in one transaction, or whose loss on
restart changes no outcome, keeps none. A record of something finished, such
as a removed space, keeps a table of its own.

`shoal-store` declares the table's shape once: its subject, such as a space,
a removed space's record or a hub's machine, its kind, its state, the claim
of the step that runs, its record and when it was created. Each subsystem's schema makes its table from that
declaration. Kinds and states are values its
[closed sets](#closed-sets) decode, with no SQL `CHECK`, so a new workflow
or step adds variants in code and no migration.

A subsystem whose tables moved into [records](#live-state) keeps its
operations as records of an operations kind instead, which
`operations_kind!` declares with the same fields. An operation goes with its
subject, and the release of its claim clears the claim. The kind numbers its
operations from a sequence of its own, which never gives an ID again, as
`AUTOINCREMENT` did, so a step that outlives its operation never speaks for
the next.

Each kind declares its states and its moves with
[`lifecycle!`](#transactions), keyed by kind, or `operation_lifecycle!` in an
operations kind, and its state changes only through that transition. A kind
whose state is an outcome that never changes, such as a move ticket's at the hub, declares no moves. A pure decision of the kind takes its state, its
record and an event, and returns its next state, the change of its record
and the step that follows, as the [functional core](#functional-core)
describes. The record is one enum by kind, pinned as any record is.

A step records its state, and the [claim](#claims) of this daemon run that
carries it out, in the transaction that starts it, before its effect.
Startup releases the claims of earlier runs, so a step a crash cut off is
unclaimed, and its subsystem resumes each such operation from its state.

A cancel is an event like a step's result. Each kind declares its point of
no return. Before it, the decision undoes what the operation made; after it,
the operation finishes. `CancelOperation`, which interrupts a worker
operation, delivers the cancel to a recorded operation that waits for that
worker.

### Closed sets

The `states!` macro gives a closed set of Shoal names one spelling across
serde, `Display`, SQLite and clap, and rejects unknown values everywhere.

### Table owners

One crate writes each table of the store that has not moved into
[records](#live-state), as only its owner writes a kind's records. Other crates change a table
through its owner's operations, reached directly, through an
[interface](#interfaces) or through a `Records` method. A row that goes with
its parent row leaves through an `ON DELETE CASCADE` foreign key. No trigger
writes a table, as the [journal](#journal) says.

`scripts/table_owners.toml` names each table's owner. It lists as exceptions
the crates' writes that break the rule today, each of which a later change
moves to the owner. CI's `scripts/check_table_owners.py`
refuses any other write from production code, and an exception that no
longer matches a write.

### Schemas

A schema is the tables one crate owns, with their migrations, the schema
they generate and the pins of the records they hold. A subsystem crate
declares its schema and keeps all of it in its own directory, so a change to
one schema conflicts only with changes to the same schema. `shoal-store`
declares the type and keeps the core schema: the store's own tables, such as
the journal's and `schema_versions`, and each table that a table of another
schema references. So does each table that core's triggers, `shoal-store`'s
shared reads or seeds, or the code or tests of a subsystem that does not
run its owner's service use, since tests open only the schemas of the
services they run. `shoal-daemon`, which opens every schema, uses any
table. Every table outside core belongs to the schema of the crate that
[owns](#table-owners) it.

A table that stays in core for another schema's sake keeps only its key and
the columns those schemas read. The rest of its row is a record of its
owner's schema, keyed on the core row and gone with it, such as a thread's
record beside its number.

A table references only tables of its own schema and of core. A migration
writes only its own schema's tables, and reads core as core's migrations
left it. It may also append to the [change log](#change-log), which keeps
every schema's history, to move there what its own tables kept. Tests in
`shoal-daemon` over every schema refuse a reference or a write across
schemas.

`shoal-daemon-base` declares a schema too. Every subsystem runs its code,
so every subsystem's tests open that schema, and a subsystem's code may
read its tables.

The daemon passes the store every schema. A subsystem's tests open a store
with core, their own, daemon-base's and that of each other service they
run, such as coordination's for `shoal-spaces`. They run the checks of
`shoal-store`'s `test-support` on their schema with `schema_tests!`.

### Stored JSON

This section covers the tables that have not moved into
[records](#live-state). A table keeps a typed column only for what SQL itself enforces: a key, a
foreign key, a [lifecycle or observation](#transactions), or a value that a
`UNIQUE`, a `CHECK` or an index names. It keeps every other value in its
record, as JSON that Rust decodes. A new field, or a new query by one, then
needs no migration.

An index is for a table that grows with history, such as the log. A query by a
value of the record reads its owner's rows, narrowed by a key column such as
the space, and a pure decision filters them in Rust.

SQL never reads a path inside stored JSON. A renamed field then fails to
compile or fails a test, where SQL that reads its path would quietly match
nothing.

CI's `scripts/check_typed_columns.py` refuses any other typed column in a
generated schema. `scripts/typed_columns.toml` lists the columns that break
the rule today. The list only shrinks, as each subsystem moves those values
into its records.

Each table has one writer, its [owner](#table-owners), which fills its
columns from the typed value. Code that changes a field of the JSON reads the
row, changes the typed value and writes it back in one transaction, so no SQL
writes a path either. A JSON array that a query reads is a table of its own,
with a position where its order matters. SQL reads an array only when it is a
bound parameter, as `json_each(?1)`.

No SQL builds JSON with field names: a query selects columns, and Rust builds
the value. The journal's triggers are the exception. Each passes
`journal_append` a `json_object` whose keys are its table's column names, as
the [journal](#journal) describes.

CI's `scripts/check_stored_json.py` refuses any other such SQL. It leaves out
the migrations, which read the shapes older releases stored.

Each column that holds JSON says so with a `CHECK (json_valid(column))` on the
column alone, the one use of `json_valid` the check accepts. SQLite then
refuses text that is no JSON, and the schema tells the tests which columns
hold records.

Each such column holds one record, which its crate declares once with
`stored_record!`: its type and its columns. The declaration's `Json` is the
only `ToSql` that writes the record and the `FromSql` that reads it, so no
code binds serialized JSON into a column. A column whose rows take several
shapes by a kind, such as the journal's events, holds one enum of them. The
declaration's test pins the record's schema and samples in golden files under
its schema's `tests/fixtures/records`, one pair per column. A record of a
table outside core names that table's schema.

A record is a type its writer's crate owns, never a protocol type written
whole, so a change to the wire or to `--json` output leaves the store alone.
It keeps nesting a protocol type whose shape is the one to store, and its pin
then decides any change there. The hub's link messages are the exception:
the hub keeps them as sent, with the release that wrote them, as
[the hub](hub.md#what-the-hub-keeps-as-sent) describes.

### Migrations

Shoal makes its earlier versions no compatibility promise, and the store
migrates only from its floor, as [AGENTS.md](../../AGENTS.md#compatibility)
states. Opening the store therefore migrates it, rewriting what it holds into
the shapes this release reads.

The store records each schema's version in `schema_versions`. Opening it
migrates core first, then each other schema in the order the daemon lists
them. A new database takes each schema's generated schema in one step,
since SQLite checks the whole schema on every `ALTER TABLE`. A test checks
that each generated schema is what its migrations make from the floor.

A migration rewrites in Rust what SQL cannot, in the same transaction as its
SQL: before it, to check or change the rows the SQL reads, or after it, to
fill the columns and tables the SQL adds.

A migration that renames or drops a record's field declares the change as a
`Step::Fields` instead of rewriting the rows itself. So does one that renames
a value of a field, such as a member of a closed set, in the field or in the
items of its array. So does one that adds a field every record must hold,
such as a key of a type stored whole, with the value the older records take.
So does one that adds a field whose value another field of the same object
holds, such as an ID an old record takes from its name. A field's path can
pass through each item of an array.
Before its SQL, the store edits each record that holds the field, and leaves
the others, such as records of another kind, as they are. A rename onto a
field the record holds already fails the migration. The pin and the migration samples check the
result, as they check any migration.

Each pinned column also has a migration sample beside its pins: rows in the
shape the column held at the floor, or at the migration that created a newer
table. A test migrates a database to that version, inserts the rows, applies
the remaining migrations, and requires the column to hold its golden
samples. Rows of a shape that a later migration first allowed, such as a
kind its `CHECK` added, follow a line `-- At <schema> migration N`, and go in
once the database reaches that migration. Rows after a line
`-- In another database:` go into a database of their own, so a table that
holds one row, such as the machine's pause, still holds each sample. A
change to a record's shape
therefore fails its pin, and once the golden files are written anew, fails
that test until a migration rewrites the old rows. A new sample needs its
row in the migration sample too.

Another test keeps the columns the schema marks, the pinned columns and those
with a migration sample one set, so every JSON column has its pin.

Each migration takes the next number of its schema, so two branches that
each add one to the same schema conflict. `scripts/renumber_migrations.py`
rebases a branch onto the default branch instead of `git rebase`, for every
schema the branch adds migrations to. It numbers the branch's migrations of
each schema after the default branch's latest of that schema, merges each
migration list, and writes a schema's `schema.sql` anew in each commit that
changes its migrations. A number a file cites follows its migration: the
schema the citation names, as in `-- At hub migration 23`, else that of the
package the file lies in, else core's. The script refuses a branch that
changed one of the default branch's migrations, or whose migrations are not
the tail of their list.

One floor release records the version of each schema. The store refuses,
unchanged, a database below a schema's floor, naming the release to start
once first. A schema that release lacked has floor 0: a database without it
holds nothing of it and takes all of its migrations. It refuses a database a newer release wrote the same way, or one
that records a schema this release lacks. Raising the floor deletes each
schema's migrations at or below its floor, replaces the fixture of each
schema that the tests start from, and rewrites each migration sample in the
floor's shape.
[After an update](../reference/install.md#after-an-update) names the floor's
release.

### Change log

The change log, the `log` table, is an append-only record of changes in one
sequence. Its state entries are the source of truth of the
[records the store holds in memory](#live-state). The other subsystems'
tables, the journal and agents' edits move into it in turn.

Each entry has a header and a body. The header holds the sequence number, the
time, the class, the kind, the key of a state entry, the space and thread
where the entry has them, and how its body is stored. A state entry's kind
names its record's kind, and a journal entry's its event's. Sequence numbers
only grow and are never reused, so a reader resumes after the last it read.

- A state entry is a put, the whole new value of one record, or a remove of a
  key. The kind and key sit in the header, so a replay never decodes a
  body's shape.
- A history entry, a journal event, an agent's edit or a model response's
  usage, changes no live state. It is kept to be read by space, by kind and
  by age, which the table's indexes serve. [The journal](#journal),
  [agents' edits](coordination.md#where-edits-are-kept) and
  [usage](usage.md#where-records-are-kept) say what theirs hold.

A write appends its entries in its own transaction, so they commit with its
other changes or not at all. After a commit that appended entries, the store's
thread publishes the sequence number of the last one before the operation's
caller receives its result. A caller that hears a result thus finds its
entries published. A rolled-back transaction publishes nothing.

#### Encoding

A body is MessagePack with named fields, as the protocol settles for the wire.
Named fields keep a body readable without its type, as `shoal daemon dump`
shows it.

Each body is compressed on its own with zstd against its class's dictionary,
so an entry decodes without its neighbours, and a small body still shrinks by
the field names and values its class shares. A body under 256 bytes, or one
that does not shrink, is stored raw, and its header says so.

The `dictionaries` table keeps every dictionary by its ID, so the database
describes itself. A release ships its dictionaries in the binary and inserts
any that are missing when it opens the store. The newest of a class
compresses that class's new bodies. A dictionary stays while an entry names
it, so an ID is never reused, and a store that keeps another dictionary under
a shipped ID refuses to open.

Each thread keeps its own zstd contexts, and the process prepares each
dictionary once, since an ID never names other content.

`scripts/train_log_dictionaries.py` trains a dictionary from samples of
today's shapes: the record pins, the journal's pins, the hunks of this
repository's history and the usage pin's samples with their counts varied.
The samples are public, so no user's data ships in the binary.

`shoal daemon dump` prints the log's entries for the user, as
[the change log](../reference/daemon.md#the-change-log) describes. It is a
daemon request, so the CLI never reads the store.

#### Blocks

The log keeps its tail, the entries of the last 24 hours, one row each:
appends, resumes and `--follow` read rows. Within that resume window the log
is append-only. Older than that, the store may change how an entry is stored,
never what it says.

The cleanup sweep packs older history entries into blocks. A block holds the
entries of one space, class and UTC day as one zstd frame against the class's
dictionary. Entries of a group share far more than one body shares with a
dictionary, so a block keeps a fraction of what its entries kept one by one.
The sweep packs a day once all of it has left the resume window, in a write
of its own. A day whose entries outgrow a few MiB fills more than one block,
so a read of a few entries decompresses little.

A block keeps each entry's sequence number and header. Its row records its
space, class, sequence range and time range, and `log_block_kinds` how many
entries of each kind it holds, by which reads select blocks. A
read merges the blocks it selects with the rows, and returns entries in
sequence order as it returns rows. A packed entry's header names its block. A
reference to an entry, such as a post's to an edit, finds it by its sequence
number in its block.

Retention removes an entry from a block by writing the block again without
it, and removes a block that keeps none. It removes a batch of rows and
blocks in each write, so other writes run between them. State entries are
not packed: they go as [their retention](#retention-of-state-entries) says.

### Live state

The store holds the records of each record kind in memory, as persistent
maps and the indexes their kinds declare. The state lives in an `ArcSwap`
with the sequence number of the last state entry it holds. `Store::state`
takes the current version without locking or queuing, and a reader takes
`&State` where it took the connection. A clone shares what neither changes,
so a reader keeps a consistent version for as long as it holds it.

A record kind is declared once with `stored_record!`. It names its key, the
space its records belong to, its references, its unique indexes, its
lifecycle and the indexes its queries read. Every other value lives in the
record, which the log keeps as MessagePack with named fields. A schema lists
its kinds, and a kind refers only to its own schema's kinds and core's.

While some tables have not moved, a function that reads tables and records
takes a `Read`: the connection with the records of the commit its
transaction reads. `Store::read` hands one over, built on the store's thread,
which publishes each write before it runs the next operation.
`Write::read` hands one over the write's own changes so far. A read of
records alone takes `Store::state` and does not queue. `Read` goes with the
last table.

Only the owner crate makes a kind's writer, a type with a private field that
each put and remove takes. For a kind of the owner's own schema, the
compiler keeps other crates from writing the records. A query by a value no
index names reads the kind's records and filters them in Rust.

A kind that the tables of other schemas refer to lives in core, as such a
table does under [Schemas](#schemas), while another crate owns it. Its
declaration makes the writer public, and `scripts/table_owners.toml` names
its owner under `[writers]`. CI's `scripts/check_table_owners.py` then
refuses the writer anywhere but in the owner's code and in `shoal-store`'s
test-support seeds, through which other crates' tests record such kinds.

### Writes

Writes stay serialized on the store's thread. For each write, the thread:

1. begins the SQLite transaction and an overlay over the current state;
2. runs the operation, which reads the records through `Write::state` and
   changes them with `Write::put` and `Write::remove`;
3. expands cascades and checks the invariants;
4. appends a state entry for each record the write changed, and commits
   them with the tables the write changed;
5. publishes the new state with its sequence number.

The caller gets its result only after step 5, so a read made after a write's
reply sees it, and a change becomes visible only once it is on disk. A write
that changes a record to its old value appends nothing.

### Invariants

The store checks the records at commit, as SQLite checks deferred foreign
keys, over the overlay:

- A put whose reference names nothing, or that collides on a unique index,
  refuses the transaction.
- A lifecycle move compares the old state with the new and refuses a move
  the kind does not declare.
- A remove whose referrer refuses it fails while that referrer remains. The
  store expands a cascade itself: it appends the removal of each referrer as
  an entry of its own, so writers do not list them and every consumer sees
  each removal.
- A reference may clear instead, as SQL's `ON DELETE SET NULL` does: the
  removal puts each referrer again with that reference cleared, as an entry
  of its own.
- A kind may name the journal event of its removal, which the store records
  for a removal a cascade makes too. It records it at the commit, after the
  events the write appended, so a write that replaces a record puts the new
  one in its place instead of removing the old one first.
- A kind may also derive the journal event of a put from the record the
  write began with and the one it leaves, which the store records as it
  appends the put. A write that changes a record several times journals the
  change once.

Replay checks nothing, since it trusts the log. A test build checks after
each commit that changes records that the indexes it kept match indexes
built from the records, and that a replay of the log from the latest
snapshot matches the live state.

### References across the boundary

While some tables have not moved, references cross between record kinds and
tables in both directions, and the write's transaction keeps them checked:

- A kind that refers to a table row checks the row at commit with a query. A
  TEMP trigger on the table records each deleted row, and the commit removes,
  clears or refuses the records that refer to it, as the kind declares.
- A table that refers to a kind declares the column in its schema's
  `table_references` instead of a foreign key. A TEMP trigger records each
  reference a write inserts, which the commit checks against the state.
  Removing the record deletes the rows, clears their column or refuses, as
  the foreign key's `ON DELETE` did. The column counts as a foreign key under
  [Stored JSON](#stored-json), since the store enforces it.

The store makes the TEMP tables and triggers on each connection, from the
kinds and schemas it opens, so no migration writes them.

### Snapshots

A snapshot holds every live record at one sequence number, with the version
of each kind's schema that wrote it. A kind's records take rows of
`snapshots` in parts of at most 64 MiB before compression, each compressed
with zstd without a dictionary, so a row stays far below SQLite's limit on a
value however many records a kind holds. Startup loads the latest snapshot
and replays the state entries after it.

The store builds a snapshot off its thread from a published state, which is
consistent at its sequence number: encoding and compressing every record is
the largest work the store does. Only the insert runs on the store's thread,
in one transaction that deletes the older snapshots. The store takes one when
the state entries since the last snapshot take more bytes than it does, and
at least 1 MiB, at a clean shutdown, and at an upgrade.

### Upgrades

When the latest snapshot lacks a kind, or holds one at an older version of
its schema, the store opens as an upgrade:

1. It loads the snapshot and replays the tail without decoding records.
2. It decodes each record as a dynamic MessagePack value and makes the
   record edits of each later migration of its schema, which a
   `Step::Records` declares: renames and drops of fields, renames of their
   values, and Rust that rewrites what fields cannot.
3. It writes the result as a new snapshot.

Only then does the release decode records into its types, so no release
decodes another's record shapes. A migration that moves a table into a kind
appends a record for each row, in the kind's shape at that migration, and
drops the table.

Each kind keeps its pin and its migration sample, as a column of a table does
under [Stored JSON](#stored-json), named `<kind>.kind`. The sample's rows go
into the tables the kind came from, and the test runs them through the
migrations and the upgrade.

### Retention of state entries

A state entry goes once it is older than 24 hours and the latest snapshot
holds its change. The period is a constant. The store records the last entry
retention removed, and a read of state entries from an older cursor is
refused, so its reader resyncs from the records, as
`shoal daemon dump --records` prints them.

## Journal

The journal records every space's lifecycle events as the journal class of
the [change log](#change-log). Each event is an entry whose header names its
space and its event's kind, and whose body holds the event. An event is
appended in the transaction that makes its change, such as a lifecycle
transition or a cleanup outcome. Events survive the removal of what they
describe, and their sequence numbers keep increasing.

The code that makes a change records its event. A chat's events take the same
recording path and shape as a workspace's, and name the space by its ID and
kind. No event kind belongs to one kind of space for what both record.

The writer of each change journals its event. A change that one writer makes
to a record, such as a space's name or a completion, is journaled by that
writer, since only it knows which field of the record changed. A space's
creation, its removal and its move below another parent are journaled by
their writers, since their events read the tree, and so are a workspace's
readiness, its failed setup, its branch's rename and the base its creation
records, and a file's addition and removal. A migration's writes journal
nothing: it rewrites what the store holds and changes no space. A kind whose
records move into the log may derive its events instead, as
[Invariants](#invariants) says.

No trigger of a current schema journals an event. A trigger may only call
the journal's functions, and changes no table itself: the Rust operation of
the table's owner makes every other effect of a change, in the change's
transaction, where its crate's tests cover it. CI's
`scripts/check_triggers.py` refuses a trigger that does more. The triggers
that earlier migrations made called functions the store registers on each of
its connections, which keep building their events until the floor passes the
migrations that dropped those triggers. A migration runs with functions of the same
names that record nothing. The store's journal code builds every event from
Shoal's types and appends it. No SQL builds an event. Readers select events
by their entries' space, kind and time, and decode only the bodies they
select.

A workspace's creation is the one event that changes once appended: its setup
records the ref it started from, which the creation's entry takes while it
keeps its row.

The journal records a space's creation once until its removal. A pooled CI
job's task space, which a machine records again each time it claims the job,
keeps the creation of its first claim.

Each kind of event has one shape. Its kind decides the fields it records,
and it records each of them, null when empty. When a kind's shape changes,
a migration rewrites the events stored in the old one where the log keeps
them, decoded as dynamic values, with a `Step::Fields` that names the table
`log` and the class `journal`, or a Rust step. The journal's pin and
migration samples, under `log.journal`, prove each kind's shape.

A space's log is a filtered view of the journal, not a second store, and so is
Shoal's log. Shoal's own events belong to no space. A child's creation and
removal are events of its parent too. A removed space's place in the tree is
the parent its removal recorded.

Code that runs on every pass reads no history. What it needs of history, such
as whether an agent ever started in a space for the agent queue's ranking,
is a value kept in live state.

Unscoped integrations replay or follow the journal without consuming alerts.
They read it through the store's read-only connections, with the log's
sequence number as their cursor.
[Space events](../reference/log.md#space-events) says how they read it and
recover from a gap.

### Journal retention

Each space keeps its own events, so a busy space cannot push out another's
history. A removed space keeps them as long as its checkpoints and attached
files, so a restore brings back its history with them. Packing keeps a busy
space's full history cheap, so no rule drops events that normal use records.
A bound on the high-volume kinds of event guards the store against a space
whose events run away, and reaching it is an error the user hears of.
[Retention](../reference/log.md#retention) gives the periods and the bound.

## Startup

The daemon reads its environment once as it starts. Its config state keeps it.
Each subsystem that starts processes or reads a variable takes it from there
or as an argument, and never reads the process's environment itself.

The daemon binds its socket before its startup work. Until the work ends,
requests wait instead of finding no daemon. A request its client sends again
is closed unanswered. A status request still waiting after two seconds is
refused with what startup is doing, as
[A daemon that is starting](../reference/daemon.md#a-daemon-that-is-starting)
describes. The daemon logs a step that runs past a minute.

Once the store is migrated, startup marks interrupted operations under the
daemon lock, in a transaction of its own. It does so before it audits
ownership, serves requests or cleans up. A failure aborts startup and leaves committed
migrations in place for the next try. [Startup](../reference/daemon.md#startup)
lists what it marks.

### The startup audit

Startup audits but never deletes, kills or releases leases. It clears an
unknown execution only once the stopped agent's reconciliation proves it
ended, as [Unknown executions](agent-lifecycle.md#unknown-executions)
describes.

The cleanup sweep rechecks only the workspaces the audit failed. It readies
one once its ownership verifies. It checks before it reserves the lifecycle,
so a workspace that still fails never leaves the failed state. Automatic
repair goes no further, since repair would also accept a failed setup the user
has not seen.

## Exits

Only a planned exit, a restart or an update, keeps work running. The daemon
cannot tell a service command's SIGTERM from a shutdown's, a logout's or a
`kill`'s. A signal therefore stops all work with the
[shutdown stop](../reference/daemon.md#signals), which saves each agent first.

### The service commands ask the daemon

The service commands instead ask the daemon over its socket how to exit.
`shoal daemon restart` and an install that replaces an incompatible daemon ask
it to detach its wrappers. `shoal daemon stop` asks it to stop work.
[Daemon restarts](../reference/daemon.md#daemon-restarts) says what each
leaves running.

The request is permanent, as reattachment is: the daemon answers it before the
protocol check, since a restart is how an upgrade reaches a daemon of another
release. A daemon that does not answer gets SIGTERM.

Once its work has ended, the daemon answers again on the same connection. It
names the spaces whose work it stopped and left for `shoal resume`: after a
restart, those whose wrappers could not reattach. The command names them in
the `shoal resume` it prints, so a resume restores nothing the exit did not
stop.

### Work the daemon runs itself

Work the daemon runs itself cannot detach: background operations, operation
workers, and connected setup or merges. `shoal daemon stop` and `restart`
therefore ask the daemon to exit only once none runs, as an update waits.

The daemon waits before it begins to exit, outside the service manager's stop
timeout. Meanwhile it holds back the background passes and requests that
would start such work. Clients send those requests again until the next daemon
takes them, when a restart brings one. Queued launches wait too. Restores of
running agents and other requests go on, so agents keep working through the
wait. [Work the daemon runs itself](../reference/daemon.md#work-the-daemon-runs-itself)
says what a command sees.

Requests and background passes end on their own unless they hung, as on a
claim that is never released. An exit waits five minutes while nothing else
runs, then refuses with an error that names `--force`, so the command never
waits forever on a wedged daemon. The refusal cuts nothing off, since a
healthy pass, such as a Git call within its own limit, may run longer. Work
the exit names, such as a workspace's removal, it waits for however long it
takes.

### The service manager's stop

A managed stop signals only the daemon, through its service manager. It waits
for the daemon's ownership lock before it removes the job. An already loaded
service with an older termination limit thus cannot cut the drain short.

The service's termination limit and its commands' deadlines cover that drain.
A wrapper that reports its exit may wait for acknowledgement. Stopping a
workspace allows time for a command's child process to register and stop, and
for its completion to verify.

## Service

One per-user launchd or systemd service runs the daemon. Foreground mode
covers environments without a service manager.
[The service](../reference/daemon.md#the-service) says how to install and run
each.

The definition lives in the user's own service directory, since one in a
system directory would need root and a distribution package. Service managers
read only the file that `shoal daemon install` wrote. A managed daemon thus
keeps that file current itself, rewriting it at startup when its release
renders it differently, as
[Keep the service definition current](../reference/daemon.md#keep-the-service-definition-current)
describes.

`shoal daemon install` keeps a compatible daemon and its commands running and
defers service changes until it restarts. It verifies that an incompatible
daemon stopped before it replaces its service.

## Updates

A managed daemon records its stable executable path before its startup work.
Once that executable is replaced, even during startup, the daemon holds back
new work as an [exit that waits](#work-the-daemon-runs-itself) does. It
restarts once the daemon operations, setups and merges already running end, so
a machine that keeps starting operations still restarts. The held-back
requests run on the next daemon. Commands reattach.

When requests and background passes alone have run for five minutes, they may
have hung. The hold then lapses, and new work starts again until the restart,
so one hung request never blocks every new operation.

Until it restarts, a worker the daemon starts from its own file fails, since
that file is gone, and the error names the update as the cause. Work that holds
the restart back for ten minutes gets an alert to the user that names it, so
the user can restart the daemon at once.
[After an update](../reference/install.md#after-an-update) says what the user
sees.

### Requests across a restart

A request holds its operation until its reply is written. An answer that goes
on, such as a stream, holds one only while it writes. A restart thus never
falls between a change and its answer, nor waits for a client that only reads.

The daemon keeps its ownership lock and listening socket across the exec. Queued
requests thus reach the replacement under the same service PID.

The lock file names the owning process by PID and birth. A client the socket
refuses can thus tell a live daemon that does not answer from none running,
and point to restarting it.

Read-only streams reconnect after the handoff and keep their event cursors.
Item waits resume for their remaining time. When the replacement speaks a newer
protocol, they continue from the installed release, as
[Protocol mismatches](#protocol-mismatches) says.

### Reports sent again

A process sends a report it must not lose, such as a command's run, until the
daemon acknowledges it. The daemon can stop after it applied the report and
before it acknowledged it, so the report carries an ID its sender gave it. The
daemon records that ID in the transaction that applies the report, and skips a
report whose ID it holds. It keeps each ID for a day, longer than any sender
goes on sending.

### Protocol mismatches

An update does not wait for the clients of the previous protocol. The old
daemon refuses a newer request before running it, so the installed CLI sends it
again until the replacement answers. Daemon controls report the mismatch at
once.

The old daemon refuses it as `updating` only while an update has replaced its
executable, since only then does it restart on its own. A foreground daemon
restarts only when told to. So does a managed daemon whose service starts an
executable that no update replaced, as when the update installed Shoal at
another path. Such a daemon refuses a newer request as a mismatch, which the
CLI reports at once instead of waiting for a restart that will not come. The
first such request tells the user, naming the command that brings the daemon
to the update.

A CLI command that fails with a mismatch after an update replaced its binary
continues from the installed binary. The hand-over happens in one place, after
the command has unwound and restored its terminal. The installed binary runs
the command's resume point:

- The point the command registered, which a command that goes on after a
  change, such as a follow with its cursor or a wait with its remaining time,
  keeps current.
- Otherwise the command's own arguments, while every request the daemon
  answered in its process was repeatable.

A request is repeatable when sending it again leaves the same state: reads,
follows and waits, and changes that are idempotent by design, such as a sync.
Each request method states whether it is, so a plain read or follow survives an
update without code of its own. A command without a resume point fails, telling
the user to run it again. Workers relay to the installed binary on their own.

## Proof that processes ended

The daemon signals a process, and counts it as ended, only on evidence.
[Process tracking](../reference/daemon.md#process-tracking) and
[Survivors](../reference/daemon.md#survivors) say what the user sees and the
waits each check takes.

### Signals

The daemon signals a survivor only after it verifies the PID's birth identity
and that the process belongs to the same user. An acknowledgement cannot
override a visible live process. `shoal stop` asks for one because an
execution without a recorded launch identity cannot be proven ended, even when
nothing of it is visible.

### Exits

A reported agent or command exit first stops its verified processes outside
its process group, so background shell commands do not outlive it. What should
outlive a command belongs in a hook or a demo. Setup instead fails on what it
leaves running.

A reported command exit clears its execution, and lets setup become ready,
only when the marker, child and group evidence shows no survivor and the
environments it needs are readable. A settled empty environment is readable
evidence. A macOS platform binary's is not, since it reads empty when hidden.

### Unreadable processes

The daemon rechecks an unreadable process identity before it treats its view
of the processes as incomplete:

- An identity that has exited or is exiting no longer blocks the proof.
- An inaccessible macOS identity counts as a different process, since it
  cannot be a same-user process Shoal started.
- A process whose exec has not yet published its environment, or that no
  ancestor attributes, is read again within a bounded wait. A short-lived
  helper that launchd adopted while running a platform binary thus stops
  blocking once it exits, or once it runs a program whose environment lacks
  the execution's marker.

A process with a hidden environment takes the attribution of its nearest
ancestor whose environment tells. That reaches through any setuid program the
user started, such as a terminal's `login`, which runs as another user and is
never stopped itself.

An unreadable process counts only against the executions of the workspace it
works in. One that works elsewhere, such as an orphan of a removed workspace,
blocks none, and neither does one whose working directory cannot be read.

Recovery polls incomplete proof within a separate bounded wait, and still
refuses live or unverifiable survivors.

### Processes launchd adopted

A process launchd adopted after its parent exited has no ancestor left to
tell. The daemon therefore remembers, by unique process ID, what the latest
inventory told of each process's owner: an execution or none. It remembers
this while a live process can still name that process as itself or as its
parent.

Inventories take turns, so the latest is the newest. An inference never
replaces a reading of the process's own environment.

An adopted process takes what is remembered for it, or else for its exited
parent. It counts as unreadable only when no inventory saw either with its
owner, as for a parent that exited between scans or before a daemon restart.

### Kernel process records

Inventories read the kernel's process records: `proc_pidinfo` and `sysctl` on
macOS, and `/proc` on Linux. So do the command lines, run times, terminals and
foreground process groups that Shoal shows or checks. Shoal runs no `ps`:

- Stops, waits and status checks read processes often, and each `ps` cost a
  process start.
- `ps` reads more of each process than Shoal needs, while Shoal reads a
  zombie's record once and skips the rest.
- Shoal needs no `ps` installed.

When Linux reports a process group of `-1` in `/proc/<pid>/stat`, Shoal
lists the process with group `0`, meaning no group.

On Linux, a listing and a capture tell this user's processes by the owner
of their `/proc` directory, which is the process's effective user while it
is dumpable and root otherwise. Each reads the costlier status record only
for a process another user seems to run, and for every process while Shoal
runs as root. A listing reads it to find the setuid programs this user
started. A capture reads it to recognize this user's processes that are not
dumpable, as a child is for a moment during its exec.
