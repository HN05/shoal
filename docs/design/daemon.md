# Daemon

One daemon owns a state directory. It decides which requests may run,
serializes changes and recovers work after a crash. For service commands
and recovery instructions see the [daemon reference](../reference/daemon.md).

## Composition

Put a decision in the subsystem that owns the records it changes.
`shoal-daemon` wires the services together in `Manager`. It handles
dispatch, scope and target checks, connections, startup, shutdown and
ordering across services such as the cleanup sweep.

Use `shoal-daemon-base` for shared daemon facilities such as callers,
claims and signals. `shoal-store` owns persistence and shared reads,
including walks of the space tree within a transaction.

## Interfaces

The consumer declares one `#[interface]` trait per provider capability.
Expose one provider operation per method and combine calls in the consumer.
Use a `Daemon` accessor for service calls and a `Records` interface for
access inside the consumer's transaction. `Manager` implements both.
This lets a subsystem build and test without pulling in its providers.

The generated `Absent` implementation panics on use in tests. Supply a
stand-in even for an empty answer if the test relies on that answer.

## Host readings

The daemon receives one `HostReadings` at startup and takes memory, load,
disk space, power, presence, battery and default container engines from it.
Tests get a fixed host with room for everything, whatever their
configuration says. A test that needs a reading supplies it. Its memory
reading never changes, so starts don't wait for it to catch up.

`SHOAL_TEST_FIXED_HOST` gives a daemon process the fixed host. Only debug
builds heed it. Such a daemon also takes no sleep inhibitor and leaves the
work slice's memory cap alone, since both act on the machine.

Keep a raw probe behind `HostReadings`. `scripts/check_host_readings.py`
finds code that reads the host and requires an entry in
`scripts/host_readings.toml` saying what a fixed host answers.

## State directory

Keep writable state separate from the executable so upgrades leave it
intact. Only Shoal manages these files. Put files people or agents edit
in a marked directory in the repository or under `root_dir`.

## Connections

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

Reserve separate capacity for single replies and long-lived connections.
Status and daemon controls need neither, so an operator can still inspect
and stop a saturated daemon. Refuse excess requests promptly. For some
reconnecting clients, closing without a reply lets them retry instead.
One method holds at most half the request slots, so many clients sending
the same request leave room for every other.

