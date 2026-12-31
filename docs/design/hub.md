# Hub

The hub decides **where** a space runs. Its machine decides **what**
happens there. A disconnected machine can keep working, so a missing
reply proves neither that a request failed nor that a space stopped.

- For routing, start with [ownership](#one-machine-per-space) and
  [caller identity](#vouching-for-callers).
- For recovery, distinguish [moves](moves.md), [hand-over](#hand-over)
  and [takeover after going dark](#takeover-after-going-dark).
- For scheduling, see [placement](#placement) and [the pool](#the-pool).
- For setup and troubleshooting, see [Network](../reference/network.md).

## The hub role

One ordinary daemon acts as hub and still owns its local spaces. There
is no failover or chaining. Members open persistent outbound links and
spread reconnect attempts with random backoff. Only the hub needs a
reachable address. Pairing assigns stable IDs so a rename cannot redirect
work.

## The link

The hub's listener serves HTTP/1.1 and HTTP/2 on one port, so a proxy in
front of it may speak either. It listens on loopback by default and handles no
TLS. A tunnel or proxy in front of it provides TLS. A connection sends its
first request within 30 seconds or ends, whichever protocol it speaks.

The link is a WebSocket upgrade over HTTP/1.1. It is one long connection, so
HTTP/2's streams gain it nothing.

TLS can end at a proxy. Authenticate peers and protect record contents
independently of that proxy.

- The hub and each member hold Ed25519 keys of their own, which pairing
  exchanges.
- On every link, both sides sign a transcript of the other's nonce and an
  X25519 exchange. The exchange's keys then encrypt and authenticate each
  numbered record.
- A joiner proves its pairing code by an HMAC of that transcript instead of
  sending it.

So a proxy can neither pose as a side nor use a code. Nor can it read, change
or replay a record.

The hub may refuse a link before it can seal a frame. That refusal arrives
unauthenticated, so a member never takes it as final. A revocation counts only
when it arrives sealed. A revocation never races an admission, as
[Claims](#claims) says.

The link's opening, a refusal the hub sends before it seals its side, and a
member's proof of its key in answer to a refusal of its version, stay JSON, as
a text message or a line. They are the only messages two releases must both
read: a refusal's version drives a member's update, and the proof tells the
hub the member is back. A refusal sent once the hub sealed its side goes
sealed, as the rest of the handshake does.

### Layers

WebSocket or [command transport](#joining-through-a-command) carries the
handshake and then sealed records. Run yamux inside the sealed stream
to protect stream IDs and control frames too. Drive it independently of
request handling. Waiting for a slow consumer in the link task would
stall every stream.

Bound concurrent opens and let callers wait within their deadlines.
Allow headroom at the receiver because closes can cross in flight.
Per-stream windows and small writes let interactive traffic interleave
with package transfers. All streams still share one TCP connection on
a WebSocket link.

### Calls and streams

Either side can open a stream for a call. The reply and any subsequent
data share that stream. Duplex callers can upload after the call. The
hub relays chunks without decoding them and lets each reader's window
limit the writer.

- Check lengths before allocation and bound decompression too. Messages
  can hold 256 MiB and chunks 64 KiB.
- Require an explicit end frame in each streaming direction. A reset
  or truncated frame must never look like a complete package. Drain
  abandoned reads while the opposite writer still needs the stream.
- Report an interrupted write as failed. Reset on a partial frame or
  a stalled reply or end frame. A link failure also fails pending opens.
- Hold daemon operations through reply delivery and stream closure,
  bounded by 90 seconds, so an update cannot normally interrupt the
  reply after committing a change.

### Silence

Each side calls a ping, on a stream of its own, every 30 seconds. Any record
counts as hearing from the other side, so a link busy with a large transfer
never looks silent. A side that hears nothing for 90 seconds ends the link as
lost, which ends every open stream.

### Compression

Compress messages and chunks separately with zstd before sealing.
A proxy cannot compress ciphertext. Independent frames let the hub relay
compressed chunks and prevent shared compression history across requests.
The dictionary ships with the release.

Lengths remain observable. Keep attacker-controlled text out of any
frame that also contains a secret, including fetched settings.

### Why MessagePack

Named maps preserve the protocol's serde attributes and closed enums.
This lets the link reuse the protocol types without maintaining another
schema.

### Joining through a command

The link also runs over any command's standard input and output.
`shoal daemon connect` relays them to the daemon's socket. Running commands on
the hub as the user proves more than a pairing code does, so a join that way
needs no code.

### Credentials and pairing codes

Only machines join: an app without a daemon reaches Shoal through a
[gateway](devices.md) instead. The hub refuses a revoked credential, and one
that another installation's link holds.

Pairing codes live only in the hub's memory, so a restart voids every unused
one.

### Member numbers

The hub gives each member a number as it records it, the hub's own machine
included, so a person selects a machine as briefly as a space. Requests still
address a member by its ID, since a number is reused and an ID never is.

A member's number frees once the hub revokes it, as when it leaves, and drops
its records. The hub then holds the number back for a quiet period of seven
days, and lists the revoked member with it meanwhile. A new member takes the
smallest number neither held nor in its quiet period. So a number someone saw
lately does not soon name another machine. The period is fixed, since tuning
it buys nothing.

A name made only of digits would read as a number, and one of lowercase
letters followed by digits as a selector, so the hub refuses both at a join
and a rename, and renames no member that has such a name. A selector made
only of digits is always a number. A joined machine learns its own number
and name from the hub's welcome on each link.

A machine that joined no network has no number, since only a hub numbers
machines. `m.` names it, under its hostname and the ID `alone`, and `m` and
`--machine` with its name select it. `m1` and every other machine number name
nothing there, and a refusal says that `m.` names this machine. It reports its
capacity to nobody, so it measures free memory only for a view that shows it,
such as `shoal view m./memory/free`. Its spaces' status lines leave out their
machine, which is always this one. Joining a network gives it the number and
ID the hub records.

### Member names

The hub's record of a member holds its name, which lists show and selectors
match. A member joins under the name it asks for, and joins allow a name
another member has. A rename refuses a name another member that is not
revoked has, or a member's ID, so that the new name selects one member. The
hub tells a connected machine its new name at once. A machine that was
offline learns it from its next welcome. Config that names a machine by name
follows the rename only once the user edits it, so the rename lists the
settings other machines fetched from the machine.

## Versions

Only matching releases exchange ordinary messages. A refused member
continues local work. The handshake has two distinct proofs.

- The hub signs its release and state version against the member's
  nonce. Check that signature with the paired key before following a
  release. A proxy must never choose the binary. Reject downgrades
  that cannot read migrated state.
- An unsigned hello proves no presence. The member signs the hub's
  challenge, its nonce, identity and version. Only verified proof lets
  the hub count a refused member as back and end its restart window.
  Keep answering challenges during downloads so a slow update cannot
  trigger takeover.

Stage outside the membership lock. Check that the same membership still
holds and exclude joins and leaves during installation. A daemon with
a replaced binary must restart before joining, or the hub would admit
a version about to disappear.
Before installing after a refusal, check that the latest refusal still
names that release and no link has opened since. Otherwise a slow
download could install a version the hub has already left.

A connected member sends updates to the hub. An unreachable hub gives
no authority to choose a new local version. A signed version refusal
lets the member [recover locally](../reference/network.md#follow-the-hubs-version).

### Rollouts

Persist the target and member stages across the hub's own restart.
[Stage before switching](../reference/network.md#update-the-hub) to avoid
disconnecting members for the duration of a download.

1. Stage the hub first. The binary tells the hub which state version
   it writes. Sign the staging notice for each member, including those
   that connect during staging. Keep Homebrew restarts pending.
2. A reported state incompatibility cancels the switch for everyone.
   Suppress automatic retries of that target until explicitly requested.
   Otherwise the deadline bounds waiting for slow or absent members.
3. Install on the hub and drain operations. Tell staged members to switch
   just before exit. Record their [planned restarts](#planned-restarts)
   with their last risk reports because the hub may disconnect before
   receiving their own notices.
4. During exit refuse mismatched links without signing the old release.
   An early switch must never send a member back to the release it left.
   Members that missed the switch follow the signed refusal on reconnect.

[rollouts.qnt](../../crates/shoal-hub/specs/rollouts.qnt) covers the
transition across restarts.

### What the hub keeps as sent

Some records embed release-specific JSON, including queued calls,
directory summaries, the rows of [the hub's replica](#the-hubs-replica), the
records of [each machine's replica](#each-machines-replica) and launches
stored with packages. Check the writer's
release even if defaults would let another release decode the data.
Skip and log mismatches. Reports rebuild summaries, but queued calls
can be lost. Ordinary [record kinds](daemon.md#record-kinds) still need
schema migrations.

## Replicas of other machines

The hub keeps every machine's state records, and
[each machine](#each-machines-replica) follows the other machines' through
it. Commands don't read them yet: the
[directory](#the-directory-of-spaces) still serves remote spaces.

A cursor records how far a replica has read from one source machine.
Its sequence number belongs to the log that assigned it. Each run of
the daemon's view numbers its own batches from scratch. A hub store
has its own log ID too.

Request a snapshot if the log ID changes or the cursor predates the
retained removal markers. Otherwise deleted records could reappear.
Even an empty catch-up needs an applied answer before a replica counts
as current. A replica that restarts resumes from its stored cursors, and
its records stay stale since the time stored beside them until an answer
applies. See [catch_up.qnt](../../crates/shoal-replica/specs/catch_up.qnt).

### The hub's replica

The hub keeps one row per source machine and key of a state record, of
the kinds that hold a machine's current state rather than its history or
forge items: the machine's latest change of the record as sent, the record or a removal marker, with
the number of the row's last change. A log of the hub's store numbers the
rows' changes, and the hub keeps no other log of them. The store records
the log's ID, which the hub takes anew when no log of its own release
exists, and the number of its last change, which counts on across logs.

Each delivery of a machine's records that changes rows takes the next
number, which every row it changes shares. A row that holds a record as the
machine sent it keeps its number, so a snapshot after the machine's daemon
restarted numbers only the records that differ. A snapshot marks each
record it lacks removed.

For each machine, the hub also records the cursor of the machine's own log
through which its rows hold the machine's records, and the number through
which it forgot the machine's removal markers. A delivery applies as the
session's `judge` decides for a replica: a batch that continues the cursor
in the same log, or a snapshot. The hub ignores one older than the cursor
and refuses any other.

- **The hub's own records.** The hub copies its own state records into
  its rows as a member [pushes](#pushing-records) them, within its own
  process, from the cursor its rows hold for its machine.
- **Expiry.** An hourly pass forgets the removal markers older than 24
  hours, as long as the store keeps its state entries, and records the
  highest number among each machine's.
- **Machines that leave.** A machine's rows and cursor go once the hub
  revokes it.
- **Kept as sent.** A row keeps its change as the release that wrote it
  sent it, beside the record's kind and ID, so a release still knows which
  record another release's row holds.

### Pushing records

Each member pushes its state records to the hub on a stream of its link,
`Call::PushRecords`. The stream has flow control of its own, so the link's
calls never wait behind it.

- When the stream opens, the hub writes the cursor through which its rows
  hold the member. The member's first delivery comes at once and brings
  its view as of the moment it sends it: a snapshot, or one batch through
  the last kept batch with each record's latest change. That batch is
  empty when nothing follows the cursor, so the hub learns that its rows
  are current. The hub lists the member [online](#serving-members) from
  the first delivery it takes on the stream until the member's last such
  stream ends, so a member listed online again is current with what it
  brought back. Until the member's view task notices batches it missed,
  the first batch lacks them, and the snapshot that notice brings follows
  on the same stream.
- The hub records with the member's rows when they last held its view: at
  each delivery it takes, at each presence mark while it lists the member
  online, and when a stream that delivered ends, before it lists the
  member again. These writes take no number and wake no follower. A hub
  that stops meanwhile keeps the last mark's time.
- Once its first push took a snapshot, the member keeps the last 1,024
  batches of its view that change a state record, sharing their records
  with the view. A machine that never pushed keeps none. A cursor of the
  view's current log within them resumes with the kept batches after it,
  merged into the stream's first batch. The hub compares each change with
  its row, so a record that changed and changed back while the link was
  down takes no new number. Any other cursor, of an earlier run of the view
  or behind the kept batches, gets a snapshot, which the hub compares with
  its rows. The window covers a link that drops briefly; a longer outage costs
  one snapshot, whose unchanged records take no new number.
- A member that missed a batch of its view, because the view's broadcast
  outran it, forgets the kept batches, so its next resume takes a snapshot.
- Afterward the member sends each batch that changes a state record,
  after the sequence number of the last batch it sent. It sends no batch
  that changes only other kinds.
- The hub takes each delivery into its rows in a transaction of its own.
  It ends the stream with an error at a delivery that does not continue
  its cursor, names another machine, or arrives after the member left the
  network, and the member opens the stream again after the retry delay.

`crates/shoal-hub/specs/replica_push.qnt` models one machine pushing one
record to the hub through daemon restarts, lost links and missed batches.
Its invariants keep the hub's row equal to the machine's record once nothing
waits on the link, number a record anew only when it changed, keep no
batches before a push took a snapshot, and list the machine online once
nothing waits and only while the hub's row continues the machine's current
view. Once the hub takes a stream's first delivery, its row holds the record
as of that delivery's sending, unless the machine had missed batches it had
yet to notice. The model has one push stream at a time. A stream left over
from before a daemon restart keeps the machine online until it ends, even
before the new stream delivers, so `onlineFollowsView` holds only for a
single stream. Its traces replay against the kept batches and the hub's
decision to take a delivery.

### Serving members

A member follows the other machines' state records on a stream of its link,
`Call::FollowRecords`. The member writes its session's catch-ups, and the
hub writes `RecordNews`.

- The hub first lists the machines it serves the member: every admitted
  machine but the member itself. It lists a machine online while it takes
  the machine's push on a stream that delivered, its own machine's too.
  It lists any other as away since its rows last held its view, else since
  it joined, whatever its link does. The hub lists the machines again
  whenever a machine's first push starts to deliver or its last one ends,
  or a machine joins or leaves, if the listing changed.
- The hub answers each catch-up of a listed machine from the rows with
  `catch_up::answer`, numbered in its log through its last number, also
  while that machine is offline. A snapshot holds the rows that hold a
  record. A batch holds the changes of the rows numbered after the cursor,
  even none.
- An update leaves the hub rows it cannot read. For such a machine it
  answers `RecordNews::Unreadable`, neither an empty snapshot nor a
  delivery, so the member doesn't take the machine for empty or caught up
  with. The machine's next push starts with a snapshot, which replaces its
  rows. The hub then forwards a snapshot to each member it gave that
  answer.
- Once the rows change, the hub waits 500 milliseconds, then sends each
  machine it answered whose rows changed since it last sent them, as
  `catch_up::answer` decides for a cursor at that number. A record that
  changes more than once in that window costs the member one change. The
  hub finds those rows by their numbers since its last forward, so a
  forward reads only what changed.
- Before it sends a new listing, the hub forwards the rows that changed,
  on the same stream. So a member counts a machine that comes back online
  current only once it holds the records the machine brought back.
- [catch_up.qnt](../../crates/shoal-replica/specs/catch_up.qnt) models the
  wait, so an answer, a departure or an expiry may come between a change
  and its forward. An update moves its hub and member to a release that
  reads neither the rows nor the member's records. It also models the listing's order with the
  deliveries, and its invariants include that a member counts a machine
  current only with the rows the hub held when it listed the machine
  online again.

### Each machine's replica

Each daemon follows the other machines' state records and offers them
through one interface, `Hub::other_records` and `Hub::follow_other_records`,
which publishes each change with the records it leaves. It counts a record
only another machine names as unresolved until some machine's copy arrives.
Nothing routes a request by these records, since the machine a stale one
names may no longer run the space.

- **A member** keeps one stream, `Call::FollowRecords`, open on its link and
  opens it again after a failure. One transaction stores what a delivery or
  a listing changed: the records as sent, with the release that wrote them,
  and a cursor per machine in the hub's numbering. Readers see a step only
  once it is stored. So no crash leaves a cursor ahead of its records, and a
  restarted daemon asks only for what followed them. A failed write drops the
  step and opens the stream again.
- **The hub's daemon** follows the hub's rows in memory, as a member follows
  them over a link, and stores nothing. A second stored copy would double the
  writes of each change and could disagree with the rows. After a restart it
  offers the records once every machine's rows were read. A machine that
  becomes the hub keeps what it stored as a member of another network, and
  offers that again once it stops being the hub.
- **Staleness.** The interface says of each machine whether its records are
  current, or since when they are not. A member that loses its link counts
  every machine's records as last current when it last heard from the hub, by
  the time of day, so the time a laptop slept never counts. It stores that
  time. While records stay current, a check each minute renews a stored
  time that trails by five, so a daemon that crashes names a time up to about
  six minutes too early.
- **What is written.** A step writes only the records it changed and the
  cursors that moved, in one transaction, and nothing when neither changed.
  The hub's 500 ms wait bounds how often a busy machine causes one.
- **What drops them.** A machine's records and cursor go once the hub no
  longer lists it. Leaving the network, a revocation or joining another hub
  drops every machine's in the transaction that changes the membership, and a
  step that lands afterward is refused.
- **One machine per space.** A machine that went offline before another
  [took its space over](#taking-over-a-space) keeps a record of the space in
  every replica until it connects. `OtherRecords::spaces` names each space
  once, from the machine whose records are the most current: the new machine
  was reached after the old one. Both are current only from when the old
  machine connects until it retires its copy, or for a
  [duplicate](#one-machine-per-space). The replica then picks one of them
  by machine ID, since only the hub knows whose the space is.

#### Outlines

After an update, a daemon can't read the records an earlier release wrote,
and a machine that is offline can't send them again. So a member keeps an
outline beside each space's stored record, and the hub one beside each
space's row: its number, name, labels, parent, worktree branch, repository
name and origin, and why no space can start below it. That is what a list
needs. It has no agent, thread or alert.

- **When it is read.** A member that starts with records of another release
  drops them, and keeps their outlines and when they were last current. The
  hub's daemon starts from the outlines of the rows it can't read. A daemon
  offers a machine's outlines only while it holds no records of the machine.
  The machine's first snapshot replaces them in one transaction.
  `OtherRecords::spaces` marks an outline as one, and any machine's record of
  a space wins over an outline of it.
- **When it is written.** The transaction that stores a space's record or row
  writes its outline if it changed, and removes it with the record. A
  machine's outlines go with its records, or with its rows on the hub. Lists
  leave out hidden spaces, so they have none.
- **Its shape** is its own. It holds names, numbers and IDs, but no protocol
  record, so a release that changes those needs no migration here.
- **What it doesn't cover.** A machine that joins after the update has
  nothing of a machine that has been offline since before it.

## The directory of spaces

Each machine owns its spaces' records. It reports a summary of each space to
the hub as it changes, and every summary whenever its link opens. The hub
keeps a directory of those summaries, never copies of the records. It serves
one view of every machine's spaces from the directory. An unreachable
machine's spaces stay in it, with when the hub last heard from the machine.

Repositories match across machines by their origin, since each machine's
repository IDs are its own. A report reads the origin each repository's
[record](repositories.md#identity-and-ownership) holds, so a changed
origin reaches the hub as a change of that record.

### Space reports

Subscribe to [committed changes](daemon.md#announced-changes) before
reading the initial snapshot. Send a full report on connection and
after failure. Keep changes made in flight pending for the next report.
A caller waiting for publication needs a report covering every commit
before its request.

Invalidate summaries by dependency. For example, changing a parent can
change every descendant's permissions and coordinator. Track in-memory
agent and queue signals too. Rescan after watch overflow and periodically
for changes without a signal, such as an expired record.

### One machine per space

The first reporter of a space ID gets its traffic. A duplicate, for
example from a copied state directory, triggers a conflict and receives
nothing. An ordinary duplicate can become visible when the first space
ends. A retired source must never reclaim a transferred space that way.

Imports and pool grants **claim the ID before the next report**. List
the claim with its reserved number so copies can follow it and blockers
keep waiting. A report listing the space confirms ownership. Releasing
a claim on absence requires two safeguards.

1. Read live IDs and removal records together. A removal or restore
   between separate reads could make a space disappear from both.
   Keep the reservation while a removal record or grant still holds it.
2. A report may predate the claim. Echo the last hub answer seen on
   this link and release only claims older than that answer. The first
   report releases none. Allocate revisions transactionally for claims,
   confirmations and answers because clocks can move backwards.

Restore checks the listing, claims and hand-overs in the transaction
that grants ownership. A source reporting delivery has stopped running
the space even if a late report still lists it. A competing live owner
blocks restore. An offline owner's package can allow
[takeover](#taking-over-a-space).

A hub outage must not lock users out of local work. If the hub cannot
be asked, restore can proceed and reconciliation may reveal a conflict.
A [move with an unanswered claim](moves.md#recovery) needs settlement
because the destination may already have committed.

### Issues across machines

A space's summary carries the issues and PRs it is assigned or opened, each
with its relation, whether or not its work is done. `shoal status` of an
item's URL thus finds the spaces of an item on every machine. A claim of an issue on a joined
machine counts the other machines' workers from the directory: the spaces
assigned the issue whose work is not done, as
[Workers of an issue](links.md#workers-of-an-issue) says. Spaces on one
ancestor line never count, whichever machines run them. While the hub cannot
be reached, the claim counts this machine's spaces only and warns that it did,
as a restore goes on without the hub.

The hub finds what a claim cannot prevent: claims on two machines that cross,
a restore or a move, and a machine that comes back with spaces it made offline.
As a report arrives, the hub looks for spaces of other machines that work an
issue a reported space works. It tells both spaces' agents, and the
coordinator of each, through its routing, which holds an alert for an
offline machine. The hub records each pair it told, and each recipient
it reached, so a pair hears once per issue however often its machines report.
A delivery the hub cannot confirm, as when the receiving machine's reply is
lost, is tried again under the same delivery ID, so its recipient hears it
once. Each machine finds the overlaps among its own spaces itself.

### Space numbers

Space numbers form one sequence across the network's machines, which the hub
holds. A machine never waits for the hub to number a space. The hub answers
each report with a few spare numbers for that machine, and the machine numbers
new spaces from them. With none left, as while the hub cannot be reached, it
numbers above its own highest.

A space whose number another machine's space or spares held first takes the
smallest number none holds. That happens after numbering offline, or after
joining with spaces of one's own. Its threads and approval requests follow
it, and its machine tells the user, the space's agent and its agent's
[execution wrapper](execution.md#the-execution-wrapper). The space that held
the number first keeps it.

A start, a restore, a takeover and an import answer with the number the space
keeps, so a selector copied from the answer names it. A number taken from the
spares is kept. Any other may go to another machine's space, as one taken
above the spares or before the hub's first answer. The command then waits
until an answer of the hub lists the space without giving it another number.
A space that opened again needs the answer to a report read since, as an
earlier one may list it from before its removal. A space here that holds the number an answer gave keeps the space waiting for
a later answer. Only the answers of the hub the machine reports to now count,
since another hub numbers its spaces anew. If the hub does not answer in time,
the command prints the number the space has.

A machine also reports the numbers it holds without a space, those of a
removed space's issue proposals. The hub gives them to no other space.

A machine can number a space offline and remove it before it reports again.
When another machine's space or spares held that number first, the
proposals take the smallest number none holds, as a space would. The machine
tells the user their new number, so `s3/t2` names one item across the hub.

An import's claim of a space's ID keeps its number for the claiming machine
while the hub still lists the space. So `shoal move --machine` and `--ssh` keep
the number. A package imported after its source is gone takes a new one.

### Repository numbers

Match repositories by origin. Give separate numbers to registrations
without an origin and additional checkouts on the same machine.
Registration works offline with provisional numbers. Resolve collisions
in favor of existing assignments, reading them before replacing a report
so a lost answer cannot change which checkout represents the origin.
Offline registrations still reserve their numbers. Free an origin's
number only after the last registration goes. See
[repositories.qnt](../../crates/shoal-hub/specs/repositories.qnt).

### Alert numbers

Unread alerts reserve numbers so senders can withdraw them. Machines
consume spare numbers once and allocate provisional ones when offline.
The hub reconciles conflicts on report and the sender learns of changes
while an alert is unread. Delay reuse after read or withdrawal so a
recent number cannot immediately name another alert. Drop old read
copies on reuse and order listings by recording order.

A copy of [an alert to a set](coordination.md#alerts-to-many-agents) takes the
number its owner holds. The machine that keeps the copy leaves it out of its
reports, and gives the number to nothing else until it has returned the copy.
The owner holds the number until each machine returned its copy or the alert
is withdrawn there.

### Open items

The hub's machine reads the open issues and PRs of the repositories that
members' subscriptions follow, by origin. A member follows each repository on
a stream of its link: the hub writes the last list at once, then each new one,
until the member closes the stream. The hub's machine reads a repository only
while one of its own subscriptions or a member's stream follows it.
[Open items](links.md#open-items) says why only the hub reads.

### Shared polls

Machines share the reads of the items their spaces link, as
[shared polls](links.md#shared-polls) says. Each member, and the hub's own
machine, does three things while its link is open:

- It announces the items it follows, the forge hosts it polls, the
  [merge queues](links.md#the-driver) it may drive and its reviews'
  verdicts on queued PRs, whole, whenever they change. Its announcement
  replaces the one before.
- It sends each read it makes.
- It follows a stream of the hub's news. The hub writes every machine's
  announcements at once and whenever one changes, then each read of an
  item the member follows or whose forge it polls.

The hub keeps all of this in memory, with each followed item's whole read
that began last. It passes a kept read to a machine that starts to follow
the item, adding the time it held the read to its age. A machine whose link
ends leaves the announcements at once, so it leaves every ranking. A member whose link is
down polls its own items, as a machine joined to no hub does. Unlike
[open items](#open-items), no machine reads for the hub: each machine
computes the item's poller, each queue's driver and whether reviews clear
a queued PR from the announcements it holds. So where merges need a
review, a PR joins a batch only while its own machine is connected.
While the hub is away, or before a member's link brings its first
roster, the member takes a queue's step only once the step has waited
as long as the last in rank would among the machines it last heard, and
at least one grace period. The queue goes on, later, and a PR that only
a top-level reviewer cleared waits for the hub.

### The user's alerts

[Alerts](coordination.md) says how the user's alerts form one set across a
hub. The hub carries them:

- Each machine reports the user's alerts it keeps, with their numbers. It
  reports all of them once its link opens, which replaces what the hub had for
  it, then each change.
- The hub keeps a copy of every machine's, and drops a revoked or departed
  machine's.
- The hub writes the other machines' alerts on a stream each member keeps open
  on its link: all of them, then each change. The member keeps them in memory,
  never in its store, and keeps them while its link is down.
- The hub's own machine reads the hub's copies.

The hub and each member watch [committed records](daemon.md#announced-changes)
before reading their first snapshot. They combine changes for half a second.
Each report carries the full [number lists](#alert-numbers) and only the
user alerts that changed. The reporter indexes those alerts by the spaces
they name and the paths of attached files. A machine rename updates alerts
with local files. A watch overflow rebuilds the snapshot.

The reporter applies the hub's confirmations and spare numbers to the
snapshot it sent. Changes made while the hub answered stay pending, including
read marks and renumbering. After five quiet minutes the machine reports
again to collect pending marks.

### Upstream limits

The machines of a hub share their [upstream limits](queue.md#upstream-limits)
by key, so that one machine's limit holds every machine's agents of that key,
and one machine's lift wakes them all. A key is shared when its proxy sends
its own key: its upstream, its account's fingerprint and its model. A limit
of an agent's own login stays on its machine.

- Each machine reports, per key, the limit its proxies met last, with its
  kind, its end and when it heard of it; the last lift it found, with when
  and whether a probe or an agent's request got the answer; and its last
  probe. It reports the whole set once its link opens, then each change. A
  limit's end needs no report of its own, since the limit carries it.
- The hub keeps each machine's report in memory and writes the others' on a
  stream each member keeps open on its link: all of them, then each change.
  The hub's own machine reports and follows through the hub's copies.
- The hub drops a machine's report once its link ends, or the hub revokes
  it. A machine that cannot answer for its limit would otherwise hold the
  others' agents until the limit's end, which may be days away, and only the
  machine that met a limit keeps a request to probe it with. The others'
  agents then start, and meet the limit themselves if it still stands.
- A member forgets the other machines' reports once its own link ends, for
  the same reason, and acts on its own limits until the link opens again
  and brings them all back.

Each machine merges the reports of a key itself. The newer limit replaces an
older one, and a limit stands while its end has not passed and no lift came
at or after it. The merge gives the same result in any order and for a report
taken twice, so every machine finds the same limit standing. Times come from
each machine's clock.

A lift from another machine lifts this machine's limits of the key that came
before it, and retries the turns that wait for the key. Another machine's
limit holds this machine's queued agents of the key, and `held_by` names the
machine. The daemon log names the machine that met or lifted each limit it
hears of.

A key is probed on one machine at a time. A machine counts the last probe any
machine reported as the key's last attempt, so it probes only once no machine
probed the key for 10 minutes. While another machine is in reach, it waits a
random 0 to 60 seconds before each probe and sends it only if it is still due.
Two machines whose waits end before either hears of the other's probe both
send one, which costs one more refused request.

## Requests across machines

The daemon alone decides where a request runs. Each request kind declares
whether it goes to the machine of the space it acts on, with no default, so a
new kind cannot cross machines by accident. Every kind that only reads or
changes Shoal's state goes there. A kind that needs the caller's machine
stays: its execution, terminal or files, its agent's hook and wrapper reports,
a lease taken for it, or a space created there.

A request names the space it acts on, or a thread or approval request of a
space. A thread a space's process opens is numbered in its own space, so only
the user's thread requests go to the space they name.

The hub holds the routing state: the directory, the space numbers and the
claims. Each machine holds its spaces' state and decides their requests. So
the hub resolves where a request goes, at the moment it goes. A copy of the
directory on the caller's machine could be stale, and turn a number the hub
reassigned into another space's ID, which that space's machine would accept.

For a request or stream that already names a machine by ID, the hub reads
that member from the [live state](daemon.md#live-state). A revoked member
counts as absent even while its link remains open.

The caller's daemon looks for the space among its own before it handles the
request. When it has none of that space, it sends the request to the hub,
naming the space as its caller named it, by number or ID. The hub finds the
other machine that has the space, names the space there by its ID, and passes
the request on. A number the directory does not list goes to the connected
machine the hub holds it for, since a machine numbers a new space from its
spares before its next report lists the space. A request for a removed
space's record or files goes to the machine that keeps them. When no other
machine has the space, the caller's daemon handles the request itself.

The machine that has the space decides the request as it decides its own
callers' requests, and names itself in the answer for the caller to show.
While that machine is offline, the hub answers a request for the space's
status with what the machine last reported, once the caller's scope reaches
the space. No command is special on the hub.

A reconnected machine counts as connected from the moment the hub admits its
link, shortly before the hub can call it. A request forwarded in between waits
until the link serves calls, or fails as offline if the link ends first.

A request that needs the caller's machine is refused for another machine's
space, naming that machine.

At both hops, distinguish a request that never left the sender from
one that timed out or lost its reply. Only the first is safe to retry
on that evidence alone. A mutation may have committed before disconnect.
Check the destination before repeating it. See the daemon's
[request limits and retries](daemon.md#request-limits).

### Vouching for callers

Each machine vouches for its own callers. Its unscoped callers' requests go
as the user's, and a device's as that [device](devices.md). A space's process's requests go with that space's
ID, the reach of its scope, its effective permissions and the agent whose
process tree it is, which the files it attaches name. The owning machine
checks them through the operation every scope check takes. The hub checks
the reach of the scope too, before it answers with an offline machine's last
report. That is single-user trust, as [scope](permissions.md) is cooperative.

The owning machine answers on its own socket, under a token that stands for
that caller. The token's vouch decides that one request, never another of the
same space's. A start the request makes is part of it. A start a blocker
holds keeps the vouch with its waiting preparation, which runs under it once
the blocker clears. It acts with the permissions the space had when it sent
the start, which a later change to them does not reach. The owning machine
never forwards a forwarded request again.

When the owning machine finds that an action needs approval, it sends the
permission key and the full action specification through the hub to the
requesting space's machine. That machine matches the action's repository by
origin so a chat without a repository checks permissions in the local
checkout. Without a match, the remote registration stays in the action's
details and the usual permissions for an action without a local repository
apply.

The requester's machine records and routes the request as for a local action.
It returns the pending or denied request to the caller. On retry, the
owning machine checks the caller again and asks for
the decision on the action it now plans. A preliminary check leaves the
approval in place. Taking the action consumes the approval before the
requester's machine replies. If the link loses that reply, the action cannot
proceed and a retry needs fresh approval.

### What a request names

A request that can cross machines names a space, or an item of a space. It
never names a handle only one machine knows, such as an execution ID. A long
wait is state on the owning daemon, never a connection held open or a client
polling across the hub.

### Selections and pickers

The daemon reads the hub's directory, never the CLI. It finds where a named
space runs. It expands a selection across machines: named spaces wherever they
run, with the spaces below them on every machine, each after the space above
it. It lists every machine's spaces the caller sees for lists, the inbox and
pickers.

A command's selection, such as `--all`, is this machine's spaces. A picker
hands the daemon the request its command sends for the picked space. The
daemon then offers the other machines' spaces that request reaches, after
this machine's. A command that acts through this machine's worktree, terminal
or files offers only this machine's spaces.

`--machine` names the machines whose spaces a command selects, as `--all` does
for this one, and narrows a picker to them. Like `--all`, it takes no named
spaces. Each machine reports with each space whether a stop or a resume would
take it, so `--machine` selects there what `--all` selects here, by that
machine's last report. A stop of an offline machine's space waits at the hub.
A resume never waits.

Every `--machine` without a value names this machine, so each command that
acts on a machine can name the caller's own without knowing its name, and
does so on a machine in no network too.

### Machine listings

The caller's daemon resolves a machine selector once. A remote selection
names the member by ID for every read, including the individual workspace
reads of a lease listing. A space that moves during the listing cannot
redirect a read to another machine. Only space lists, lease overviews, the
machine log and the lookup of who sets up a worktree accept this route. The
last asks the machine that has the worktree: without `--machine`, the caller's
own for its worktree or replica, else the worktree's home. The setup it then
runs names its space, so it goes to that space's machine as any request does.
The selected daemon checks the caller as it would for the same local read.

A machine log subscription carries only the log. The relay checks the
caller's scope while the stream runs. The receiving daemon checks the
vouch at startup, since the vouch expires with the first frame.

### Worktree numbers

The hub numbers worktrees as it numbers spaces, so `w12` names one worktree
on every machine. Each machine reports the worktrees it is the home of, with
their numbers, those its removal records keep, and its replicas with their
homes. The hub answers with their numbers, a few spare ones for the machine's
next worktrees, and the replicas that lost their home. The worktree that held
a clashing number first keeps it. A machine tells the spaces with access to a
worktree when its number changes.

A machine finds a worktree it lacks through the hub, which answers with the
home. A replica lost its home once the home reported to this hub without the
worktree. Until then the hub says nothing of it, so a hub that has yet to
hear from the home ends no replica. A home reports before it sends a new
replica, so a replica never reaches the hub ahead of its worktree. The hub
answers an offline machine once it reconnects.
[worktrees.qnt](../../crates/shoal-hub/specs/worktrees.qnt) models this order.

### Views of another machine's space

`shoal view` of another machine's space stays with the caller's daemon,
which builds the status line and the relations from the hub's directory. It
then asks the machine the directory lists the space on, by the space's ID,
for the space's fields and sections in one call, or for the one section a
path names. That machine checks the caller as for its own read of the
space's status. So an offline or unreachable machine costs the view only its
sections: the daemon knows the machine is offline from the directory and says
so once, rather than once per section, without asking.

## Streams

A request whose answer goes on, such as following an agent's session, comes
back on a byte stream as the owning daemon writes it. It fails at once while
that machine is offline.

Streams run on each link beside its calls, many at once, each on the yamux
stream of the call it answers, as [Calls and streams](#calls-and-streams)
says. A reader that stalls holds up neither the calls nor the other streams.

Following a session's events sends what the owning machine parses of the
files where the agent's tool keeps them, from each file's last page or from
where the app read to, then as the tool appends. The hub relays the events
without decoding them. A page request returns an earlier page's events, so an
app loads a long session from its end. A body an event names comes on a stream
of its own, so a large one holds up neither the follow nor the calls.
[Agent sessions](agent-sessions.md) says how the daemon parses sessions.

Following a session's bytes sends them unread, from where the app asks, then
what the tool appends, and a range read returns an earlier part.

A diff of another machine's workspace streams what that machine's Git writes,
under its own config for the repository. It runs as a plain read, which is no
use of the workspace. The caller's Git decides its colour, width and pager, as
it would for a diff run here.

### Attached files

An attached file's copy stays on the machine that keeps it. A record of it
read on any other machine names that machine instead of a path, which would
mean nothing there. A record that comes back to the keeping machine gives the
path again. A client reads the copy by its space and record ID, streamed from
that machine as a diff is.

The hub's directory drops a space once it is removed. So each machine reports
the removed spaces whose records or files it keeps, with its spaces. A request
for a removed space's files goes to the machine that keeps them. The machine
that keeps the record handles its lookup, restore, move and package read.
Each machine checks the caller's scope as for its own removed spaces.

Before sending removed records to another machine, the source waits for
the hub to accept a fresh report that omits those spaces from its live
listing. Otherwise a restore on arrival can fail because the hub still
lists the source as running the space.

The restore picker lists local records because the hub knows only their IDs.
For a restore by ID, the hub routes the check and the reopen to the record
keeper. A live space stays subject to the [takeover rules](#taking-over-a-space)
on the caller's machine. The keeper prepares the agents' session files and
worktree trust locally. It waits for the hub to list the reopened space so
the caller can send setup, the post-setup hook and resume by space ID.
For `--focus`, the caller picks one saved execution as for a local resume
and sends its ID to the keeper. A pending launch takes precedence over
older sessions.

What a space passes up to another machine carries its files' records. So the
user or coordinator there reads them the same way. A client there opens a
file, or prints its path, only after fetching it into a directory marked as
Shoal's: its repository's where that machine has the repository, else
`root_dir`'s.

Adding a space's files to a space on another machine goes to the machine that
keeps the files, which sends each one to the target's machine on a duplex
stream, as a start carries a session. See
[coordination](coordination.md#reading-another-machines-files).

### Attaching to another machine's session

Attaching to another machine's session runs Shoal's own attach there, as the
user, on a terminal that machine makes at the viewer's size. So waking,
restoring, choosing a session and the host's attach stay one code path.

A [terminal host](terminals.md) callback decides how a place shows to another
machine. By default it is a client of the host on that terminal. A block of
Shoal's dedicated Rex server shows through Shoal's
[terminal view](terminals.md#terminal-view). Another Rex server has no terminal
client, so it uses the viewer's own Rex app, found by the label it reports.

On each connection, the CLI resets the viewer's keyboard protocol on both
screens and starts the remote session on the primary screen. Ghostty keeps
separate keyboard flags on the alternate screen. Otherwise an editor that
switches to that screen can inherit extended keys from a previous program.
The CLI also clears mouse tracking before the host sets its own modes.

The CLI forwards all input unchanged, including the host's detach key,
except an image paste. When the host enables focus reporting and the viewer loses focus,
the CLI skips OSC 52 writes to the default or system clipboard until the
viewer regains focus or the host disables reporting. This prevents a
background viewer from copying the same selection as the active viewer
when zmx broadcasts output. The CLI passes clipboard queries through and
keeps each viewer's focus local to its connection.

An agent reads a pasted image from its own machine's clipboard, which cannot
see the viewer's. A pure decision classifies each read from the viewer's
terminal: Ctrl-V alone, as its control byte or a kitty or modifyOtherKeys key
report, a bracketed paste of one existing image file's path,
or keys. For a paste, the CLI reads the image from its clipboard or the file
and uploads it as one of the viewed space's
[attached files](coordination.md#reading-another-machines-files). Then it
sends a paste frame naming the file's record. The owning machine types that
copy's path as a bracketed paste, escaped as terminals drop a file, which
Claude Code reads as the image. The image
travels as an attached file rather than inside the attach. The frame stays
small and in order with the keys, and the file gets the space's listing,
retention and size limit. Ctrl-V without an image goes on as a key, so a
viewer without a clipboard tool behaves as before. A demo names no space, so
the CLI sends its pastes as keys.

The attach carries keys, sizes and paste frames up, and screen bytes and
reports down. A frame tag that the other side does not know fails the attach.

A dropped link hangs up the remote terminal and leaves the session running.
The viewer attaches again to the session at the same place, without waking
or restoring it twice. An agent served over ACP has no
place: the attach reports that it shows the agent's conversation, and the
viewer attaches anew, which shows the same session's conversation again.

A move that takes the space to another machine ends the session there. The
attach reports the machine the space went to, and the viewer attaches anew
by the space's ID, which the hub routes to that machine. The session it chose
and the start it followed stay behind, so the new attach chooses a session as
a first attach does. [Attaches during a move](moves.md#attaches-during-a-move)
says how the attach waits for the move.

`shoal-client` follows the terminal across dropped links for every caller,
the CLI and the apps alike. It decides when to attach again and to what, and
keeps the viewer's last size for the next attach. The caller keeps its own
terminal or window, and decides how it stops following.

The attach survives the restarts a hub update brings: the hub's, then the
viewer's and the space's machines as each follows its version. While a
member's link to the hub is down, its daemon refuses requests for other
machines as unreachable, which the viewer waits out. When the viewer's own
daemon comes back on the new release, the viewer hands itself to
the installed binary, as [Protocol mismatches](daemon.md#protocol-mismatches)
says. That binary attaches again to the same place. A viewer that follows a
start, or shows a demo, follows the same start or demo. One that shows an ACP
agent's conversation attaches anew.

## Path forwarding

The hub forwards requests under a `[machine.hub] forward` path prefix to a
local address, such as an app's own server. So one address and tunnel serve
both. That server runs on a joined machine and is never part of Shoal.

The hub forwards a request only once a joined machine signed it, with a fresh
time and an unused nonce.

The hub speaks HTTP/1.1 to that server, on a connection of its own for each
request, whichever protocol the request came in. An HTTP/2 request reaches it
with its host in the `Host` header. An upgrade, such as a WebSocket's, passes
through only over HTTP/1.1.

## Starting on another machine

A start that [placement](#placement) sends to another machine, whether
`--machine`, a fact of the start or the policy sends it there, goes through
the hub to that machine. That machine's daemon settles and starts it as its
own caller's. So the space's queue, admission, cleanup and leases are that
machine's, and so are its mode, the kind of space the mode implies, its
labelled modes, git profiles, branch names and the workspaces it reopens.

The caller's machine settles only what every machine reads alike: the
spaces the start names and its repository, as
[Settling a start](spaces.md#settling-a-start) says. It then forwards each
later round of the dialogue to that machine, so the choices a terminal
picks among are that machine's. The rounds name the repository by its
origin and send the config the repository tracks. That machine reads the
modes under that config where it lacks the repository, and registers the
repository only once a step needs it, such as a picker of its branches or
items, or a mode that starts in it.

The caller's machine refuses a start whose agent the hub lists that machine
without, before it carries anything there, since that machine would refuse
it. It goes by the machine's last [capacity report](#capacity-reports), so a
machine without one, or without the repository, decides on its own.

### What a launch carries

The launch carries:

- its parent by ID, including space 0 for a top-level space. Pooled starts
  and the tree each machine keeps for offline use name the same parent;
- its repository, by its origin's URL, which that machine registers as a URL
  clone where it has none;
- its base, as a branch or commit of that origin;
- its source, `manual` or the trigger that fired it, which the caller's
  machine vouches for.

That machine records the start with the source it carries, so a trigger's
start counts as no interaction of the user's there either. It takes a source
only from a launch another joined machine forwarded. Each machine refuses a
source its own client names, whether it starts the launch or passes it on.

A base only the caller's machine has goes first as a Git bundle, of the
history the origin's default branch lacks, over a duplex stream of the hub's
links. So nothing needs a push first. That machine fetches the bundle under a
ref of Shoal's own. It deletes the ref once nothing needs the commit: the
launch failed, or no workspace there waits to start from it or records it as
a base that no branch holds.

A start that forks a session first carries the session's files over a duplex
stream. That machine's CLI puts them where its agent tool looks under the
repository's settings, as an imported move's are, so the fork finds them.
An ACP agent keeps its session's state where it runs, and Shoal's file holds
only the conversation. So a start on another machine refuses to fork an ACP
agent's session.

A copy goes as the copied HEAD, which becomes its base there, and a commit on
it that keeps the copied files, as a checkpoint keeps them. Both go as a
base's commits do. The new branch there starts at that HEAD and writes those
files in unsaved, as a restore writes a checkpoint's. Its pending plan keeps
that commit until the worktree exists.

### Following the start

That machine answers the start once the hub lists the new space, so the caller
follows the space's preparation there at once. It waits a bounded time, and a
report that takes longer leaves the space unlisted when the start answers.
A number taken from the spares still names it, as
[Requests across machines](#requests-across-machines) says. The operation
names its space, as every request across machines does. A start that shows its agent in the
caller's terminal, with `--here` or `--focus`, starts the agent there at once
and attaches to it as `shoal attach` does, since the agent runs on the space's
machine.

### Repositories elsewhere

A start may go in a repository only other machines register: one it names
by name or origin, one the caller picks among the hub's, or the one of
another machine's space it goes below, whose origin's URL that machine
reports to the hub beside the key repositories match by. Placement then
considers only the machines that register it, and refuses the start, naming
the origin, while none of them is connected. A start that stays on the
caller's machine below such a space clones the origin there, and one that
names such a repository is refused there, naming `--machine` and
`shoal repo add`.

## The space tree across machines

The space tree may span machines, as when a space moves without its parent or
starts elsewhere. A machine records the link to a parent elsewhere by ID. The
link also keeps the name and worktree the hub listed for that parent when the
link was made, or that the parent had here before it moved away. The space's
journal names the parent by them, since the machine has no record of it.

A machine that sends another a space below a parent it runs, by a start or
a move, first waits until the hub took a report it read after the request.
A report that a wait asks for goes at once, while one for a change first
waits half a second, so a burst of changes makes one report.
The other machine checks the parent as the hub lists it, and an earlier
report may list a parent made just before as still preparing, which takes no
children.

What the machine shows of a space, such as its status or the space a start or
move opened, names that parent and the children elsewhere as the hub lists
them.

What a space passes up reaches the nearest space above with
an agent, wherever it runs. It goes through the first space above that runs
elsewhere, whose machine carries it on from there. Approval requests take
deciders on the machines above after the local ones.

The item activity of a space without an agent goes as messages its machine's
background poll sends while the hub lists an agent above. Each message fits a
share of the coordinator's unread messages. The activity stays on the space's
cursor until the hub takes it.

A space's permissions are no wider than those of the first space above it
that runs elsewhere, as the hub reports that space's. While the hub cannot be
asked, its last report stands. A machine that has read no report since its
daemon started refuses instead, rather than leave the space wider than its
parent allows. It first waits for its link's first attempt to end, so a
restore at boot finds the hub once the link opens.

What reaches a space on another machine, an alert, a thread's post or a
request's message, carries the text its agent would read here. The sending
machine builds that text. A thread names such a space by the number and name
the hub listed when the thread named it.

Each event that goes to another machine carries the ID of its delivery. The
receiving machine records the ID with the alert it queues, and an event that
comes again under an ID it recorded queues nothing, read or not. So a sender
that cannot tell whether an event went, as when the reply is lost, sends it
again under the same ID. The machine keeps the ID while it keeps the alert.
Item activity takes its ID from the updates it carries, so a sweep that
resends it repeats nothing, unless new updates joined it meanwhile.

### Pending daemon notices

Completion and removal record a thread close in the same transaction as
the space change. Undo and restore record a reopen. Moving a space keeps
its threads open. Removal skips the broadcast for disposable spaces where
no agent ever started.

The hub subsystem owns the outbox on each machine. A notice stores the
opener ID and cause, so delivery can proceed after the opener disappears.
The writer also accepts events addressed to a space, such as an alert
[sent up](coordination.md#in-the-callers-transaction) or a thread's post for
a party on another machine. A standalone daemon updates local thread receipts
without queuing notices, and records no event, which its caller then gives to
space 0 or logs. Interactive calls that need an immediate answer use the live
link.

#### Outbox and hub handoff

After commit the writer's follow-ups wake the outbox worker. The worker
also runs at startup, on reconnect and once a minute. It submits notices
in sequence for the machine's current role. A former hub that joins another
hub keeps its own hub submissions until it takes the hub role again.

The hub checks membership and resolves recipients from its directory.
In one transaction it queues every delivery, including local ones, and
advances the sender's last accepted number. Only then does it acknowledge
the submission. A repeated submission gets the same acknowledgement.
A failed lookup, a failed write or a change of hub role leaves the notice
in the outbox.

#### Delivery and retry

Each link subscribes before reading its queue. A new delivery wakes every
subscriber for that machine so a replaced link cannot consume the current
link's wake. Enabling the hub wakes the local delivery worker.

After a lost reply or restart the hub retries claimed notices. Events keep
their alert delivery IDs. If a recipient passes an event higher, the hub
retargets the same entry, keeping its position and expiry. The recipient says
whether the event still goes past the party that acts in its space. On refusal
the hub logs the failure or routes the event to the sender's user once, as the
writer requested. A refused announcement of an approval request instead
returns to its sender, which [gives the request back to the
user](coordination.md#in-the-callers-transaction). The hub logs a refusal of
that return.

A receiver commits the opener's sequence with the thread changes. If a
step still awaits its order, the receiver rolls back the whole change and
asks for a retry. The hub continues serving unrelated calls. It retries
the oldest change for the blocked opener first, with jittered backoff
while the receiver waits for confirmation.

#### Ordering across machines

Each receiver advances its own sequence past received changes. The hub
advances its sequence on admission and on directory reports. A member reads
its sequence after collecting the spaces to report. This covers a removal
whose report reaches the hub before its notice. A claim returns the hub's
sequence so the next owner can issue a later change even with an older
package or a retained removal record.

A [move](moves.md#what-a-package-carries) carries the sender's sequence and
last completion decision. See [Taking over a space](#taking-over-a-space)
for how the hub handles a former owner's delayed changes.

#### Offline restores and reservations

While an offline restore awaits [confirmation](#the-pool), each change
has a stable identity from the member and its local sequence. The outbox
holds these changes without delivery numbers. A package carries their
identities so the hub can reserve the same order whichever owner reports
first.

If the importer already owns the space, the hub returns existing reservations
to the source without granting the restore claim. The source can submit the
numbered prefix. It keeps those identities so a later removal can refer to
the original completion. The source clears an accepted claim only when the
reply covers all pending changes.

#### Provisional receipts

A provisional number can match an unrelated receipt in hub order. The
receiver keeps the sequences separate. On confirmation it translates
receipts for applied changes and assigns delivery IDs in one transaction.

When a space returns, the importer replaces its provisional receipts with
the package's decision. It retires offline changes absent from the returning
sequence before a delayed confirmation can promote them. A change that the
package still carries keeps its outbox entry and receives one reservation.

#### Membership changes

A standalone importer keeps unresolved identities and assigns a unique ID
to each later local change. Its first successful report translates receipts
to hub order. A further export carries identities still awaiting confirmation.

A departing or revoked member keeps its deferred identities with inherited
ones. A later membership can confirm their order without sending notices
under the old credential. If the machine becomes the hub before its first
report, the next write for that opener reserves inherited changes before
issuing a new one.

#### Removal and restore

A removal carries the opener's last completion or undo. The receiver applies
that decision first if its sequence is new. For example, when a removal
overtakes an undo, the undo reopens the thread before removal closes it.
A later restore can then reopen it.

The receiver tracks restores separately so a restore cannot suppress a
pending completion or undo. The restore transaction reopens threads closed
by removal and then applies the carried decision. The
[delivery model](../../crates/shoal-hub/specs/notices.qnt) covers handoffs
and replay.

#### Notice history

Machines keep receipts, reservations and takeover ranges after removal.
A remote opener may never have a local space record. An offline sender or
a returning package can replay changes after a removal record expires.
Reports look up pending inherited identities by index. The hub uses the
reserved order to find a sender's original number during takeover.

### Offline machines

The hub holds what can wait for an offline machine, in order, until it
connects:

- messages, answers and approval decisions;
- stops and events;
- the removal someone asked for of a space below one they remove. It keeps
  that space until it goes.

After seven days, the sender hears that the request expired. Anything else
fails at once, naming the machine and when the hub last saw it. A machine
whose link is down keeps what its spaces pass up until the link opens.

What names a space waits for the space, not for the machine it was sent
to. The hub records the machine only for what names no space, and finds
the space's machine as it delivers. That is the machine that claimed the
space, as a restore, a hand-over or a takeover does before that machine
reports it, else the machine that holds it. A machine that released the
space in a hand-over or a takeover has it no more, so nothing waits for it
while the space waits in [the pool](#the-pool) or for an import, and a
machine that comes back to retire its copy gets nothing for that space. A
machine that gives a space up lists it until another claims it, so a space
that no machine lists or claims has ended. What waits for it goes to the
machine it was last sent to, which passes it on or refuses it. So no way a
space moves can leave its messages behind, and each claim or report that
moves a space wakes the delivery to its new machine. A call claimed for
delivery stays with the machine it went to, until a lost reply returns it
to its space and wakes that space's machine.

A thread or approval request that waits for a coordinator whose machine is
offline passes on after `[machine.hub] escalate_after_minutes`. It goes to the
next party above with an agent on a connected machine, which space 0 ends. An
approval request whose decider elsewhere lost its agent or is gone passes on
the same way at once. The walk past a decider the directory no longer lists
starts from the requester, as [past a decider that leaves](spaces.md#approvals).

Each machine watches pending requests, thread turns, space identities and
escalation records before its first read. A change checks the affected
requests and threads immediately. A space change finds them through the
current decider, holder and thread numbering indexes. A watch overflow
rebuilds the set of candidates. The machine checks for changes again when
the directory arrives.

Every minute the machine rechecks candidates for elapsed time and changes
in remote availability. If the hub is unreachable, the machine keeps the
candidates for the next sweep. A thread passes on once per waiting turn.
An answer or removal retires that turn's escalation record.

## Availability

Each machine is `always_on` or `intermittent`. A machine acts on its
availability, so the hub tells each machine its own when its link opens and
when it changes.

`[machine] availability` sets it. Otherwise the hub guesses it from the
machine's link history alone, never from what powers the machine, by the
rules [availability](../reference/network.md#availability) gives. For its first
day the hub goes by whether the machine reports a battery. Placement weighs
availability only for disposable work, so a guess that is wrong at first
changes where little goes.

The hub keeps the history in its own state. It counts its own machine as
connected while its daemon runs with the machine awake. The rule's numbers are
fixed, not settings.

## At risk

A joined machine is at risk while it may soon go dark, as
[at risk](../reference/network.md#at-risk) lists. An announced sleep or shutdown
puts any machine but the hub's own at risk. Walking away and a low battery put
only an `intermittent` machine at risk: a headless `always_on` machine reads as
idle nearly all the time. So an `intermittent` machine reads the lid and idle
state whatever its `keep_awake`.

The machine works the flag out itself, since only it reads its lid, idle state
and battery, and reports it with its capacity. A false alarm moves nothing:
the flag clears once its cause ends. A link that drops while the last report
said the machine was at risk counts as going dark, since a machine can lose
power or its network before it announces anything. A link that drops while
the machine was not at risk is silence, which starts no second copy. So is a
link that drops after the machine announced a
[planned restart](#planned-restarts), until the restart's window ends. A link
that ends with the hub's own daemon, or that the hub stops itself, says
nothing of the machine, so the hub's restart counts no machine as gone dark.

## Packages on the hub

An `intermittent` machine keeps the latest package of each of its spaces on the
hub, so their work outlives the machine going away. It is the package
`shoal move --keep` builds, but under the space's own ID, built without
stopping its agents. A workspace still preparing has one too, which
carries the inputs of its preparation as a [hand-over](#hand-over)'s does.
The machine sends a space's package when it changed, at
the times [packages on the hub](../reference/network.md#packages-on-the-hub) gives,
each over a stream of its own. It reports with each space since when it has
changes the hub's package lacks. These times are fixed, not settings. As its
link opens, after any change of its availability and before it announces a
sleep or a shutdown, it asks the hub which of the spaces listed under it lack a
package, since the hub may have dropped some meanwhile, as an `always_on`
machine's below. A space another machine took over is listed under that
machine, so the record that its retirement compares the copy with stays.

The machine records where sending each space's package stands as one state,
an operation of its operations kind:

- **current**: the hub keeps a package that holds what the space had at the
  last look;
- **changed**: the space has changes the hub's package lacks, since a time the
  state keeps;
- **sending**: a package is on its way, recorded before its stream starts;
- **retrying**: the last send failed.

A look decides each move from the state and what it found, and the send's end
decides the next. A sending state that no claim of the daemon's run carries
out was cut off, so a look finds its space changed. A failed send waits the
spacing before it tries again, even at risk, since each try builds a whole
package. A look holds back a space that the machine's last answered
[report](#the-directory-of-spaces) does not list, as just after its start,
since the hub refuses a package of a space it does not list under the machine.
The next answered report that lists it wakes a look at once, rather than the
spacing. A sleep's, a shutdown's and a hand-over's final packages go through
the same states, so each waits for the send under way.

A machine [at risk](#at-risk) sends a changed space's package at once, without
the spacing, so the hub's copy lags its work as little as it can. While it
announces a sleep or a shutdown, the announcement sends them, and the regular
look stands aside so no package goes twice in the platform's short window. For
a space the hub does not list yet, the announcement first asks for a report
that lists it, and sends no package the hub would refuse. An `always_on`
machine keeps packages on the hub only while it is at risk or dark, since it
otherwise stays reachable. The hub forgets them once the machine reports it is
out of risk, by what its store records, so a reconnect or a restart of the hub
changes nothing. A package of a space a hand-over sent stays, as do the later
ones of that space, since a pause leaves the machine out of risk while the hub
may still continue the space from it.

The hub keeps one package per space, the latest, with the start its agent would
make, which places a takeover. So frequent packages leave its disk as it was.
It replaces a package only once the new one arrived whole, and refuses one its
machine built before the one it keeps. A machine uploads one package of a space
at a time, a hand-over's included, so a package it builds later, such as a
shutdown's or a hand-over's final one, also arrives later, though both name the
same second. It refuses new packages while its disk is below the overload
warning threshold.

The hub records each package it keeps as one state, an operation of its
directory's operations kind that goes with the space's listing: **kept**, or
**handed over** for a package a hand-over sent and the later ones of the same
machine. One decision drops a package, as its space or machine changes:

- the directory lists the space under another machine or none, as once the
  space ends on its machine, moves or is taken over;
- its machine retires its copy of a space another machine took over;
- the hub revokes its machine;
- its machine reports that it is out of risk, unless a hand-over sent the
  package.

So no package outlives its space's listing on the machine that sent it.
`crates/shoal-hub/specs/packages.qnt` models both sides' states, as
[the spec](states.md#the-spec) describes for specs.

The hub's own machine sends no packages, since it has nowhere else to keep
them. It counts as connected, so no other machine takes its spaces over from
them. It keeps a package only as it hands a space over once
[paused](#pauses).

## Taking over a space

A space continues on another machine from its package, as after a
`shoal restore` of an offline machine's space, a [hand-over](#hand-over) or a
[takeover after going dark](#takeover-after-going-dark). That machine imports the
package under the space's ID. The import's claim makes the space that
machine's.

The hub returns the package's origin URL with the removal record. A
[restore](spaces.md#restoring-a-space) checks a batch's chosen parent against
the local repository for that origin before opening any space. If the import
will clone the repository, the check uses the origin for a parent on another
machine and leaves the clone to the import.

A workspace on a branch continues from the newer of its package and its
branch as pushed, since a machine may push after its last package. The import
fetches the branch from the remote it pushes to and compares it with the
package's HEAD. Where the branch holds the package's HEAD, or diverged from
it, the workspace continues from the pushed commit, since a push published
it, so its next push neither conflicts with nor rewrites that work. A
checkpoint named `Takeover package` keeps the package's own commits and files
where the branch lacks them. Otherwise it continues from the package, whose
unsaved files apply only on its own HEAD. A remote it cannot read leaves the
package's copy.

The message that tells the agent of a space taken over where its space moved,
as any move's does, also says when the machine it left built the package.
It says that work after the package stays on that machine when the machine
went away rather than handed the space over. A workspace's agent also hears
which copy its worktree continues from, with the checkpoint kept of the
package, and that a rebase or merge in progress there was cut off, since a
package holds a worktree's commits and files rather than a Git operation.
The agents of the chats the package carries hear the same of the package.
Each alert is queued as its space opens, before the import queues the agent's
restore, so [the first prompt carries it](moves.md#to-a-joined-machine).

A machine that last reported the space moved away runs it no longer, though
the hub lists the space there until that machine reports its end. So no
machine takes the space over from that machine's package.

The takeover claim records the package’s last issued notice number for
the former owner. The hub accepts delayed thread changes from that owner
through the package’s number. For deferred changes it compares the original
number behind the reservation. Later edits belong to the diverging copy.
The hub acknowledges them without forwarding them. When the space
returns in a package, the claim includes the former owner’s last issued
number. The hub keeps ignoring changes between the takeover cutoff and
that number, even if the outbox submits them after the return. The
machine can submit new changes above that number.

Each machine marks the completion or undo it issued locally. When a
space returns, its package can carry an earlier number than a divergent
local change. The import replaces that local decision and its receipt
with the returning owner’s decision. If the package has no completion
history, the restore reopens threads the divergent completion closed.
The machine keeps its delivery counter so it never reuses an ID.
A receipt from another machine alone cannot trigger this replacement.

The machine it was taken from retires its copy through the removal path once
its link opens. The hub asks for one space per call, so a slow removal loses
no other space's answer, and keeps its record of the takeover until the answer
comes. A space that came back to that machine meanwhile stays. The hub skips
it while the machine claims it, or while the directory lists it there and no
other machine claims it. The report that spends the machine's claim ends the
record, as does a skip of a space listed there that no machine claims, such as
after the takeover's claim was abandoned. A listing alone ends nothing while
another machine claims the space, since the machine a takeover leaves stays
listed until the claimant reports. A workspace whose copy changed after the package first hands
that work on: the machine takes a checkpoint of its copy and sends it, with
the bundle of its commits the default branch lacks, to the machine the hub
lists the space on. That machine keeps it as a checkpoint named for the
machine it came from, and alerts the space's agent with its number. Nothing
merges on its own, since only the agent knows which of the two copies' work
to keep. A retried retirement takes a new snapshot of the same files, and the
space's machine keeps no second checkpoint of it nor tells the agent again.
Work that does not arrive stays in the retiring machine's removal record. The
user hears of each copy that changed, with where its work went.

A move of the copy under way keeps it until the move ends, with its agents
stopped. A move that ends with the copy still there restores none of them and
tells the hub, which then has the machine retire it. Once the daemon restarts,
it no longer remembers that the copy retires, so the move restores the agents
until the hub asks again at the next link. A move that waits for its agent's turn has not
begun, so it goes with the copy.

The hub records each link of a machine as it opens, with the daemon run that
registered it, and its end. A link of an earlier run ended with that run. The
write that records a takeover reads whether the machine it takes the space
from has an open link, and a link records itself before it asks its machine
to retire the spaces taken over. So either the takeover sees the link and is
refused, or the retirement sees the takeover.

Silence alone never starts a second copy. A machine that lost only the hub
keeps working. So the hub only alerts the user once an `intermittent` machine,
or one that went dark, has been unreachable for 30 minutes while its spaces
had something to do.

## Hand-over

A hand-over separates **placement**, **release** and **ownership**.
Choosing a destination cannot give it permission to start. The source
might have timed out before hearing the choice.

1. [Save sessions first](power.md#the-save-first-stop). Send final
   packages concurrently. Only complete packages qualify. Keep work
   tied to local inputs on the source. See [eligibility and recovery](../reference/network.md#hand-over).
2. Place each space on another connected machine by its own profile.
   Under a non-local policy, repository work with an origin that is
   heavy everywhere it fits can enter [the pool](#the-pool). Keep the
   package and reconsider on capacity changes if no machine fits.
   Never substitute another agent tool.
3. Require release for the specific placement the source saw. Calls
   can arrive out of order. An old release must never authorize a new
   transfer. After release, exclude other claims by space ID even if
   the directory no longer lists the source.
4. On a lost release reply, suppress local restore. On reconnect hold
   the release claim through recording the hub's answer. If the source
   returns before a destination wins, end the pending transfer so late
   releases fail. Otherwise retire the source copy. [Readers](spaces.md#readers)
   lose access when either side leaves.

A pooled hand-over references the package and retains the original
priority, tier and creation time. Exclude the source from bidding.
Record the winner and continuation together. Hold its slot through
import, setup and agent start, even if reporting ends the hand-over
earlier or setup spans a daemon restart.

### The hub's record of a hand-over

| State | What can happen next |
| --- | --- |
| `placed` or `kept` | Wait for source release with or without a destination. |
| `released` | Place again, wait for a bid or continue on the chosen machine. |
| `continuing` | Ask that machine to import. |
| `importing` | The claim stands. Reconcile with the destination. |
| `claimed` | Retire the former owner's copy. |

Persist transitions before remote effects. Restart from the recorded
state. A failed continuation before claim can leave the space at its
source. Once claimed, a successful reply or a report listing the space
can finish the transfer. Accept the report in the write that drops
the package.

If the import reply disappears, ask the claimant about preparation.
**Never import again.** The destination recorded the space before
claiming it. Its absence now can mean removal or an import left for
restore. Replaying the package could resurrect a removed space.
Keep retirement pending even if the destination listing disappears.

### The machine's record of a hand-over

Record `packaging` before opening the stream and `placing` after delivery.
Persist `unconfirmed` **before** sending release or suppressing restores.
Keep that record until the space resumes or the hub confirms transfer.
Otherwise a crash can leave stopped work with no route back.

Hold a claim while clearing restores and setting the waiting launch
aside as failed. Reconciliation must wait for that claim or it could
resume work just before the cleanup clears it. On refusal resume before
recording `stayed`. The hub machine reconciles its own releases on unpause.

A later hand-over skips `released` and `unconfirmed` spaces but can retry
one interrupted before release. Shutdown packaging skips transfers
unless the space stayed. On return keep unresolved records. See
[handovers.qnt](../../crates/shoal-hub/specs/handovers.qnt).

## Shutdown

A shutdown is no silence. Every machine joined to a hub, but the hub's own,
tells the hub as it shuts down, whatever its availability, and the hub then
[waits for it](#takeover-after-going-dark) as for a sleep. So a reboot inside
the wait moves nothing.

The [save-first stop](power.md#the-save-first-stop) runs first. Once it ends,
the machine sends the notice a [sleep](#sleep-announcement) sends, then the
final packages, as a sleep sends them. It leaves out the spaces a walk-away's
hand-over sent or sends. Its notice names the spaces with something to do as it
read them before the stop, and those whose agent the stop saved mid-turn, as
its record says, which the hub keeps with the record that it went dark, since
the stop leaves no agent working and a stopped chat never reads as queued. Only
the sending has to fit in the shutdown's window. Under logind that is its delay
limit. For a signal it is a budget of its own, which the service's stop timeout
adds to the drain's, so a slow hub never cuts the daemon's drain short.

The machine restores its spaces at boot. One that comes back after the hub
took some of them over retires its copies once its link opens.

A cancelled shutdown tells the hub that the machine stays, so the hub forgets
that it went dark.

### Which stops count as a shutdown

The daemon cannot tell a shutdown's signal from a logout's or a service
stop's. macOS announces no shutdown at all. So on every platform, every signal
Shoal did not send itself counts as a shutdown, as its agents stop anyway.
Shoal's own restarts, by `shoal daemon restart` or onto an update, go through
its control path and announce a [planned restart](#planned-restarts).
`shoal daemon stop` tells the hub nothing, so its link's end counts as any
drop does.

## Planned restarts

A daemon that restarts, by `shoal daemon restart` or onto an update, tells the
other side of its links so just before it exits. A machine tells the hub, and
the hub tells every machine. The notice waits a few seconds at most, so a hub
that does not answer never holds a restart back.

The hub records a machine's notice in the machine's record, with its time, so
a restart of the hub keeps it. The link's end after the notice is silence, and
starts the restart's window. The window lasts a fixed 10 minutes from the
drop, not a setting, since a restart takes seconds and an update's download
happens before it. The machine's return, as
[Takeover after going dark](#takeover-after-going-dark) defines it, forgets
the restart.

A machine that has not come back when the window ends, and whose last report
before the drop said it was at risk, counts as gone dark from the drop. So a
machine that died during its restart is
[taken over](#takeover-after-going-dark) on the same schedule as one that
announced nothing. The record keeps the risk with the drop, since the hub's
own restart forgets the reports it keeps in memory.

During the window, the machine counts as connected for the alerts and
escalations that wait for an unreachable machine: a thread's or approval
request's escalation past an offline coordinator, the hub's alert about an
unreachable machine, and its alert about a machine it refuses for its version.
Each counts the machine's absence from the window's end. The directory carries
the window's end with each machine, so every machine's escalations read it.

A machine records the hub's notice with its time, until the hub welcomes it
again. Nothing acts on that record yet.

`crates/shoal-daemon/specs/machines.qnt` models the notice, the window and its
end. Its invariants include that no machine whose only absence is a planned
restart within its window counts as gone dark.

## Sleep announcement

An announced sleep is no silence either. Every machine joined to a hub
announces its sleep, whatever its availability. On macOS it acts on IOKit's
will-sleep notification, whose acknowledgement it delays. On Linux it acts on
logind's `PrepareForSleep`, under a sleep delay lock.

The machine first sends one small notice, naming each space whose package lags
and since when. So the hub learns of the sleep however little else fits. It
then sends the changed packages, one stream per space, all at once, until the
platform's allowance runs out. An `always_on` machine keeps no packages, so it
sends every space with work instead.

The machine then keeps its link closed and admits no queued work until it
fully wakes. So a dark wake neither cancels the wait nor races a takeover.

## Takeover after going dark

A machine goes dark once it announced a sleep or a shutdown, once its link
dropped while it was [at risk](#at-risk), or once the window of a
[planned restart](#planned-restarts) it was at risk for ended. Once a dark
machine has stayed away its `takeover_after_minutes`, the hub moves each of its
spaces that
[has something to do](../reference/network.md#takeover-after-going-dark). An update
the hub held for a space while the machine is dark takes the space over as it
arrives. It moves the space whatever its package lacks, as a
[hand-over](#hand-over) does, and what it held for the space
[follows it](#offline-machines). A space stuck on a dark machine costs more than the work
its package lacks, which packages sent each turn's end and every 10 minutes
keep short. The alert that names where the space went says how much of the
machine's work its package lacks, from what the machine reported as it went
dark.

A package carries the launch of the space's agent that had yet to start,
which the machine it went to keeps as a
[restore](../reference/removal.md#restore-a-removed-space) does. The dark
machine keeps its own until it retires its copy, so it may start that
launch on waking first, as it may restore its stopped agents. A package
of a workspace still preparing carries the inputs of its preparation, and
one of a space with `shoal run` commands carries those, as a
[hand-over](#hand-over)'s does. A shutdown of the machine or its daemon
first ends each of those commands that waits for memory, keeping it for
`shoal resume` on the machine. The daemon ends its run in the same write,
since a daemon that stopped accepting connections hears no runner, so the
final package carries none of them and a takeover reruns none elsewhere.

The hub tries to take each space over once while its machine stays dark. Its
store keeps the spaces it tried, so a restart of the hub tries none again.
A space whose task goes to the [pool](#the-pool) waits there as a hand-over
the hub carries on, recorded as released to no machine, until a machine wins
it. The write that records it reads the dark machine's link, as a takeover's
claim does, so a machine that came back meanwhile keeps its space. The
same write keeps the space's package as a hand-over's, so a machine chosen
before the dark machine returns still imports it. A space
no machine can take waits on the dark machine, and the hub tries again as
each machine reports its capacity. The machine retires the copies taken over
once its link opens. One that comes back within its wait keeps everything.

A machine comes back once its link opens, or once it proves its key in
answer to a refusal of its version, as [Versions](#versions) says.

The hub hears no end of a link it refused, so it treats the silence of such
proofs as one. It records the time of each proven refusal of a machine, and
the risk it last knew of it. A refused machine sends no reports, so that risk
comes from its last report, its going dark, its planned restart's drop or its
earlier refusals. A refused machine tries its link again at most the longest
wait of its link's backoff after its last try. Once the hub has heard no proof
for that wait and a grace, 15 minutes in all, a machine it knew at risk went
dark at its last proof. The silence counts from when the hub began listening
without a gap, when that came later: its start, or the end of a gap between
its looks for silent machines, as while its own machine slept. So a hub that
was down or asleep takes over no live machine's spaces. A
refused machine works on while the hub takes none of its packages, so each of
its spaces lags from its link's end at the latest.

Each machine sets its own wait, since only its user knows how long its
absences last. It tells the hub the value with its availability, and the hub
keeps the last one in its store, beside the record that the machine went
dark, so a restart of the hub changes neither.

## Walking away

The machine decides presence locally and reports whether it admits work.
Apply that decision to local admission and remote placement together.
See [power settings](../reference/machine.md#walking-away) for platform
differences.

## Pauses

Persist the pause across restarts. Refuse unpause until transfers finish
so a local restore cannot race a remote start. Record the stop unfinished
in the pause's write and finished once its hand-over ends, so the next
daemon runs a stop a restart cut off again. It waits for the surviving
wrappers to reattach first, since a stop ends an unattached agent's
processes without saving it. The hub must still route
requests and follow the forge while its own work is paused.

## Placement

The daemon decides the machine a start goes to before it reads anything
for the start that differs between machines. One decision takes the first
rule that applies:

1. `--machine` names the machine. A start that names the caller's machine
   needs it.
2. A start that needs the caller's machine stays there: one whose agent runs
   in the caller, as below, and one with `--path`, a repository's setup or a
   `--base` that names a space.
3. A start in an existing workspace, with `--in`, goes to that workspace's
   machine.
4. A start that reopens a workspace, by its branch or issue, goes to that
   workspace's machine.
5. A copy of a workspace's files, with `--copy`, goes to that workspace's
   machine, which copies them without carrying them.
6. A start whose space works in an existing worktree, with `--write`, goes to
   its home when no rule above fixes a machine. A start those rules send
   elsewhere works in a [replica](spaces.md#replicas) there. While the home is
   offline, the start goes to the caller's machine if that has a replica.
7. Otherwise the hub chooses, among the machines that register the start's
   repository, or any machine for a start without one: a heavy start waits
   in its [pool](#the-pool) for their bids, and the placement policy places
   any other.

The worktrees and workspaces that `--read` names fix no machine while
their machines are connected, so a start that reads one runs on any machine.
It reads the worktree, or a [replica](spaces.md#replicas) of it on another
machine, which keeps the home's files. Under rule 7, the placement policy
prefers a machine that holds a worktree the start reads or writes: its home
first, then a machine with a replica, since neither sets up a new copy
before the agent starts. A machine with room still goes before one of them
without. The caller's machine names the copies it knows of, of the worktrees
the caller may read: each worktree's home, its own replica, and for a home
of its own, the machines with a replica.

A workspace read is located only through its machine, so when no rule above
fixes the machine, a start that reads a workspace on a machine that is not
connected is refused before it is placed. A start that reads a worktree
whose home is not connected stays on the caller's machine if that has a
replica, and is otherwise refused before it is placed. When a rule above
fixes the machine, that machine refuses the start in the same cases, and
its own replica stands in for an offline home.

Only spaces in the caller's scope count for rules 3 to 6, so neither the
start nor its refusal reveals where any other space runs. Under rule 6,
a start that names a worktree the caller has no such access to is refused
before its machine counts. The home checks that for a worktree elsewhere.
Under an earlier rule, the machine the start goes to checks the access, which
its replica may already give. Two facts that
point to different machines refuse the start, such as a workspace it
reopens on one machine and one it copies on another. The refusal names each
fact's machine and what brings them together: `--machine <name>`, or `shoal
move <space> --machine <name>`. A start whose machine these rules fix on a
machine that is not connected is refused, naming it.

Blockers fix no machine. A machine's queue waits for any space of the
network, as the hub's directory lists it, so a start held on a space goes
wherever these rules send it, as [Blockers](queue.md#blockers) says.

A copy whose machine rule 1 or 2 fixes elsewhere, and a copy of a
checkpoint, which the hub places, carry the copied files to the machine
they go to, as [What a launch carries](#what-a-launch-carries) says. So
does a fork its forked session.

A copy of a workspace that waits in the [pool](#the-pool) waits there too,
since no machine has its files yet. The hub offers it to no machine until
one claims the workspace, then only to that one, which runs the workspace
from its claim on, before it first reports it. It grants the copy by
where the workspace runs as the bids close, so a bid from a machine the
workspace has since left loses. A stop of the workspace frees its agent's
slot before the workspace is ready again, so that machine may win the copy
while the workspace still stops; the copy's preparation then waits for it.
A copy whose workspace leaves the network first is offered as any start,
and fails on the machine that claims it, as its coordinator hears.

A heavy start that rule 7 leaves to the hub waits unplaced in its pool even
while some machine has room. Machines bid for it
with the room they have as they bid, so it goes where it starts soonest,
rather than where capacity reports up to 15 seconds old said it would. The
bid window adds a few seconds, which is small next to setup. Any other start
goes to its machine at once, and that machine's own [queue](queue.md) and
admission decide when its agent starts. Placement never moves a space once a
machine prepared it. Rebalancing running work is a [move](moves.md).

A start that `--machine` sends elsewhere keeps the caller's
[focus](terminals.md#focus) decision. When the start would open focused here,
the user waits for its agent, which skips the queue there, and the caller
attaches to it. So a chat the user talks with, or a mode with `focus = true`,
opens in front of them on any machine. That
machine picks the agent of a start that names none, so the caller learns it
only from the answer, and reports a start whose agent runs in an app as a
background start.

A start whose agent would run in the caller's terminal is placed too, since
the terminal attaches to an agent on any machine of the network. The machine it
goes to starts the agent detached. Placement never lets a start skip that
machine's queue: it skips it only where it would skip the caller's, as with
any start that would open focused on a terminal. The caller then
attaches to the agent as `shoal attach` does. A start that queues there
reports its machine and queue entry and returns, as a background start does.
Some agents that would run in the caller need the caller's machine, which the
launch records apart from whether its agent runs in the caller:

- one `--here` asks for, since the caller chose this machine's terminal, so a
  machine that cannot run it refuses the start instead;
- one that runs its own way, outside Shoal's terminal hosts, which nothing
  attaches to from another machine;
- one a caller without a terminal waits for.

Those starts stay, and so does one whose agent a space's process runs, since
`shoal attach` refuses that process.

A start the policy placed is settled on its machine, which may drop out
before the start reaches it. Its caller then places it again without that
machine and settles it again there, in the same dialogue: a terminal is
asked again for any choice the new machine leaves open. A start that rules 1
to 6 fixed is refused instead, naming the machine that dropped out.

Keep placement in `shoal-schedule` as a pure decision over the same
snapshot an external placer sees. Return reasons for both selection and
exclusion. Report missing tools only for starts that require them because
shared configuration can name tools intentionally absent on a machine.

### The pool

The hub keeps the starts that wait for a machine in its store, so they
survive its restart. A start sits in one queue at a time: the hub's pool or
one machine's. The pool keeps the CI jobs its machines report too, as
[The hub pools the jobs](runner.md#the-hub-pools-the-jobs) says; this section
covers what both share and what a start does.

A heavy start that needs no particular machine goes to the pool, whatever
room the machines report. It goes there too when only one joined machine
fits it, which then wins its own bid at once. A start is heavy here when it
is heavy on every connected machine that fits it. A light start, one that
skips the queue, one `--machine` names and one that needs the caller's
machine go to their machine at once, as above. So does a fork or a copy of
a checkpoint, whose session or files only its launch carries, a copy of a
workspace a machine runs, which goes to that machine, and one whose base
only the caller's machine has, since a claimer starts it from the origin. So
does one the caller's machine refuses to settle, such as one that names a
mode, agent or git profile only another machine defines: the caller's
machine settles a pooled start under its own config, and the machine
placement chooses settles one it refuses under its own. Under
`local`, no start goes to the pool.

Machines report completed removals by permanent ID with their records
of removed spaces. A live listing takes precedence. A claim clears prior
completion. A report must carry a reply revision later than the claim
to prove the machine took its completion snapshot afterward. Otherwise
the hub asks for a fresh report. A fresh report can release a wait even
while the claim remains. The hub remembers the latest claimant after both the
claim and listing end. When the hub promotes a conflicting copy, that
copy takes ownership of completion reports too. A delayed report from
an earlier owner cannot release a wait. A joined machine uses only
completion reports the hub accepted, even for its own removed spaces.
An archive import can leave a removal record on the previous owner.
When importing a space to reopen it, Shoal clears the archive’s completion
before saving the record. A move of a removal record alone preserves it.
Before claiming the ID, the restoring machine discards its retained
completion. Even a failed restore could otherwise report the previous
completion under the new claim. The machine claims the ID before reopening
the space even if the hub lists no owner. If the machine restores or imports offline,
it records the ID until the hub accepts that specific restore.
While that report is pending, the machine ignores earlier completion for
the ID. The hub transfers completion ownership even if the restored space
has already ended. If another machine still runs or claims the space,
the hub hides completion from all dependents until a later report settles
the restore. The hub names each accepted ID in its reply.
Neither machine reports completion while its transfer awaits settlement.
Cancellation of a pooled start supplies no completion, so dependents
keep waiting when its listing disappears.

A start held by blockers waits in the pool as any other start does. Its
record carries what holds it, each named as every machine reads it: a space
by its ID, a queued agent by its space, and an issue, PR or CI run by its
URL, with the issues its own issue's forge records as blocking it. A space's
number would pass to another space once its own is removed, so the record
names by ID the workspace it copies too. Each machine judges them as it
judges its own entries' blockers: a space by the hub's directory, and an
item by its own forge reads, so the hub reads no forge. The start ranks in
each machine's queue, but no machine bids for it until its blockers clear
there, as [Pooled starts](queue.md#pooled-starts) says.

The caller's machine says whether its start may wait in the pool, since only
it knows what the start carries. The hub then sends it to the pool or to a
machine, and a start sent to the pool needs no machine `balanced` ranks.

A space that leaves its machine, handed over or taken over, waits in the
pool by the same rule, as [Hand-over](#hand-over) says. Its row is no record
of the space, which stays its machine's until another imports it: lists,
the check for another space working an issue and commands go to that
machine's record, and no machine settles the row as a start.

#### One record

A pooled start has one record, in the pool, until a machine claims it.
Two copies of one space, one on the caller's machine and one on its
claimer, must otherwise be kept in step, and each way they disagree loses a
rename or the start itself. The links of the hub's machine record the
assignees it adds for the start in the transactions that write the record.

The caller's machine names the space, numbers it from its spares and sends
the start to the hub, keeping nothing. The record holds the space's number,
name, parent, issue and priority, the start as another machine would run
it, and what the caller's machine vouches for its caller. The hub keeps the
space's number from its sequence while the record lasts. The launch keeps the
mode and agent the caller left open, which the claimer resolves under its
own config.

A call that never reached the hub lets the start go on on the caller's
machine, as with no hub. Any other failure fails the start, naming the
space, since the hub may have kept it: there is no copy to fall back on.

#### Commands on a pooled space

The hub's directory lists the pooled spaces beside the machines' spaces, so
lists, pickers and the check for another space working an issue see them.
`shoal queue` lists them after the machines' queues. Once its claimer reports
a pooled space, the space is the claimer's, though the hub holds its record
until the claimer confirms the grant: the directory lists it as the
claimer's alone, and the hub routes its commands and events there.

A grant gives the machine authority over `set`. Until the first report,
the hub routes edits by the claim and binds the request to the space ID.
The pool supplies the number until confirmation, then the claim keeps
the number. An offline machine cannot accept the edit. A machine still
recording the start refuses changes while recovery could replace its
space. The caller's machine replaces a queued agent's entry ID with the
space ID before forwarding an edit.

For numbered item blockers the hub checks control and returns the start's
space ID and repository URL. The caller's machine uses the configured or
detected forge to expand the numbers to URLs and sends the edit by space
ID. The hub checks ownership and scope again. It resolves space selectors
in the directory and checks removals against the original launch.
One transaction replaces the blockers, reasons, name and priority
on the ungranted record. An invalid change or a grant that wins the race
leaves the entire record alone. Dependents keep waiting on the same space
ID. Clearing the last blocker leaves a manual stop in force.

A command on a pooled space goes to the hub, as one on another machine's
space goes through it. The hub answers `status`, progress reads, `set`,
`stop`, `resume`, `rm` and `queue cancel` from the record, once the scope the
caller's machine vouches for reaches the space through the space above it. It
refuses other commands until a machine records the space. While the hub
cannot be reached, they fail, as for an offline machine's spaces.

`shoal stop` keeps a pooled start in the pool, marked stopped, as a stop on a
machine keeps the space whose queued agent it cancels. No machine is offered
or granted a stopped start, and `queue start` refuses it. Lists show it as
stopped, and `shoal resume` offers it to the machines again. A stopped start
keeps its number, name, issue and the spaces below it.

The pool records an implementing start's assignments and a plan chat's
planning reservation separately. Each counts against a second start of the
same kind and both count for `unowned_issue` triggers. Only assignments
affect the forge. The hub assigns the issue while the start waits,
under its own `[issue] assign` for the start's repository, as for a
space of that repository started there with its agent queued. It owns that
assignment until a claim hands it over, as a [move](moves.md) hands a space's
assignees to the machine it went to: the grant carries the user's logins the
hub added, the claimer takes them on as it records the space, and the hub
forgets them once it confirms. A grant holds the issue's assignee changes, so
the hub adds no login that the grant misses. The claimer then settles the
assignees under its own config, as it resolves the mode and agent the caller
left open. A removal or `queue cancel`, and a claimer that refuses the start,
take the assignees off as a removed space's go, unless another space on the
hub's machine works the issue.
[Assignees on the forge](links.md#assignees-on-the-forge) says how.

A child of a pooled space starts as any child does, since it needs neither
the parent's machine nor its worktree. Removing a space takes the pooled
spaces below it out of the pool, through the hub, as it removes those
other machines run. Removing a pooled space, by `shoal rm` or `queue
cancel`, confirms no spaces below it, so the hub refuses it while it has
any: they go first. A removal of a space above a pooled one takes the
spaces below the pooled one first, deepest first, since no machine runs
it to take them with it.

#### Claims

A machine claims a pooled start or CI job in its queue's admission, under
the queue's gate, so a claim keeps every limit there, as
[Pooled starts](queue.md#pooled-starts) says. The hub offers each machine
the ungranted starts it fits: those whose repository it registered, and
whose mode and agent it can launch, by its latest report. A machine with
`max_heavy_agents = 0` fits no heavy start, so it is offered none and counts
toward no heavy start's scarcity. It offers each machine the CI jobs its
runner's labels cover, as
[The hub pools the jobs](runner.md#the-hub-pools-the-jobs) says. Each offer
carries the task's scarcity, how many joined machines take it, which ranks
it in the machine's queue. The machine reads its offers every few seconds,
and at once when the hub tells it over a stream of its own that the pool
changed.

#### Bids

When a machine's admission picks a pooled task, the machine records a claim
that holds the task's room, then bids for the task. A start's claim holds
an agent's slot, and a job's holds a job's room. The claim records which it
holds. The bid carries the machine's capacity as it bids, its
[seed delay](#capacity-reports) for the task's repository, the longest of
its warmed caches', and whether the
machine starts the work in free room or only by displacing running work. The
hub collects the bids for a task over a window of two seconds and grants the
task to the best bidder.

A start's bid names the revision of the blockers its machine checked. The
machine saves that revision with the bid so a retry after a restart checks
the same offer. The hub excludes stale bids from arbitration and checks
the winning revision again in the transaction that grants the start.
An existing grant stands even when the bidder retries after a lost reply.

A bidder that starts the work in free room goes ahead of one that must
displace. That comes before every other preference, the lifetime stage's
between `always_on` and `intermittent` machines included: displacing pauses
or stops work that runs, while that stage only keeps room for lasting work
that may come. Among bidders
alike in that, `balanced` ranks them over the capacities and seed delays the
bids carry, so a shorter seed delay goes first after the lifetime stage. A
bidder holds a slot for the start, so it ranks as one that starts it now.
Speed decides among machines that can start now, since a bid carries live
capacity and no machine holds its claim back.

The hub grants at once a bidder that is the only joined machine that fits
the start, by last reports, or a bidder in free room that no machine yet to
bid outranks, since no later bid could beat it. A bidder that must displace
waits for the window to close while a machine that fits has yet to bid, since
a later bid in free room beats it.

A job's room is its runner's, which no capacity report carries, so the hub
judges no machine that has yet to bid for a job. It grants a job at once only
where one joined machine takes it, or once every machine that takes it has
bid. Otherwise it grants the best bidder once the window closes. Under the
`local` placement policy, the first bid for a job wins at once. The hub
ranks a job's bidders among the connected machines that take the job, whose
runners poll for its labels.

#### Waiting for a warmer seed

CI jobs and starts that create a worktree from a seed can wait for a
better bid. Extend the window only for a compatible machine with room
and a seed at least one step ahead of every bidder. Bound the wait by
the shortest reported delay among bidders. Waiting longer would cost
more than using the best available seed. Unknown delays cannot extend
the window. [Queue replay](queue.md#pooled-work-across-machines) measures
the trade-off.

A pending answer lets the call end while the bidder holds capacity and
renews its bid on the next pass. Withdraw bids on link loss and reject
late calls from that link. A reconnect needs a fresh bid. Stopping a
pooled start releases the bidders' reservations.

**Keep room for a possible grant.** A repeat bid returns an existing win.
A lost reply, pending bid or claim from before restart can hide a grant.
Even a new call that never left the machine permits release only if no
earlier bid for that claim could still stand. Settle outstanding bids
before taking fresh offers. Drop stale offers on a failed pool read so
local work can proceed.

Only a won job raises seed priority. A [jobserver](queue.md#concurrency)
reserves one job's room and grows locally after launch. Reserving the
full estimate could strand work that can start now.

Forced grants require `skip_queue` and a compatible connected machine.
Check job scope on the caller and hub. A missing confirmation leaves
the grant intact because the winner may already have recorded it.
A runner that can no longer take a job returns it to the pool.

#### Recording a grant

The record stays until the claimer confirms. The claimer records the claim's
step, then runs the start from the record's current contents under the space's
ID and number, which records the space and queues its launch, then confirms,
and the hub drops the record. So a rename or a new priority on the record reaches
the claimer. The launch starts as soon as its preparation lets it, in the
slot the claim held, whatever the limits say then.

A claimer that restarts reads its unconfirmed grants from the hub and
records each, keyed by the space's ID: it confirms one an earlier run
recorded with its launch, records again one it recorded without its launch,
and runs one it never recorded. Until it queued the launch, `shoal done`,
`shoal set` and `shoal move` refuse the space, which a
recording run again replaces, and the claim stays while the hub holds its
grant. A space a hold, a done mark or a space below keeps stays without
its launch instead. The hub withdraws a grant only when its machine leaves
the hub.

A grant of a space handed over records nothing on its winner, which keeps
only its claim: the hub continues the space there, as
[Hand-over](#hand-over) says. The winner forgets the claim once its agents
started there, and also once the hub no longer grants it the space and no
import of it runs: the claim of a space that is there then starts its
waiting agents first, as after a restart cut the import's start off.

#### A stopped job's lower bound

A machine's estimate of a CI job reads only the runs it measured, so a
protection stop raises it on that machine alone, as
[CI jobs](queue.md#ci-jobs) says. The forge cancels the stopped job, and its
rerun reaches the pool as a new job that any machine may claim. So before the
stopping machine records the job to rerun, it tells the hub what the job
needs at least: the floor its own runs set once the stopped run counts, or
the lower bound the job carried, whichever is higher. A stop that tells
nothing, as one within the job's estimate or the less room an idle machine
let it use, sends nothing new.

The hub keeps that lower bound by the job's run, name and set of `runs-on`
labels for a day, as long as the stopping machine waits for the run to allow
the rerun. A later stop of the same job only raises it. Each report that lists
a job of that run, name and labels, waiting ungranted, gives the job the
bound, which the offers then carry. A job of the same name on other labels may
do other work, so it neither takes the bound nor clears it. A machine whose
runner took another job than the one it claimed drops the claimed job's bound
by the same comparison, and tells the hub nothing of a stop before it knows
the job. The [bound model](../../crates/shoal-hub/specs/job_bounds.qnt)
checks this across machines. An upgrade discarded the bounds kept without
labels. Every machine's admission counts the bound as the latest run of the
job's key, as such a stop there would count, so a machine bids for the rerun
only where the raised estimate fits, the stopping machine included. A machine
whose runs make up no margin yet counts the job at the higher of the bound
and the floor its own stops set. A machine
that wins the job keeps the bound with it, and a stop there sends it on. A
hub that does not hear the stop within a few seconds leaves the rerun to the
machines' own estimates, and the stop goes on.

A command or a seed build runs only on its own machine, so its stops stay
there.

#### After a claim

Once its claimer records it, a pooled start is that machine's, as a local
start is, and the hub never takes it back. A [hand-over](#hand-over) or a
takeover carries its waiting launch to another machine, as it carries any
space's, and the claim then settles as recorded. A claim at its first step
stays out of every package, since recovery records it again here from the
hub's grant.

The pool keeps a receipt of each send until its sender says it sends the
start no more. A resend after a lost answer then adds nothing, even once a
cancel or a claim took the start out.

`crates/shoal-hub/specs/pool.qnt` models the pool's record, its grants and the
caller's receipt, each claimer's bid and steps, the heavy slot its claim
shares with the machine's own work, crashes and lost answers among them,
and the claim and number the hub keeps for the space against reports the
hub takes late, as [the spec](states.md#the-spec) describes for specs. It
models a space handed over too, whose winner imports it and starts its agent
in the slot its claim held. In
the spec, only a won claim displaces the machine's own work.

With no hub, or a hub that does not answer, a start goes on on the caller's
machine, as it would without a pool.

### Capacity reports

Capacity belongs to a live link. A connected machine without a report
is undescribed. Allow time for its first report and surface measurement
errors separately so missing data never looks like a missing agent.
A previous measurement can survive a failed refresh.

Report what local admission could start now. Unhealthy memory should
not invite more work. Include repository origins, available modes and
tools, seed delay and demand. Spare a machine when it alone serves a busy
repository. Offline and at-risk peers cannot share lasting work.

Demand reads a week of every space's journal to tell how long heavy agents
ran. Read it at most every ten minutes, beside the store's thread, so
reports do not hold up other work.

Compare speed only on jobs and commands both machines completed for
the same repository. Ignore short medians dominated by startup. Average
log ratios across peers with shared work and leave speed unknown when
there is no comparison.

### Policies

`[machine.hub] placement` picks the policy, as the
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
says.

Resolve the requested mode, labels and agent against each machine's
own report. A mode can have different weights on different machines.
A mode without a repository uses global settings. Unresolved choices
between several label matches count as heavy, as do CI jobs. During
takeover or hand-over respect the existing space's repository context
even when its kind differs from the mode's default.

`balanced` uses ordered stages. Each breaks ties left by earlier stages.
Report the first decisive preference. Use the same ranking for
[bidders](#bids).

1. Require a machine accepting work with the repository, mode, agent
   and capacity for the task. Automatic placement never clones.
   Lasting work avoids [risk](#at-risk). A healthy intermittent machine
   can take it because packages and hand-over protect it.
   If no eligible machine has room, a directly placed start stays on
   the caller’s machine.
2. Protect waiting work that only one machine can run.
3. Prefer intermittent machines for disposable work to leave always-on
   machines available.
4. Prefer the caller for local inputs such as forks and checkpoints.
5. Prefer the home of a worktree the start reads or writes, then a machine
   with a replica of it.
6. Put light work where it interferes least with heavy work. Prefer
   machines that run no heavy agents, then those without heavy waits
   and with spare memory, then those with the shortest heavy queue.
7. Account for recent demand from repositories only this machine serves.
   Use ten-percent steps over a week so rare use has little effect.
8. Prefer immediate heavy admission. A queue delay can erase a speed gain.
9. Prefer shorter seed delays in minute steps. Unknown comes last.
10. Favor faster machines for heavy work and save them on light work.
    Treat unknown speed as average and use factors of 1.25 to damp noise.
11. Break remaining heavy ties by spare memory and then fewer waiting
    heavy agents.

An [external placer](../reference/network.md#external-placement) gets a
bounded wait. Fall back to `balanced` if it cannot supply a valid choice.

## Claims

The hub and each joined machine order their conflicting operations through
[claims](daemon.md#claims) in their own store. An operation that waits on
another machine records its claim first:

- A join or a leave claims the machine's membership, so neither overwrites
  what the other recorded.
- A rename claims the member's name until the machine answers with the new
  one, as each later telling of the name does. So a machine hears its names
  in the order the hub records them.
- A delivery of what the hub holds for a machine claims that machine's
  delivery. So a call a delivery finds sent was sent by an earlier daemon
  run, and the machine may have run it.
- A round of a kind of shared item claims the kind while the machine
  compares its items with the hub's copies and takes them. A copy the hub
  sends waits for the round.
- An upload of a space's package claims the space's upload, so a package
  built later arrives later.

A leave calls the hub only over a link open as the member it leaves as. A
link opened as a member that an earlier leave forgot stays open until the
link reads the membership again, and the hub would revoke that member
instead.

A transaction orders the hub's other conflicts, so they need no claim:

- An admission registers the member's link before it reads the member's
  record again. A revocation records itself before it ends the member's
  links, and the end of the hub role changes the config before it ends them
  all. So either refuses an admission under way or ends its link.
- A joined machine keeps, with its name, the link that brought the name and
  its revision there. A welcome records its own link. A name from a link a
  later welcome replaced, or older than the one kept, changes nothing.

`crates/shoal-hub/specs/membership.qnt` models a machine's membership, its
link and its following of the hub's release, through restarts of either side
and lost answers, as [the spec](states.md#the-spec) describes for specs. Its
invariants are these:

- The membership claim has one holder.
- A machine records only a revocation the hub made, and a leave reports only
  that one.
- The hub serves no link of a member it revoked once the revocation ended its
  links.
- A machine never installs a release too old to read its state. While
  joined, it never takes a release past every one its hub ran since it
  welcomed it.

## The crate's boundary

The `Hub` service keeps the links, pairing codes, vouches and outbox. It reads
the spaces, permissions, messages and approvals it routes across machines
through the crate's interface. Request dispatch, which answers what the hub
forwards to this machine, stays with the daemon.

The hub keeps what it records as record kinds of its schema, which the
store holds in memory and keeps in its change log, as
[the daemon](daemon.md#live-state) describes. So each change of them
reaches subscribers, replicas and history through the log, and a read of
them waits for no queue.
