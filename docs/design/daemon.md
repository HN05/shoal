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

### Unsent requests

The daemon closes a connection whose request does not arrive within five
seconds, as when a loaded machine stalls its client between connecting and
writing. A client whose write of the request then fails knows that the daemon
never ran it. The client sends the request again on a new connection, up to
three times. When the request sent again finds no daemon, the client reports
the closed connection, as a restart leaves it.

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
changes names the machine and the number its log gave the batch.

`shoal-protocol`'s `Replica` is the one apply for protocol changes. It
keeps the records of a selection by source machine and record key, with
each machine's last sequence number. Machines may each hold a copy of a
record under the same key, such as a thread with parties on both. A
machine's removal or snapshot changes only its own copies. A snapshot
replaces only the records within the selection, and a record that leaves
it is dropped, not removed at its machine. The view and each subscription
apply changes through it. It builds for wasm32, so a client's cache can
apply them too.

A listing shows each record once. The replica merges a thread's copies by
its canonical number. It shows the copy of the machine that holds the
space the thread was opened in, else the copy of the lowest machine ID.
Repositories merge by origin, as
`by_origin` matches them, with each copy's origin from the reader. A
repository without an origin matches no other machine's. Today the view
and subscriptions hold only this machine's records, so no listing merges
yet.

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
4. broadcasts the changes, unless nothing changed.

The view numbers each batch it applies in a sequence of its own, which
starts again with each view. A refresh derives records again from a state
whose sequence number an earlier batch used, so the store's numbers do not
order the view's batches.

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
the journal keeps that event. A write that only forgets events publishes no
batch. The view therefore serializes each such write with its updates and
refreshes the records that name that space before applying another batch.
Listings can run between writes.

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
scoped subscription checks its token once after its snapshot, after each
change of the token's scope record and after each view change, since a
revocation changes no view record. A revoked token ends it. An execution's
disconnect and a grant's expiry change no record, so they end the
subscription at its next check.

A space's log, the open items of repositories and other machines' copies of
the user's alerts are not view records: the log is history, the open items
come from forges and the copies from the hub. A subscription reads them
again after a change and sends what differs. Beside the view's changes, a
subscription that follows open items watches what the agent queue's
listing reads, the inputs of admission and of queued launches' blockers,
since a queued launch's blockers or hold change no view record.

A daemon restart closes a subscription. `shoal_client` then subscribes
again and reports the new snapshot as a resync. Its `LogStream` follows a
log through resyncs and gives each entry once, oldest first, by skipping
the entries of a resync that are no newer than the last one it gave.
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

Workspace setup with its post-setup hook, `pr open`'s push, `merge` and
`unmerge` are operations. The daemon runs each in a worker process of its
own, detached as a queued agent's start is. The work thus goes on when the CLI
or app that asked for it goes.

Every operation starts from its record. The daemon records a preparation, a
merge or an unmerge before its worker starts. An approved push, a move, a move
finisher, a revert and a PR opening start from records of their own.

The registry reserves an ID that counts as running. It uses the record
owner that the daemon supplied at startup to write the ID or claim.
Only after the store commits does the registry return a worker the caller
can start. Starting consumes the reservation, the order and any claim
together. The caller cannot substitute another order.