Close a connection that sends no request within five seconds. A failed
request write can be retried because the daemon never received a complete
frame. Losing the reply is different. A hangup cancels a read, but a
mutation can still commit. See [reports sent again](#reports-sent-again).

### Subscriptions

Listings and [subscriptions](../reference/apps.md#follow-changes) share
a view of protocol records. Keep those records separate from private
storage types. [`Replica`](../../crates/shoal-protocol/src/subscriptions/replica.rs) applies updates by source machine
and key. A snapshot replaces only the selected records from its source.
Leaving a selection says nothing about deletion at the source.
Repositories merge by the origin each copy's machine recorded, and one
without an origin matches no other machine's.

#### The view

The daemon maintains an unscoped view. Declare everything a record change
can affect in its kind's `affects`. For example, a rename affects every
record displaying that name. Check both sides of a change so the former
owner of a moved record also gets an update.

For each committed batch derive affected records from that batch's state
and compare them with the view. Broadcast only differences. Each view
numbers the batches it applies in its own sequence, under a log ID it takes
when it starts, so a replica never resumes from a batch an earlier view
numbered. A refresh can reuse a store sequence number, so a replica
cannot use store numbers to order view updates. The hub link
[pushes](hub.md#pushing-records) the batches that change a state record to
the hub's replica, and keeps the latest to resume from when the link opens
again. The view holds only this machine's records. The daemon offers the other
machines' beside it, from [its replica](hub.md#each-machines-replica) of
them.

Rebuild after falling behind. Test builds compare incremental updates to
a full derivation to catch missing dependencies.

Account for changes without a record write too. Time and configuration
affect sleeping agents, so refresh them periodically with consistent
inputs. Expiring a removal event can erase the only remaining space name.
Serialize that expiry with view updates and refresh references to the name.

Filter the snapshot and subsequent changes by topic, scope and permissions.
Reconcile against what the caller received if its reach changes or it misses
updates. Recheck tokens independently of view records because revocation
may change none. End the subscription on revocation. Read history, forge
items and remote alerts from their own sources.

On restart `shoal_client` subscribes again and delivers a fresh snapshot.
`LogStream` skips entries through the last delivered ID to avoid duplicates.

## Blocking jobs

Run file access and other blocking work on Tokio's blocking pool, so a
stalled volume holds no runtime thread. Most requests submit several short
jobs, so a burst of requests starts many threads.

Each thread has its own mimalloc heap, with pages for every size class it
allocates, and returns them only when it exits. Tokio wakes the thread that
has waited longest, so a little traffic reaches every thread before its idle
timeout and none exits. The daemon therefore retires idle threads after
100 ms instead of Tokio's 10 seconds. About as many threads stay as jobs
arrive within the timeout. The pool keeps Tokio's limit of 512 threads,
since a job may wait for another and a low limit could leave both waiting.
[Measure the memory kept after bursts](../profiling.md#memory-after-bursts)
before changing either.

## Log

Send diagnostics to stderr through `tracing`. Dropping an unwritable line
must leave the task running, especially during disk exhaustion. Use the
[journal](#journal) for durable events.

## Slow record

Time active work rather than the lifetime of a connection. Count each
execution event separately and measure steps for open-ended requests.
Keep per-task totals and the slowest steps in memory. A background pass
needs its own timing context. Distinguish waiting for a gate or store
thread from holding it so [slow work](../reference/daemon.md#slow-work)
reveals contention. Name the work that holds what a unit waits for, both in
the log and in `shoal view` of its space, since the holder is often unrelated
to whoever asks. Attribute work to its space for access checks.

Keep a gate's acquiring operation with its guard, which may pass to a
different task. After a minute log both operations and show the live wait
alongside the slow record. Keep polling the same acquisition so reporting
never costs a waiter its place. Scope a wait to the waiter and show only
the holder's operation name or acquisition site across scopes.

## Operations

Run work such as setup and merges in detached workers so closing a client
doesn't interrupt it. The registry reserves an ID that counts as running.
Commit the owner's binding before launch. Consume the reservation, order
and claim together so the caller cannot substitute a different operation.
On failure release the reservation and wake followers.

Preserve the caller's scope. Strip exported agent secrets, execution ID
and admission marker from the CLI environment because the worker runs
outside the caller's process tree. Apply normal execution and hook checks.

Clients follow progress, output and results by ID within their scope.
They can also follow work their space started even after a move. Progress
expires ten minutes after completion and disappears on restart. A
[durable operation](#operations-recorded-in-the-store) can survive even
when the daemon crashed between commit and launch. Recover from its record
under a new registry ID.

### Replacing a lost worker

The [worker loss model](../../crates/shoal-daemon-base/specs/worker_loss.qnt)
checks how replacement interacts with cancellation and committed results.

For `Recorded::start_supervised` keep the operation ID, progress cursor,
claim and exit guard across attempts. Give each attempt a fresh token and
worker ID. Verify the claim and previous binding when assigning the worker,
and the current binding on every step. Publish committed steps through
`Operations::recorded_step`. Only the owner's terminal decision settles
the operation. Ignore stale attempts.

On worker exit drain output, revoke the token and wait for requests already
using it. A disconnected mutation may still commit. Preserve effects in
the owner's `answered` callback before sending the reply.

Publish a committed result if available. Otherwise run the owner's
recovery decision against the current record. Reconcile external effects
such as an already published PR before retrying. Recovery itself may run
twice before launch. Replace the first loss immediately, then back off
until recorded progress. Cancellation interrupts a worker or a retry wait.
Return a binding committed during cancellation to the owner before launch.

## Store

SQLite runs in WAL mode with `unix-excl`. One blocking thread serializes
writes on its own connection. Up to four reads run beside it on query-only
connections, which keep reads from becoming writes, so a write that waits
for the disk holds up no read. A full store wakes the disk monitor without
requiring another successful write. Shutdown waits for every connection to
close.

SQLite's locks let every connection of one process in, so a store holds a
lock on a file beside the database and refuses a database that another live
store holds, in the same process too: the second store's commits would leave
the first one's records behind its log.

A commit waits for no sync (`synchronous=NORMAL`). Only a checkpoint syncs,
on the commit that brings the log to 1000 pages. A daemon crash loses no
committed write, since the operating system holds the log. A crash of the
operating system or a power loss can lose the commits since the last
checkpoint, though never part of one. An effect that a lost commit started,
such as a created worktree or an opened PR, can then remain without its
record. That is the price of commits that do not wait for a busy disk.

Call `Store::sync` before an effect that must not outlast its record. It
waits until every earlier commit is on the disk, off the store's thread.
A lost record would otherwise cost the only copy of someone's files.
`Spaces::checkpoint` calls it, so its callers may overwrite or delete what
the checkpoint keeps. So do deleting a worktree, claiming an imported space
at the hub, answering a machine that sent a checkpoint and moving a
repository's directory.

### Spaces

`shoal-spaces` owns separate core records for spaces and worktrees.
Follow [worktree access](spaces.md#worktree-access) and the space's
working tree ID. A space can read another tree without working there.
Use [space 0](spaces.md#space-0) for the user so recipients and tree
queries follow one path.

### Transactions

Pass IDs and request inputs to a writer. Read every precondition inside
the immediate transaction that writes the result. A prior read can be
stale by the time the writer runs, especially after an `await`. Share
typed checks over `&Write`. If another writer already achieved the result,
do nothing. Otherwise refuse a lost precondition and say what changed.

Use a single write for changes that must succeed or fail together. Split
independent outcomes, such as deliveries to different spaces, so one
failure cannot undo the rest. `Store::write` commits on success and rolls
back on failure. A caller managing its own transaction must explicitly
commit or lose the changes.

For a lifecycle transition read the current record, require a permitted
source state and write the new state and related fields together. Handle
all `Transition` outcomes, including a missing record or a different
state. Commit also checks the transition against the kind's declaration.

### Functional core

For new code and when touching existing paths, separate the decision from
the I/O. This gives tests and [Quint](states.md#the-spec) the same boundary.

1. Read a consistent snapshot inside the transaction. Supply any clock
   reading or sample as data. The decision takes no locks and does no I/O.
2. Pass the snapshot and event to a pure function. Apply its changes
   through the owners' writers. Keep slow I/O outside the transaction.
3. Record required effects before committing. For example, write an alert
   with the change or persist a [pending notice](hub.md#pending-daemon-notices)
   for another machine. A [refused alert](coordination.md#a-refused-alert-and-a-failed-transaction)
   permits the change to commit. A store failure rolls it back.
4. After commit run the writers' `#[must_use]` `FollowUps` through the
   service. Carry nested writers' follow-ups through too. A subsystem that
   cannot name another's type holds its follow-ups as `ForeignFollowUps`
   and hands them back to that subsystem's interface. Centralizing
   wakes and calls in the writer keeps every path consistent. Recheck
   external facts such as process identity immediately before acting.

Ask what a crash between commit and delivery would change. A cleanup wake
can live in memory because the next sweep recovers it. If losing a step
would change a visible or modeled outcome, persist it. Treat its result
as another event and make repeating the step safe even if the effect
succeeded just before a crash.

### Claims

A single transaction already orders conflicting writes. Across I/O, use
the existing lifecycle reservation or take a stored claim before starting.
Acquire all subjects together to avoid deadlock. Where work under a claim
calls an operation that takes the same one, pass an authority that names the
claim, so the store can check which subjects it covers. Shared claims coexist,
exclusive claims exclude all others. Keep gates for external effects such
as Git and for coordinating exits.

Subscribe to release signals before checking availability to avoid losing
a wake. Skip the write while a conflict remains, then check again inside
the transaction. Release clears references to the claim. Retry a failed
release even after returning the operation's error or waiters could stall
until restart. Startup releases claims belonging to earlier daemon runs.

### Announced changes

Register `Store::watch_records` before the first read. On wake, drain
pending keys and recheck current state. Changes during the pass remain
pending. Read all inputs initially and on `Changes::Rebuild` after overflow
or a failed mapping. Skip claims and writes when a pass finds no work.

The store routes changed keys after publication and before replying.
Rollbacks, unchanged puts and history alone supply no keys. Claims use
their own signal. Select a kind or key directly, follow declared subjects
with `Interest::declared` or supply a pure `Route`. Account for former
owners and cascades as well as new owners. Routes run on the store thread.

Use timers for changes without commits and the ordered batch stream for
[the view](#the-view). A targeted wake can still require a full decision,
as admission weighs all contenders against shared limits.

### Operations recorded in the store

Use `operations_kind!` for multi-step work that must survive restart.
Tie it to its subject, use a never-reused ID so a late result cannot
advance a successor, and declare allowed moves with `operation_lifecycle!`.

Commit the next state and this daemon run's step claim before each effect.
A restart frees the claim and the owner resumes from the recorded state.
Reconcile an uncertain result before repeating the effect. Model cancel
as an event. Define the point before which the operation undoes its work
and after which it must finish.

### Record kinds

Declare a kind with `stored_record!`. Specify its key, space, references,
indexes, lifecycle and dependencies for the view. Only its owner constructs
the writer needed for a put or removal. Other crates call the owner's
operations. Declare whether a reference blocks deletion, cascades or
clears. The store records each resulting change separately for readers.

Keep kinds in the owner's schema. References may target that schema or
core. For a kind shared across schemas, put only the shared fields in core
and keep private data in a dependent record with the same key. Register
the owner of a public core writer in `scripts/record_writers.toml`.
Use store test seeds for other crates' fixtures.

Keep stored types independent of wire and JSON formats so a presentation
change needn't rewrite the database. The [hub](hub.md#what-the-hub-keeps-as-sent)
keeps some messages exactly as sent.

### Migrations

Pin each kind and its samples under `tests/fixtures/records` in the schema's
crate. Change the migration sample as well as the pin. `schema_tests!`
checks that upgrading historical data produces today's samples. Replacing
a golden file alone cannot show that existing installations will upgrade.

Add the next migration in the owning schema. Use `Step::Records` for
stored records, `Step::Fields` for field edits in stored columns or log
history, and Rust for transformations that need more context. Migrate
only the schema's own tables and its data in the shared log. Core runs
first, so retain any core source table until every dependent migration
has passed its [floor](../reference/install.md#after-an-update).
Use `scripts/renumber_migrations.py` when rebasing competing migrations.

Before advancing SQL, check schema versions and snapshot floors. Refuse
unsupported versions, unknown schemas and state history missing its
required snapshot. SQL can commit before the upgraded snapshot exists.
Use the snapshot's kind versions to resume an interrupted upgrade.

Replay the tail as raw values, apply edits to dynamic MessagePack, then
derive new kinds from the upgraded data. Save the replacement snapshot
before relying on current Rust types. This avoids decoding old records
as if they already had the new shape.

### Change log

SQLite assigns one increasing sequence across state, journal, edit and
usage entries. State entries replace a whole record or remove a key.
Only these rebuild [live state](#live-state). History shares the commit
and cursor, so a reader filtering by class must expect skipped numbers.

Named MessagePack fields let migrations and [dumps](../reference/daemon.md#the-change-log)
read bodies without the original types. Keep compression dictionaries
by ID in the database. Pack older history by space, class and day while
preserving headers and sequence numbers so retention and replay still work.

### Live state

Choose the read that keeps the inputs consistent.

- For records alone, `Store::state` returns a shared immutable version
  without queuing. Hold that version for the entire read.
- For records and history together, use `Store::read`. Its `Read` pairs
  a query-only transaction with the corresponding record version. A commit
  reaches SQLite before its records are published. A read that meets one in
  between runs on the store thread instead, behind the write.
- Inside a write, `Write::read` includes changes made so far.

### Writes

Start an overlay on the published state. Apply puts and removals, expand
cascades and validate the result. Append state changes and history in
the SQLite transaction. A record restored to its original value needs
no state entry.

Commit before publishing the new version and sequence. Publish before
replying so a subsequent read sees the write. A rollback publishes nothing.
A read sees no write that still waits in the queue, except one from
`Store::try_queue_write`, which nothing waits for.

### Invariants

At commit check references and unique indexes on the resulting state
and compare lifecycle moves to the starting state. Expand cascades and
reference clears before validation. A failed check rolls everything back.
Replay trusts committed entries. Test builds check replay against live
state and compare incremental indexes with rebuilt ones.

### Snapshots

Encode a published state off the store thread. Save all parts, the state
sequence and schema versions together, replacing older snapshots in one
transaction. Startup loads the latest snapshot and replays later state
entries. Prune a state entry only after 24 hours and only once a snapshot
covers it. Otherwise a crash could erase the only copy of a committed change.

## Journal

Journal a change in its transaction, using one event shape for every space.
Keep context that can disappear, such as the parent at removal. If a change
requires context from the tree, the writer records it. When the before and
after records suffice, derive it in the kind's `change_event` or
`removal_event` so cascades are covered too. Migrations rewrite history
without emitting new events.

[Space logs](../reference/log.md) filter this journal. Keep facts needed
on every pass in live state, such as whether an agent ever started.
Otherwise scheduling would depend on how much history remains.

### Journal retention

The [journal model](../../crates/shoal-store/specs/journal.qnt) checks
that expiry racing a restore cannot erase protected history.

Expire each space independently so a busy space cannot evict another's
history. Record deletion time and repository with deletion, even for
task spaces. A return clears the deletion record. A later removal starts
a new period.

Select candidates from live state using repository retention where still
registered and global retention otherwise. A restore record, unexpired
files or pending file removals keep the journal. Late events leave the
deadline unchanged.

Recheck the same deletion in each bounded write so a restore can stop
expiry. Track the last removed sequence for followers, including whole
blocks. Keep the deletion record until the last batch so startup can
resume. See [retention limits](../reference/log.md#retention) and
[gap recovery](../reference/log.md#gaps).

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

A signal alone cannot distinguish restart from shutdown. Accept the
service's exit request before checking the release so even a newer CLI
can tell the old daemon to detach wrappers for restart or stop work.
SIGTERM is the fallback for an unresponsive daemon and follows shutdown
rules. See [daemon restarts](../reference/daemon.md#daemon-restarts).

### Work the daemon runs itself

Workers, setup and merges can hold daemon gates. Drain them before
entering the service manager's stop timeout. Block new work that could
prolong the drain, but keep serving existing agents. Release the hold
if the wait is interrupted. A suspected hang alone never authorizes a
forced stop. See [wait options](../reference/daemon.md#work-the-daemon-runs-itself).

A managed stop waits for the ownership lock before removing the job so
an older service timeout cannot cut the drain short. Keep workers in
[separate scopes](execution.md#systemd-scopes) where available so removing
the service after daemon exit leaves detached work alive.

## Updates

A managed daemon watches the stable executable path recorded at startup.
Replacement holds back new work while existing operations drain. If only
requests and background passes remain for five minutes, lift the hold so
one hung request cannot block the machine. A preparation that waits for a
cache's warming starts without it, because the held warming cannot run. One
that waits for a blocker counts as no work, because the next daemon starts
it. The daemon keeps its lock and
listening socket across exec so queued requests reach its successor.

Keep a request active through writing the reply. For streams count only
active writes so idle readers cannot prevent an update. Resume reads from
their cursors and waits with the time remaining.

### Reports sent again

A crash after commit but before acknowledgement leaves the sender unsure
whether a report took effect. Give the report a stable sender-generated
ID and retry until acknowledged within its delivery window.
[`apply_once`](../../crates/shoal-store/src/applied_reports.rs) records
the ID in the same transaction as the change. Keep IDs for a day, longer
than the retries, so a lost acknowledgement cannot apply a report twice.

### Retry policies

Once repetition is safe, choose the delay in a named `backon` policy.
Use [`shoal-retry`](../../crates/shoal-retry/src/lib.rs) to drive it.
A name makes the initial wait, growth and cap reviewable together and
keeps timing arithmetic out of the recovery decision. For a persisted
attempt number use a deterministic policy with `delay_before`.

When many clients lose one daemon or hub together, identical delays
synchronize their next attempts. A restart then faces another burst on
every retry. Add jitter as [wrapper reattachment](../../crates/shoal-workers/src/execution/link.rs)
does. Some clients, including queue holds, still sleep for a fixed interval.
[#5346](https://git.henriknordvik.com/HN05/shoal/issues/5346) tracks the
remaining conversions and enforcement.

### Protocol mismatches

Reject an incompatible request before running it. Report `updating` only
when the daemon expects to restart onto a replaced executable. A foreground
daemon or an unchanged service path needs operator action. Daemon controls
report mismatches immediately. A [rollout](distribution.md#automatic-updates)
can delay restart with `update_held_by_rollout`, which has its own wait
before the normal update wait begins.

When the installed CLI changed, unwind the command and restore the terminal
before handing over to it. Use the command's registered resume point,
such as a follow cursor. Replay original arguments only if all answered
requests were repeatable. Otherwise fail and tell the user to rerun the
command. A protocol change cannot justify repeating an uncertain mutation.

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

An exit report proves only that the reporting command ended. Stop verified
descendants outside the group as well, except for setup, which fails
verification if processes remain. Keep the execution unknown until child,
group and marker evidence rules out survivors. A missing launch record
requires acknowledgement even when nothing is visible.

### Unreadable processes

Ignore exiting processes. Retry within a bound while exec may still be
publishing an environment. A settled empty environment is evidence, but
macOS platform binaries can hide theirs. Follow the nearest readable
ancestor through intervening processes, even a setuid program that Shoal
must never signal. An unattributed unreadable process blocks proof for
the workspace it works in. A timeout cannot prove it exited.

For launchd orphans, keep the last attribution of the process and its
exited parent by unique identity. Serialize inventories so an older scan
cannot overwrite a newer one. Prefer the process's own readable environment
over inference. After a restart that memory may be gone.

On Linux read ownership, birth, parent and markers through one open
`/proc` process directory. The handle stays tied to the original process
even if the PID is reused. Check status when directory ownership could
mislead, including during exec. Recheck identity after a marker match
and again before signalling.