A failed write or start drops the reservation and wakes its followers.
A restart can leave a recorded ID the daemon does not know even if the
worker never started. The owners recover [approved pushes](permissions.md#the-recorded-push),
[moves](moves.md#recovery), [reverts](forge.md#reverts),
[PR openings](links.md#the-recorded-opening),
[local merges](git.md#recorded-merges) and [unmerges](git.md#unmerge) from
their records.

A client follows an operation by its ID: its typed steps and output as they
come, then a result or a typed failure. The CLI starts and follows operations
through `shoal_client`, as an app does, so the CLI and apps cannot drift.

The daemon keeps an operation in memory until ten minutes after it ends, so a
client follows it again by its ID from any event. A restart forgets it. A
revert, an approved push, `pr open`'s push and PR opening, a
[local merge](git.md#recorded-merges) and an unmerge go on from their
[records](#operations-recorded-in-the-store) under a new operation. The end
of a resumed revert, PR opening, merge or unmerge reaches its caller as an
alert, and an approved push tells its workspace how its request was decided.
A workspace's preparation
[records its steps](spaces.md#recorded-steps), so the next daemon resumes it
in a new operation, and a preparation whose worker is lost goes on in the
same one.

The worker acts with the caller's scope. From the CLI, it also takes the
caller's environment, without the secrets an agent launch exported. The daemon
clears the caller's execution ID and admission marker because the worker runs
outside the caller's process tree. The worker runs tracked executions and
hooks under the same checks as the CLI. What the worker and its processes
write becomes the operation's output.

A scoped process follows an operation of any space its scope reaches. It also
follows one its own space started, whatever became of the space the operation
works in. A move's operation thus stays visible once its space left this
machine and before the hub lists it at its destination.

### Replacing a lost worker

A record owner opts in with `Recorded::start_supervised`. The registry keeps
one operation ID, progress cursor, claim and [exit guard](#work-the-daemon-runs-itself)
through the final outcome. Each attempt gets its own worker ID in the order
and a fresh scope token for the original caller, including the user. The
registry supplies the same authorized environment each time. Other operations
end on worker exit as before.

The owner's `assign` checks the claim and previous worker ID in the transaction
that records the next worker. The first assignment replaces the reservation
ID. The registry starts each worker only after commit. The owner checks the
same binding when applying a step. After commit, before replying, it calls
`Operations::recorded_step` with the advancement or the typed terminal result.
The registry rejects old attempts and keeps the first terminal decision even
if the worker dies before relaying it. Progress reports supply display steps.
A worker's final report alone cannot settle a supervised operation.

On exit the registry drains output, revokes the token and waits for requests
that took the token before revocation. A mutation can finish after its client
disconnects. For local requests with a single reply, the daemon calls the
owner's `answered` before sending the reply. The owner can retain effects
the worker might never report.

The registry then publishes the owner's terminal result if it has one.
Otherwise the owner's `recover` checks the binding and applies the
kind's startup decision to the current record. This includes following the
kind's failure path for a failed step and reconciling effects outside the
request, such as an already published PR. The owner finishes with a typed
result or resumes from the recorded step. Recovery must tolerate another
call before a worker starts.

The registry replaces the first lost worker immediately. Further losses
and failed replacement launches wait one second, then twice as long each
time up to one minute, without a retry limit. Only a recorded advancement
resets the delay, including one the owner records during recovery.
Cancellation interrupts the active worker or wakes the wait. The owner
can finish, continue past the point of no return or resume cleanup.
A cancel during assignment sends the committed binding back to the
owner before launch. The ten-minute retention starts at the final outcome.
A daemon restart still loses the entry and leaves recovery to startup.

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

A full database, filesystem or quota wakes the disk monitor directly from
the store worker. This signal requires no commit.

SQLite runs in WAL mode. Every store connection uses SQLite's `unix-excl`
VFS. It locks the database for the process and shares a heap WAL index
between connections. The index needs no writable file mapping that could
fault when the filesystem fills. Other processes must wait until the
daemon closes the database. The database and WAL still live on disk.
For [live copies](../reference/daemon.md#the-change-log), the daemon runs
SQLite's backup API on a pooled reader. It publishes the completed file
without overwriting an existing destination.

One dedicated blocking thread holds the one reusable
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

SQLite keeps the [change log](#change-log) with its dictionaries, the
[snapshots](#snapshots) and `schema_versions`. Every other piece of state is
a record of a [record kind](#record-kinds), which the store holds in memory
and derives from the log. A table whose rows a migration moved into records
stays, unread and unwritten, while another schema's migration from the
floor still reads it, and goes once the floor passes that migration. A test
in `shoal-daemon` refuses any other table, and any view or trigger, in a new
database.

Only the crate that owns a table's records, and the crate that declares
its schema, name the table in SQL. For the change log's tables that is
`shoal-store` alone, so other crates reach the log through its functions.
`scripts/table_owners.toml` names each table's owner, and CI's
`scripts/check_table_owners.py` refuses SQL over the table anywhere else.
The migration samples, which hold the floor release's rows, are exempt. A
test that needs the store to refuse a write, as a full disk does, imposes
a refusal from `shoal-store`'s `test_support::refusals`.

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

A field that names a party, such as an alert's recipient, records the user
as [space 0](spaces.md#space-0)'s ID, never as none, so a query compares it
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
compiler refuses it inside a read. Both deref to the connection for the
change log, so a function that reads only the log takes the connection and
runs in either. The journal's functions keep the connection, since the
triggers that earlier migrations made call them on it.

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
waits the signals wake, and the subsystem's calls, such as keeping the
versions of a thread's code. `Signals` offers no other wake, so no write path
wakes a wait by hand. Decisions and operations pass follow-ups on, and
never list them themselves. The operation returns them from its
`store.write` and runs them after the commit through the one method of its
service that runs a `FollowUps`. A change that writes another
subsystem's records in its transaction, as completion closes a space's
threads, holds that subsystem's `FollowUps` among its own calls. A writer
records the alert its change causes in the same transaction, through the
alert writer its interface offers, and an alert for another machine as a
[pending notice](hub.md#pending-daemon-notices). A
[refused alert](coordination.md#a-refused-alert-and-a-failed-transaction)
leaves the change to commit, and a store failure rolls it back. Any other
follow-up that writes the store of another subsystem is declared and run
after the commit like the others. A follow-up whose own write has
follow-ups, such as a dependency write that records progress, returns them to
that method, which runs them next. A wake or call that follows no write, such
as a hook's failure notice, goes through the same method.

A write decides from what it reads in its own transaction. A decision read in
one store call and written in a later one, after an `await`, acts on state
that may have changed in between. A writer therefore takes IDs and inputs,
and reads the records its decision rests on itself. It never takes a record, or
a boolean, that a caller checked in an earlier store call.

A precondition that several writers share is a named check over `Write`
that returns a typed outcome, such as `shoal_store::spaces::work` for
whether a space's work is done. A writer whose precondition no longer holds
does nothing when its outcome was already reached, and otherwise refuses,
naming what changed.

A kind's lifecycle is a field of its records, such as a workspace's
`state`, that the kind's `LIFECYCLE` names with the moves it may make. A
writer that moves it reads the record in its transaction and puts the new
state only while the record holds one of the states it moves from. It
reports a `Transition`: the record moved, holds another state or is gone, and
the caller handles each outcome. Fields that change with the state, such as
an error, go in the same put. The commit compares each put's state with the
one its write began from, and refuses a move the kind does not declare. A
new record picks its first state. A value that code recomputes rather than
moves, such as an observed state, is an ordinary field.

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

After SQLite commits and the store publishes the new state, the store
routes the [batch](#the-view) of changed records to interested watches
before replying to the writer. The store indexes interests by kind and
key. Only matching watches wake. A rollback, a put that leaves a record
unchanged and a history entry contribute no keys. Claim waits use
[their own signal](#claims). The store skips claims even in a batch that
also changes other records and routes those other changes as usual.

A loop calls `Store::watch_records` before its first read. It uses
`Interest::all` for a kind or `Interest::one` for a single key. Before
each later pass, `Watch::changed` waits for work and drains it, or the
loop calls `Watch::drain` to take pending work without waiting. The loop
rechecks the distinct keys in `Changes::Keys` against current state.
Changes during the pass stay pending for the next pass. Once a watch
collects more than 512 distinct keys, its next drain returns
`Changes::Rebuild`. The loop then reads all its inputs again. Dropping
the watch removes its registrations.

The owner of a record kind can implement `Route` to map a change to
other keys. For example, a queue entry that moves between spaces can
affect both spaces. The owner supplies the source kind, target kind and
a pure function of the changed key and the states before and after the
commit. The function accounts for both owners and for removals, including
cascades. It runs on the store thread and must do no I/O. The store runs
each registered mapping once per changed source record, then looks up
watches by target key. Both `Interest::one` and `Interest::all` take a
route in place of a kind. The watch receives target kinds and keys.
If a mapping panics, its watches rebuild.

`Interest::in_space` uses the kind's `space` function to route a record
to its space before and after the commit. A kind whose key is already
the space ID can use `Interest::one` directly.

`Interest::declared` follows every kind through the subjects its
`affects` declares for [subscriptions](#the-view). Its `Declared`
mapping turns those subjects into target keys, such as the spaces whose
records show a thread. A consumer that reads most of a space's records
watches this way, so a new kind that declares its subjects reaches it
without another interest. A mapping that finds a kind's subjects too
coarse skips that kind and follows it through a route of its own.

`Interest::space_dependents` routes a record to what depends on its
space in another subsystem. The owner of that dependency implements
`SpaceDependents`, a pure function from a state and a space to target
keys. The owner of the source kind offers the interest, generic over the
dependents, since only it names its kind. For example, the agent queue
supplies the restores queued in a space, and the alerts offer the route
from an alert to them.

The [subscription view](#the-view) keeps its ordered batch stream. No
daemon loop waits for every commit. A test that waits for a condition no
narrower watch names uses `test_support::watches::Commits`, which follows
that stream.

Some passes still read beyond the records a change names, because their
decision spans the machine or because no commit marks what changed:

- Admission weighs every waiting entry against shared limits, so a change
  to any input it weighs reruns the whole policy. Its watch names those
  inputs, and an edit or turn state alone leaves it asleep.
- Each loop reads all its inputs at startup and on `Changes::Rebuild`,
  after more than 512 pending keys or a panicking mapping.
- Timed checks read what time decides without a commit, such as wake
  timers, idle wakes, OOM backoffs, the view's refresh while agents sleep
  and forge polls.

A pass of a background loop, such as the agent queue's, a watch's poll or a
cleanup sweep, reads first whether it has anything to change, and claims
nothing when it has not. An idle daemon thus writes nothing, and what
records work later wakes the loop again.

### Operations recorded in the store

A workflow that takes several steps and must survive a restart, such as a
conversion, a space's move, a workspace's preparation or unmerge, an
approved push, an agent's restart or a repository's move or removal, records
its progress as an operation of its
subsystem's operations kind. A workflow whose steps all fit in one
transaction, or whose loss on restart changes no outcome, keeps none. A
record of something finished, such as a removed space, keeps a kind of its
own.

`operations_kind!` declares an operations kind once: its subject, a record
of a kind such as a space, a removed space's record or a hub's machine, the
operation's kind, its state, the claim of the step that runs, its record and
when it was created. Kinds and states are values its
[closed sets](#closed-sets) decode, so a new workflow or step adds variants
in code and no migration. An operation goes with its subject, and the
release of its claim clears the claim. The kind numbers its operations from
a sequence of its own, which never gives an ID again, so a step that
outlives its operation never speaks for the next.

Each operation's kind declares its states and its moves with
`operation_lifecycle!`, and its state changes only through that
[transition](#transactions). A kind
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

### Record kinds

A record kind is declared once with `stored_record!`. It names its key, the
space its records belong to, its references, its unique indexes, its
lifecycle and the indexes its queries read. Every other value lives in the
record, which the log keeps as MessagePack with named fields. A new field,
or a query by one, then needs no migration: a query by a value no index
names reads the kind's records and filters them in Rust.

One crate owns each kind and alone writes its records. The kind's writer is
a type only the owner makes, which every put and remove takes, so for a kind
of the owner's own schema the compiler keeps other crates from writing the
records. Other crates change them through the owner's operations, reached
directly, through an [interface](#interfaces) or through a `Records` method.
A record that goes with another refers to it with a reference that cascades,
and the store removes it, as [Invariants](#invariants) says.

A kind that other schemas' kinds refer to lives in core, as a space or a
claim does, while another crate may own it. Its declaration then makes the
writer public, and `scripts/record_writers.toml` names its owner. CI's
`scripts/check_record_writers.py` refuses the writer anywhere but in the
owner's code and in `shoal-store`'s test-support seeds, through which other
crates' tests record such kinds. A kind that stays in core for another
schema's sake keeps only its key and the fields those schemas read. The rest
is a record of its owner's schema, keyed alike and gone with it, such as a
thread's record beside its number.

A record is a type its owner's crate owns, never a protocol type written
whole, so a change to the wire or to `--json` output leaves the store alone.
It keeps nesting a protocol type whose shape is the one to store, and its pin
then decides any change there. The hub's link messages are the exception:
the hub keeps them as sent, with the release that wrote them, as
[the hub](hub.md#what-the-hub-keeps-as-sent) describes.

The declaration's test pins the record's schema and samples in golden files
under its schema's `tests/fixtures/records`, as `<kind>.kind`, beside the
[migration sample](#migrations) that proves them. The journal's events are
pinned the same way as `log.journal`, and so is each JSON column of a table
that migrations still read, as `<table>.<column>`, until the table goes.

### Schemas

A schema is the record kinds one crate owns, with their migrations and the
pins of their records. A subsystem crate declares its schema and keeps all of
it in its own directory, so a change to one schema conflicts only with
changes to the same schema. `shoal-store` declares the type and keeps the
core schema: the log's tables, `schema_versions`, and each kind that another
schema's kinds refer to. So does each kind that `shoal-store`'s shared reads
or seeds, or the code or tests of a subsystem that does not run its owner's
service use, since tests open only the schemas of the services they run.
`shoal-daemon`, which opens every schema, uses any kind. Every kind outside
core belongs to the schema of the crate that owns it.

A kind refers only to kinds of its own schema and of core. A migration
writes only its own schema's tables and the [change log](#change-log), which
keeps every schema's records and history, and reads core as core's
migrations left it. Tests in `shoal-daemon` over every schema refuse a
reference or a write across schemas.

`shoal-daemon-base` declares a schema too. Every subsystem runs its code,
so every subsystem's tests open that schema, and a subsystem's code may
read its kinds.

The daemon passes the store every schema. A subsystem's tests open a store
with core, their own, daemon-base's and that of each other service they
run, such as coordination's for `shoal-spaces`. They run the checks of
`shoal-store`'s `test-support` on their schema with `schema_tests!`.

### Migrations

Shoal makes its earlier versions no compatibility promise, and the store
migrates only from its floor, as [AGENTS.md](../../AGENTS.md#compatibility)
states. Opening the store therefore migrates it, rewriting what it holds into
the shapes this release reads.

The store records each schema's version in `schema_versions`. Opening it
migrates core first, then each other schema in the order the daemon lists
them. When another schema moves rows from a core table into records, core
keeps the table until the other schema's floor includes that migration.
Otherwise core would drop the rows before the other schema reads them.

A new database takes each schema's generated schema in one step,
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

Each pinned kind also has a migration sample beside its pins: rows in the
shape the tables it came from held at the floor, or at the migration that
created a newer table, or the log entries of a kind that came without a
migration. A test migrates a database to that version, inserts the rows,
applies the remaining migrations and the upgrade of the records, and
requires the kind to hold its golden samples. A pinned column's sample works
the same way. Rows of a shape that a later migration first allowed, such as a
kind its `CHECK` added, follow a line `-- At <schema> migration N`, and go in
once the database reaches that migration. Rows after a line
`-- In another database:` go into a database of their own, so a table that
holds one row, such as the machine's pause, still holds each sample. A
change to a record's shape
therefore fails its pin, and once the golden files are written anew, fails
that test until a migration rewrites the old rows. A new sample needs its
row in the migration sample too.

Another test keeps the kinds the schema lists, the pinned kinds and those
with a migration sample one set, so every kind has its pin, and does the same
for the JSON columns of its tables.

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
floor's shape. A migration then drops each table that only the deleted
migrations read.
[After an update](../reference/install.md#after-an-update) names the floor's
release.

### Change log

The change log, the `log` table, is an append-only record of changes in one
sequence. Its state entries are the source of truth of the
[records the store holds in memory](#live-state), and its history entries
keep the journal, agents' edits and usage.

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

`shoal daemon dump` prints the log's entries, as
[the change log](../reference/daemon.md#the-change-log) describes. It is a
daemon request, so the CLI never reads the store, and an agent's dump passes
the daemon's check of its [`read_store` permission](permissions.md#actions-a-key-governs).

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
`&State`. A clone shares what neither changes, so a reader keeps a
consistent version for as long as it holds it.

A function that reads the log and records in one snapshot takes a `Read`:
the connection with the records of the commit its transaction reads.
`Store::read` hands one over, built on the store's thread, which publishes
each write before it runs the next operation. `Write::read` hands one over
the write's own changes so far. A read of records alone takes
`Store::state` and does not queue.

### Writes

Writes stay serialized on the store's thread. For each write, the thread:

1. begins the SQLite transaction and an overlay over the current state;
2. runs the operation, which reads the records through `Write::state` and
   changes them with `Write::put` and `Write::remove`;
3. expands cascades and checks the invariants;
4. appends a state entry for each record the write changed, with the
   history entries the write appended, and commits them;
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

Replay checks nothing, since it trusts the log. A test build checks that a
replay of the log from the latest snapshot matches the live state, and that
the indexes it kept match indexes built from the records. Each snapshot it
takes gets a full replay. A commit that changes records gets a check of what
it changed: the indexes of each kind it touched, and its state entries, read
back from the log and applied to the state it began from. A store's first
state is a replay of the log, so these checks together cover every state it
publishes, at a cost that follows the kinds each commit touches rather
than the whole store.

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

SQL migrations commit before the store saves the upgraded snapshot. Before
advancing SQL, the store checks that the latest snapshot's kind versions
meet their schema floors. If the versions fall below the floor or the log
holds state entries without a snapshot, the store refuses the upgrade
unchanged. The release that began an interrupted upgrade can then finish it.

When the latest snapshot lacks a kind, or holds one at an older version of
its schema, the store opens as an upgrade:

1. It loads the snapshot and replays the tail without decoding records.
2. It decodes each record as a dynamic MessagePack value and makes the
   record edits of each later migration of its schema, which a
   `Step::Records` declares: renames and drops of fields, renames of their
   values, and Rust that rewrites what fields cannot.
3. It makes the records of each new kind that a migration derives from the
   other kinds' records, once those edits ran, so the derivation reads them
   in this release's shapes.
4. It writes the result as a new snapshot.

Only then does the release decode records into its types, so no release
decodes another's record shapes. A migration that moves a table into a kind
appends a record for each row, in the kind's shape at that migration, and
drops the table once no other schema's migration from the floor reads it.

Each kind keeps its pin and its migration sample, as
[record kinds](#record-kinds) say. The sample's rows go into the tables the
kind came from, and the test runs them through the migrations and the
upgrade.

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
nothing: it rewrites what the store holds and changes no space.

A kind may derive the events of its own changes instead: its `change_event`
builds a put's event from the record the write began with and the one it
leaves, and its `removal_event` builds a removal's, as
[Invariants](#invariants) says. The kind's owner thus journals every change
the kind makes, a cascade's included, where its crate's tests cover it. No
current schema has a trigger. The triggers that earlier migrations made called
functions the store registers on each of its connections, which keep building
their events until the floor passes the migrations that dropped those
triggers. A migration runs with functions of the same names that record
nothing. The store's journal code builds every event from Shoal's types and
appends it. No SQL builds an event. Readers select events by their entries'
space, kind and time, and decode only the bodies they select.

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
Shoal's log. Shoal's own events belong to no space. Reading Shoal's log is a
read of space 0, whose subtree is every space, so a caller reads the whole log
or none of it, never a filtered part. A child's creation and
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

Each space keeps its own events so a busy space cannot push out another's
history. A restore brings back the space's full log.

The transaction that deletes a space records its ID, repository ID if any
and deletion time in `journal_retention`. This record survives removal of
the restore record and repository registration. A returning space clears
the record. Its next deletion starts a new period. To initialize the record
for an absent space, the migration reads its latest removal by sequence,
or its latest event if the journal has no removal.

Each cleanup pass selects expired journals from a snapshot of live state.
It reads the current retention once per registered repository and uses the
global retention for the rest. Selection reads no journal history and holds
neither the store worker nor the view lock. A live space, a restore record
or unexpired files keep the journal. Cleanup also waits for pending file
removals, which can still append events. Those events leave the deadline
unchanged.

Each write checks that the same deletion still qualifies. It removes a
bounded batch of rows and blocks, taking the last sequence of a whole block
from its header for followers. The deletion record stays until no events
remain, so a restart can resume expiry. The final write clears that record,
the journal bound and the record of whether an agent started in the space.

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

The old daemon refuses it as `updating` only while it will restart onto its
replaced executable once its work allows. A foreground daemon restarts only
when told to. So does a managed daemon whose service starts an executable
that no update replaced, as when the update installed Shoal at another path.
Such a daemon refuses a newer request as a mismatch, which the CLI reports at
once instead of waiting for a restart that will not come. The first such
request tells the user, naming the command that brings the daemon to the
update. The CLI shows the reason the daemon gives with each mismatch.

While a [rollout's stage](distribution.md#automatic-updates) holds the
restart back, the daemon refuses a newer request as `update_held_by_rollout`.
The CLI waits for that restart as long as a stage may last, plus its usual
wait for an update. Once the switch leaves the daemon to drain its work, its
`updating` refusal starts a new wait.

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

A Linux inventory opens one process directory at a time. Linux keeps the
directory handle tied to that process even if another process takes its PID.
The inventory reads the owner, start time, parent and environment through
that handle. It keeps only Shoal's markers. A nonempty environment without
markers needs no further reads. An empty or unreadable environment still
needs the [exit and exec checks](#unreadable-processes).

The inventory checks a matching process's identity again before returning
it from a marker scan. [Signalling](#signals) always uses a fresh check.
