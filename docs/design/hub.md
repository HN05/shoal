# Hub

This file covers `shoal-hub`: the hub role and its membership, what crosses
machines, shutdowns, sleeps and pauses, and where new spaces go.
[Network](../reference/network.md) says what each command does and how joined machines
behave; this file gives the reasons.

## The hub role

The hub is a role of the ordinary daemon, which `[machine.hub] enabled` turns
on. The user's other machines join it. So the hub needs no server of its own,
and it stays the machine of its own spaces.

The hub and the machines that joined it form the user's network.
The `shoal network` commands act on that set, and "hub" names only the role
of the machine that decides for it.

A user has one hub. It has no failover, and hubs never chain. The hub still
gives each machine an ID at pairing, and every request addresses a machine by
that ID. So nothing assumes that a machine is one hop away.

Every machine connects out to the hub and keeps one link open. It opens the
link again with a backoff spread at random, so the machines a restarted hub
dropped do not all come back at once. The hub never dials a machine, so only
the hub needs an address the others reach.

## The link

The hub's listener serves HTTP/1.1 and HTTP/2 on one port, so a proxy in
front of it may speak either. It listens on loopback by default and handles no
TLS. A tunnel or proxy in front of it provides TLS. A connection sends its
first request within 30 seconds or ends, whichever protocol it speaks.

The link is a WebSocket upgrade over HTTP/1.1. It is one long connection, so
HTTP/2's streams gain it nothing.

Shoal secures the link itself, so whoever ends TLS learns nothing and changes
nothing:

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

From the bottom up, the link has four layers:

1. **The carrier**: a WebSocket, or the byte stream of
   [`shoal daemon connect`](#joining-through-a-command) with each frame its
   length, then its bytes. The handshake runs on it as frames of its own.
2. **Sealed records.** After the handshake, the carrier carries a sealed byte
   stream: records of at most 64 KiB, each a binary WebSocket message or a
   length-prefixed frame, encrypted with its tag after it. Each record's nonce
   holds a channel number beside its sequence number, counted per channel.
   Every record uses channel 0.
3. **yamux**, the multiplexer libp2p uses, over the sealed byte stream. Its
   headers, such as stream IDs, resets and window updates, are sealed too, so
   whoever ends TLS can neither read nor change them.
4. **Shoal's frames inside each yamux stream.**

A change to the handshake or the record cipher, such as Noise, works beneath
yamux and leaves the layers above it alone. A QUIC carrier would have no
yamux: it would seal each QUIC stream itself, with the stream in the nonce's
channel, and offer the same streams.

One task per link drives yamux. It never waits on the rest of Shoal, since
every stream stalls while it does, so the streams it accepts wait in a queue
of their own. The rest of Shoal opens and accepts streams through a handle
that names nothing of yamux, which another carrier can serve too. The hub
runs yamux as its server, a member as its client.

Each side opens at most 1,024 streams at once. A call past that waits for a
slot within its timeout, and does not fail. yamux keeps at most 4,096 streams
on each side, and ends the connection when the other side opens past that.
The two sides' counts lag each other while closes cross, so it is twice what
both sides open together. The connection's receive window is 1 GiB, the
least yamux allows for that many streams. A stream's window starts at 256
KiB and grows as its reader keeps up. yamux sends at most 16 KiB of a stream
at once, so a terminal's frames interleave with a large transfer.

### Calls and streams

Each call opens a yamux stream of its own, which its caller opens. The
caller writes the call, and the answerer the reply. A streaming call's bytes
follow its reply on the same stream, and a duplex call's bytes from the
caller follow the call. So the side that reads a stream opens it, and the
hub and members both open streams.

Inside a stream, each frame is its length, a byte that says what it is and
whether it is compressed, then its bytes. A frame is a message, a call or a
reply in MessagePack; a chunk of a stream's bytes; or the end of what one
side writes, with the error when it failed partway.

- A message holds at most 256 MiB. A reader checks a frame's length before it
  reads the frame, and bounds decompression by the same limit. A sender
  refuses a larger message before it opens the stream.
- A chunk holds at most 64 KiB, before and after decompression.
- A reader takes a stream that ends without its end frame, as a yamux reset
  ends it, as failed. A reader that stops reading drops its stream. On a
  duplex stream, while its own side's writer keeps the stream open, it reads
  on and drops what comes until the end, so the other writer never waits on
  it.
- A writer that stops before its end ends what it writes as failed, so the
  other direction of a duplex stream, which keeps the stream open, never
  leaves its reader waiting. When that end, or a reply, cannot go within 90
  seconds, or a frame or the end went only partway, the writer resets the
  stream.
- A connection error ends every open stream with that error, and fails a
  call that waits for a slot.

An answer that holds a daemon operation keeps it until its reply, or the end
of the stream that answers the call, went and the caller dropped the stream,
for at most 90 seconds in all. So an update never exits between a change and
the reply that reports it.

The hub relays a stream by reading the call from one member's stream,
opening a stream to the other member and writing the call there. It then
copies the reply and every later frame between them without decoding the
chunks. The two streams' windows hold each writer to what its reader takes.
A relay ends once the caller leaves, a duplex caller as soon as it ended what
it sends and dropped the stream.

The link runs yamux over one TCP connection. A dropped link still ends every
stream, and a lost packet still stalls them all.

### Silence

Each side calls a ping, on a stream of its own, every 30 seconds. Any record
counts as hearing from the other side, so a link busy with a large transfer
never looks silent. A side that hears nothing for 90 seconds ends the link as
lost, which ends every open stream.

### Compression

The link compresses before it seals, since sealed bytes do not compress: a
tunnel or WebSocket compression would shrink nothing. Each message and each
chunk goes alone through zstd, against a dictionary built into the binary,
never as one zstd stream across a yamux stream. Both sides run the
same release, so their dictionaries match. The tests' own link messages train
the dictionary; a stale one only compresses less.

- A message goes at level 3.
- A stream's chunk goes at level 1, so that a stream keeps its pace. Its
  frame says whether the chunk is compressed, so the hub relays the chunk as
  it came and only seals it again.
- Fewer than 256 bytes, or bytes that compress to no fewer, go as they are.

The local socket compresses nothing.

Compression before encryption can leak a secret through the length of what it
produces, to someone who adds text beside the secret and watches the lengths.
The link compresses every message type and excludes none, which is safe
because each message and chunk compresses alone against a public dictionary.
Its length can leak a secret only to text in the same message or chunk. A message that
carries a secret, such as a fetched setting value, carries nothing an outsider
wrote.

### Why MessagePack

The link's messages are the protocol's serde types, and there are many.
MessagePack encodes them as they are, with structs as maps of their named
fields, so every serde attribute keeps working and any language decodes a
message without a schema.

- Protobuf, ASN.1 and SBE need a second schema for every type, and proto3's
  open enums break the rule that a closed set rejects unknown values.
- gRPC and HTTP/2 fit neither one long connection nor a hub that calls its
  members as they call it.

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

The hub and its members run exactly the same release, since the protocol
keeps [no compatibility promise](overview.md#protocol). The hub refuses a
member of another release. It reads only the protocol and version of the member's first
request. Its refusal carries its own version, signed over the member's nonce.
The hub records an alert naming the update, and the refused member keeps
working on its own.

The refused member's opening is unsigned, so it proves nothing of which
machine sent it. The refusal of a member the hub recorded, and has not
revoked, therefore also carries a challenge: a nonce of the hub's. A member
whose check of the hub's version passes answers with its signature, with the
key it paired with, over the challenge, its own nonce and the member and
version its hello claims. The hub waits for that answer, at most 30 seconds,
before it closes the link. A proof that checks counts as hearing back from
the member, as a link that opens does: the hub forgets that it went dark and
ends its planned restart's window. It records the version the member runs,
which `shoal hub ls` shows. A refusal without a proof that checks changes nothing,
so nobody who reaches the listener holds off a takeover by claiming to be a
machine.

The challenge rides on the refusal instead of a round trip before the version
check, so a link of the hub's own release costs no extra step, and a member of
an earlier release reads the refusal as before and never answers. The refused
member still counts as offline for alerts and escalations, since it can take
nothing they deliver: the time the hub last saw its link stays.

A member follows the hub's version once that signature checks with the key it
paired with. So nothing between them chooses the member's release. A
downloaded installation installs exactly the hub's release, older or newer,
through `shoal update`'s checks: the copy a [rollout](#rollouts) staged, or
else a download. The daemon's restart on the replaced binary carries its
agents through. The signature also covers the version of the state the hub's
release writes, the sum of its schemas' versions, which any migration raises.
So a member never installs a release too old to read its state.
`[machine] auto_update` turns following off, as it turns off
[automatic updates](distribution.md#automatic-updates).

A daemon whose binary an update replaced refuses to join a hub until it
runs the update, since the hub would take it at the release it is about to
leave. An automatic update holds joins off while it replaces the binary, so
a join waiting on it ends with that refusal.

A member that follows the hub stages its release first, then holds joins
and leaves off while it installs it. It installs the release only while it is
still the member the hub refused. So a machine that left meanwhile, or joined
again at another release, never takes it.

A member follows in the background of its link, which goes on proving its key
to the hub while a download runs, so the hub counts it neither silent nor
[dark](#takeover-after-going-dark). Its follows run one at a time. A follow
installs its release only while no later refusal named another and no link
opened since. So a member that the hub went back to, or moved past, never
installs a release the hub no longer runs.

A Homebrew installation is only told to upgrade, since one package manager
owns each installation.

`shoal update` is the one update command. On the hub or a member, it has the
hub roll the latest release out, or the one `--version` names. A member
installing a release on its own would only be refused, so `shoal update`
never does that while the member reaches the hub. A member the hub refuses
cannot reach it, so there `shoal update` installs the release on the member:
the hub's, which the refusal signed, as following does, or the one
`--version` names. That lets a member that does not follow on its own, such
as one with `auto_update` off, take the hub's release. It refuses the hub's
release when that release cannot read the member's state.

A member that the hub has not refused, but cannot reach now, such as a laptop
away from home, refuses `shoal update`. There the command updates the hub,
which cannot be done until the link opens again. Installing a release on the
member instead would leave it on one the hub refuses, unless the user names
the hub's release, which the member does not know. So it waits for the link,
and `shoal update` tells the user why.

### Rollouts

The hub starts every rollout of a new release: its hourly automatic update,
`shoal update` on any machine, or the binary `brew upgrade` put in place of a
Homebrew hub's. Members never start one. A rollout has two phases. In the
stage, every machine that follows readies the release without switching to
it. The switch then brings them to it. So a member is cut off for its own
restart, not for a download that only starts once the hub refuses it.

The hub records the rollout with its target and each machine's stage, so its
restart keeps it. The record outlasts the hub's own switch, so `shoal update`
and `shoal network ls` show which machines run the release. A request for the release the hub runs ends a stage under
way. A request for another release before the switch replaces the target,
and the stage starts again.

The hub stages the release first, as its members do, since only the release
itself tells the version of the state it writes. A Homebrew hub's replaced
binary is staged already. The hub then sends each connected machine a stage
notice that names the release and that state version, signed for that machine
as its refusals are. A machine whose link opens during the stage receives it
then.

A machine that follows downloads and checks the release into its state
directory, without replacing its binary, and reports its stage: staged,
failed with the error, or won't follow, for `auto_update` off or a
development build. A Homebrew machine tells its user to run `brew upgrade`,
and counts as staged once its binary runs the release. It holds its restart
onto that binary while it holds the notice, so it switches with the hub
rather than ahead of it. A machine whose state the release is too old to read
reports so, which cancels the rollout before the switch. The hub then tells
the user which machine refused and why, and each notified machine lets the
notice go.
After a machine cancels a release it cannot read, the hub's hourly check,
and `shoal update` without `--version`, leave that release alone, so the
same machine does not cancel it, and alert the user, every hour. Naming the
release rolls it out again. A rollout that ended for a failure, such as the
hub's download, is tried again.

The stage ends once every connected machine that follows has reported, or
after a fixed 30 minutes. A Homebrew machine still waiting for its upgrade has
not reported yet. A machine that misses the stage, being offline or slow,
follows once the hub refuses it, as before.

The switch has the hub install its staged release, then hold new
operations and wait for those running, as any restart onto a replaced
binary does. Just before its daemon exits, the hub sends each connected
machine that staged the release the switch, then its notice of a
[planned restart](#planned-restarts). A machine that receives the switch
lets its notice go and installs the copy it staged, and its daemon restarts
onto it the same way, announcing its restart; a Homebrew machine's restart
onto the binary in place goes ahead. So each machine is cut off only for its
own wait, and nothing cuts its work off.

The hub's restart ends every link before the hub hears of it. So the hub
records the planned restart of each machine it sent the switch, with the
risk its last report gave, from the moment it sent it. The window counts
the machine as connected, and the machine's return, or its proof to a
refusal, ends it.

A hub that exits refuses a machine of another release as restarting,
without signing its own release. A machine that switched before the hub's
daemon exited thus never installs the release the hub leaves.

A machine that missed the switch, being offline, slow to stage or one that
does not follow, follows once the hub refuses it, as before: one that
staged installs the copy at once. Following takes over no machine's spaces:
the refused machine's proof of its key counts as back.

The record ends once every machine it counts that follows runs the
release, as its link opening shows, or 30 minutes after the hub's restart,
as long as the hub refuses a machine that follows before it alerts the
user. A machine that has not followed by then is left to that alert.

`crates/shoal-hub/specs/rollouts.qnt` models the rollout: requests, the
hub's own stage, notices, reports, Homebrew upgrades, link drops, the time
limits, the switch, the machines' installs and the refusals they follow.
Its invariants keep the hub from switching to a release it has not staged
or that a machine it counts cannot read, and a machine from switching to
one it has not staged. They also hold that every connected machine runs
the hub's release, that no machine whose absence is the switch's restart
counts as gone dark, and that the record ends once every machine it waits
for runs the release.

### What the hub keeps as sent

The hub and its machines keep some link messages as they were sent, as JSON
of the release's message types, and encode them for the wire when they send
them:

- the calls a machine's outbox and the hub's queue hold;
- the hub's copies of each machine's spaces, repositories and alerts to the
  user;
- the start kept with a package.

Each record keeps the release that wrote it beside the message. A reader
takes only its own release's messages, and leaves out and logs another's. A
changed shape can still decode with defaults, so the release decides, not
whether the message decodes. A wire
change thus drops what an earlier release kept, as the link refuses another
release's messages. A machine's next report replaces its copies, and a call
it kept is lost. The store pins such a message only as JSON, so the wire
changes freely without a migration; [the daemon](daemon.md#record-kinds) says
how the store pins its other records.

## Replicas of other machines

`shoal-replica` holds the catch-up session that keeps a replica of other
machines' protocol records current. The session has no I/O. No daemon runs it
yet, so [the directory of spaces](#the-directory-of-spaces) still serves
other machines' spaces.

A cursor says how far a replica holds a source machine's changes: the
machine, a log ID and a sequence number. The log ID names whoever numbered
the changes, one run of a daemon's view or a hub's store. It never names a
store's change log, since the view publishes changes under sequence numbers
that an earlier batch used. A sequence number of another log says nothing of
what the replica holds.

The session looks up a cursor by source machine and record kind. The state
kinds hold a machine's current state: repositories, spaces, links, reported
sessions, threads, approval requests and alerts. One stream numbers a
machine's changes to all of them, so they share one cursor per machine. A
kind kept as history, such as usage summaries, can later keep a cursor per
machine of its own.

- When the link opens, the session asks for each listed machine's changes
  after its cursor, or for a snapshot of a machine without one.
- The peer resumes a cursor of its own log at or above the sequence number
  through which it expired the machine's removal markers. Any other cursor
  gets a snapshot, since the replica may hold a record whose removal the
  peer forgot. `catch_up::answer` makes this decision for the peer.
- The peer answers every catch-up with a delivery, an empty batch when
  nothing changed, since only a delivery that applies ends the session's wait
  and makes the machine current. It forwards a machine's later changes only
  after that answer, each batch after the sequence number through which it
  last sent the machine.
- A batch applies when it continues the held cursor in the same log. It may
  overlap what the replica holds, since a peer sends each record's latest
  value. The session drops a batch older than the cursor. After a gap it
  asks again from the cursor, and for a batch of another log it asks for a
  snapshot. A snapshot replaces the machine's records unless it is older
  than the cursor. The session asks once until an answer applies or the
  link closes.
- The peer's listing names the source machines. The session drops a
  machine's records and cursors once the listing leaves the machine out, and
  asks for a snapshot of each machine the listing adds. It ignores
  deliveries of unlisted machines and deliveries while the link is closed.
- A machine is current while the link is open, a delivery of it applied
  since the link opened, and the peer reaches it. Otherwise its records are
  stale, with the time they were last current: when the link closed, or when
  the peer last reached the machine.

`crates/shoal-replica/specs/catch_up.qnt` models one member's session with
the hub: changes, expired removal markers, machines that join, leave and go
away, a link that closes, and a hub that starts on a new store. The listing
reaches the member in any order with the deliveries. Its invariants keep
records only of listed machines, and once nothing waits on the link, every
member's record as the hub keeps it, current while the hub reaches the
member. Its traces replay against the session and `catch_up::answer`.

## The directory of spaces

Each machine owns its spaces' records. It reports a summary of each space to
the hub as it changes, and every summary whenever its link opens. The hub
keeps a directory of those summaries, never copies of the records. It serves
one view of every machine's spaces from the directory. An unreachable
machine's spaces stay in it, with when the hub last heard from the machine.

Repositories match across machines by their origin, since each machine's
repository IDs are its own.

### Space reports

A machine watches [committed records](daemon.md#announced-changes) before
it reads its spaces for the first report on a link, which carries every
summary. Later reports carry only the summaries that changed and the spaces
removed. The machine keeps the summaries it sent and derives again only
those a change affects, so a change costs work in proportion to its effects
rather than to the number of spaces.

- One watch follows every kind through the subjects it declares for
  [subscriptions](daemon.md#the-view). The daemon maps them to spaces: a
  space's own records, the workspaces of a repository, the spaces of a
  worktree, every party of a thread and the space that made an approval
  request. A repository's record also notes when it was last used, which
  each new workspace writes and no summary reads, so that change alone
  reaches no space. The daemon then reads each
  affected space's facts on its own, such as its listing, threads, pending
  requests, saved work, agent and unfinished branch. Each read still takes
  the machine's executions, agent queue and saved agents whole, which grow
  with its agents and queue rather than with its spaces.
- The machine indexes the summaries it sent by what they read of each other.
  A change to a space's parent, name, mode, state, agent, turn, permissions
  or chat modes derives the spaces below it again, since their permissions,
  modes, coordinator and states read it. A rename derives again the
  summaries that name the space, and a change to an unfinished branch those
  whose stack holds it.
- Holds and registrations have watches of their own, so a change to one
  reads nothing else. Of the spaces themselves, the holds follow only
  which exist and their numbers. A changed registration derives the spaces
  of its repository again. Measured capacity reports on its own signal.
- Agents and commands the daemon tracks in memory change without a commit.
  On the daemon's agent signal, and on the agent queue's signal as a command
  starts or stops waiting, the machine compares the spaces those cover with
  the last pass and derives the spaces that joined or left. A config
  reload and a change of the machine's availability or name derive every
  summary.
- A watch overflow, and a pass every five minutes, read every input again.
  The five-minute pass picks up what no commit or signal announces, such as a
  changed origin or an expired record, and reports even without changes, so
  the hub's answer reaches the machine.

Changes within half a second share one report. A wait that needs a report,
such as one for the hub to list a new space, asks for one at once, and that
report includes every write committed before the request. Changes made while
a report is sent stay pending for the next. A failed report starts over on
the link with every summary.

### One machine per space

The directory lists a space ID under the first machine that reported it.
Another machine's copy, as from a copied state directory, is left out and
routed nothing. Its machine alerts the user. The copy takes the ID once the
first machine's space ends.

An import claims the ID, so a [move](moves.md) hands it over without a
conflict. The copy the move leaves behind, which its machine retires, never
takes the ID back.

A pooled start's grant claims the ID too. A claim lasts until a report of
the claiming machine lists the space. When the machine has neither the space
nor its removal record, and holds no grant of it, a report releases the
claim with the number the hub keeps for the space. The report names the
spaces the machine has and the removal records it keeps from one read, so
a space removed, opened or restored while the machine reads its spaces'
summaries is in one or the other.

The hub's directory lists each claim of a space that no report lists yet,
with the number it keeps for the space. So a copy follows its source, and a
blocker waits for it, while the claiming machine has yet to report it.

A machine may record a claimed space after it wrote a report that the hub
has yet to take. So each report sends back which answer of the hub the
machine heard last on the link, and the hub releases only the claims it took
before that answer. The first report on a link releases none.

The hub orders its claims and answers by revision, not by its clock, which
may step back. Each claim, each confirmation that keeps one and each answer
takes the next revision in the transaction that records it.

A restore asks the hub first and refuses a space another machine runs, or
one the hub [hands over](#hand-over) to another machine. It goes on while the
hub cannot be asked, since a lost hub must not keep the user from their work.
When the machine that runs the space is offline and the hub keeps a package of
it, the restore [takes the space over](#taking-over-a-space) instead.

A machine that moved a space away reports it as delivered until the space
ends there. Its report can reach the hub after the destination listed the
space, and even after the destination removed it, so the hub may list the
space on the machine that ends it. A restore does not count a space that its
machine last reported delivered as running there. It claims the ID instead,
as an import does, so its machine's report takes the ID over. The hub grants
that claim in the transaction that reads the listing and the other claims,
and refuses it while another machine claims the space, so two machines never
restore it at once.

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

A start answers with the number its space keeps, so a selector copied from
the answer names it. A number taken from the spares is kept. Any other may
go to another machine's space, as one taken above the spares or before the
hub's first answer. The start then waits until an answer of the hub lists
the space without giving it another number. A space here that holds the
number an answer gave keeps the space waiting for a later answer. Only the
answers of the hub the machine reports to now count, since another hub
numbers its spaces anew. A hub that does not answer in time leaves the start
with the number it has.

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

Repository numbers form a third sequence the hub holds. One number stands for
an origin, since machines match repositories by it, so a repository selects
the same way on every machine. A repository without an origin has a number
of its own registration. So does a machine's second checkout of an origin,
since a machine holds each number once. Of an origin's checkouts on one
machine, the one holding the origin's number keeps standing for it.

A machine never waits for the hub to register a repository. It gives the
repository the smallest number free among its own, and reports it with that
number. The hub keeps the number of an origin it numbers already. Otherwise
it takes the machine's number while that is free, so a machine that knew the
hub's numbers keeps the one it gave, and else gives the smallest free. It
numbers a report's new repositories in the order of their machine's numbers,
which is the order they were registered. Its answer to each report gives the
machine its repositories' numbers, and the machine takes them. A repository
whose number another takes then moves to its machine's smallest free one,
until the hub numbers it too.

The hub frees a number once no machine registers its origin, as when the
last one removes it or leaves. Each machine's repository record names the
number it holds, so a number stays held while an offline machine's record
does, even when another release wrote that record's summary.

A number the hub gave never changes while what it stands for stays the
same, so only a number the hub has not confirmed moves. A checkout's
number changes only when the checkout comes to stand for an origin: when
it gains an origin, or when its machine's checkout that stood for its
origin goes. It then takes the origin's number, since one number stands
for an origin. It keeps its own when no other machine registers the
origin, since the origin's number is then free to give up.

A machine may report its own numbers again after it lost the hub's answer.
The hub then keeps the numbers it gave, which it reads from its records
before it replaces them, and the checkout it gave an origin's number keeps
standing for the origin.

`crates/shoal-hub/specs/repositories.qnt` models each machine's numbers,
the hub's numbers and records, and reports whose answers are lost, as
[the spec](states.md#the-spec) describes for specs.

### Alert numbers

Alert numbers, to the user and to spaces alike, form another sequence the hub
holds. An unread alert holds its number, since its sender may still withdraw
it by that number. Once the alert is read or withdrawn, its number is free.
The hub holds a free number back for the same quiet period as a member's, and
then gives the smallest number neither held nor held back. So numbers stay
short, and a number someone saw lately does not soon name another alert.

Each machine reports the spares it has left, the numbers its unread alerts
hold, and the numbers its alerts took on their own. Those are numbers above
the highest it knew, taken once its spares ran out or before it joined. The
hub's answer tops up the spares. It confirms each number a machine took on
its own that is free. It gives a new number to one that another machine holds
or a quiet period holds back, and the sending space's agent hears of it while
the alert is unread. A machine takes a spare once, so a withdrawal before its
next report frees nothing early.

A machine keeps read alerts after their numbers are free. When the hub gives
such a number again, the machine deletes the read alert that held it, which
is at least a quiet period old. Lists and follows go by the order each
machine recorded its alerts in, never by number, since a number can be
smaller than the one before it.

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

- It announces the items it follows and the forge hosts it polls, whole,
  whenever they change. Its announcement replaces the one before.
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
computes the item's poller from the announcements it holds.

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

A request that needs the caller's machine is refused for another machine's
space, naming that machine.

When a link closes before the request leaves, Shoal reports that the
destination never received it. A disconnect after sending or a timeout
leaves the result unknown. Both the hub and the caller report this
distinction so the user can check the destination before trying again.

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
machine log and the lookup of who sets up a worktree accept this route. Each
machine numbers its own worktrees, so `shoal setup w12 --machine laptop`
looks up `laptop`'s worktree 12 there. The setup it then runs names its
space, so it goes to that space's machine as any request does. The selected
daemon checks the caller as it would for the same local read.

A machine log subscription carries only the log. The relay checks the
caller's scope while the stream runs. The receiving daemon checks the
vouch at startup, since the vouch expires with the first frame.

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
writer requested.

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

A thread or approval request that waits for a coordinator whose machine is
offline passes on after `[machine.hub] escalate_after_minutes`. It goes to the
next party above with an agent on a connected machine, which space 0 ends. An
approval request whose decider elsewhere lost its agent or is gone passes on
the same way at once.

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
its link opens. A workspace whose copy changed after the package first hands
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

A machine hands its spaces with something to do over at once as its user
walks away under `keep_awake = "handover"`, as it sleeps once they did, or as
they pause it. The
[save-first stop](power.md#the-save-first-stop) runs first. Once it ends, the
machine sends the final package of each space at once, one stream each, with
the start its agent would make. A space whose package did not arrive keeps
its place.

A space has something to do while its agent works on a turn, registered
and has yet to start or report its state, or waits to be restored. The machine
holds its agent queue, then reads these in one read of the store, so an
agent that moves from one stage to the next meanwhile shows in one of them.
Once the stop ended, it adds the spaces whose agent the stop saved mid-turn,
as a shutdown's notice does.

A space whose agent has yet to start goes too when the destination can
queue its launch. The package carries the launch with the IDs of the
spaces and the URLs of the forge items it waits for. The restore keeps
the launch as the space's failed launch until preparation finishes. The
resume then queues the launch in place of any older sessions. The receiving
queue applies the same [blocker checks](queue.md#blockers) as for a local
start.

A launch that needs its caller's terminal, a local session to fork or a
queue entry without a space ID keeps its space here.

A workspace whose preparation has yet to finish goes with its launch. Its
package carries the inputs of the preparation in place of its files: the
branch, the base and whether the repository's remote has the branch. The
links, such as its issue, go as any space's do. The destination records
the workspace from them, so its preparation creates the worktree and runs
setup there as for a new start, then queues the launch. A preparation
built from what only this machine has keeps its workspace here: another
space's branch, as a stacked start waits for, a copy of a workspace,
carried files, a checkpoint, a local branch, a Git profile or a chat's
conversion. So does a base other than the default branch or a remote's
branch, such as a local branch that may hold unpushed commits.

A package also carries each `shoal run` command of the space that runs apart
from its caller and waits or runs, which starts over on the destination.
[The queue design](queue.md#who-owns-a-command) says what the package keeps of
it and when it starts.

A package also carries the [progress](progress.md#what-a-blocker-is) of a
space with blockers, including the steps and their keys. The destination
restores the plan before it restores the agents, so the same blockers hold
the same work.

The hub keeps each package that arrives whole, as it keeps any. It places the
space by its own profile, as it places a start, among the other connected
machines, its own standing in for the caller's. A space in a repository
with an origin goes to the [pool](#the-pool) under a non-local policy when
its agent's next mode is heavy on every machine that fits.
This includes spaces without a worktree.
The hub keeps the package while machines bid. The placement policy sends
other spaces directly to a machine. So under `balanced` the hub
takes what no other machine has room for, when it can launch the space's
agent and, for a heavy agent, runs heavy agents. It writes the placement
back: a machine, or that it keeps the space.

When no machine can launch the space's agent, or none that runs heavy agents
can take a heavy one, the hub keeps the space too. A space never runs another
agent tool than its own, and Shoal installs none. Once its machine released
it, the hub places the space again as each machine reports its capacity,
until the space goes to the pool or a machine. A space in the pool continues
on the machine that wins it, and any other on the first machine placement
chooses. When the machine the space came from registers a link again before
the hub chose one, the space stays there, without a restore, and the user
hears of it, and its task leaves the pool. A choice made first goes ahead, as
any hand-over does, and that machine retires its copy.

A space that leaves its machine waits in the pool as one row, which points
at the package the hub keeps. The row carries the rank the space's work had
on the machine it left: its priority, its own tier and when it was created,
which orders it within its tier. Each machine's admission weighs the row
beside its own entries, with that rank, as it weighs a pooled start, and the
machine it left is offered none. A machine whose admission picks the row
claims an agent's slot for it and bids, as for any pooled task. The grant
records, in the same write, that the hub continues the space on the winner,
which then imports it as the steps below say. Once imported, its agents
start in the slot the claim held, after admission made room for it, without
waiting in that machine's queue again. The row stays until the hand-over
ends, whether the winner has the space or not. The winner's claim holds its
slot until its import ended and the space's agents started in it, though
its report that lists the space may end the hand-over first. A restart of
the winner's daemon keeps the slot while the imported workspace is still
set up, since the import goes on and queues its agents after that.

The machine that hands over reads the placement and says it leaves the space
there. Only then does the chosen machine import the package and queue its
agents' restores. Its word names the hand-over whose placement it read, and
the hub takes it only for the hand-over that waits for it. The hub handles
each call of a link in a task of its own, so a word can arrive after the
machine's later calls, and one from an earlier placement leaves a later one
alone. So a machine that gave up waiting keeps its space. One whose
word went unanswered keeps no restore, since the space may have gone. Once its
link opens again, it asks the hub about each such space whose answer it no
longer waits for. A claim on the release carries it from the question to the
record of the answer, so no other question or hand-over of the space acts
between them. A space the hub chose no other machine for is still its own
and resumes, as `shoal resume` brings it back, and the user hears of it. The
hub's answer ends that space's hand-over, so a word still on its way is
refused once it arrives. A space that went elsewhere retires, as after any
takeover.

A space that leaves a machine ends what its readers there read, and a reader
that leaves ends its own reading, as [Readers](spaces.md#readers) says. No
space follows another to a machine.

From the release until the chosen machine has the space, the hub refuses
every other machine's claim of it, a move's or a restore's. It finds the
hand-over by the space's ID, whichever machine the space leaves, since the
directory may list no machine once that machine removed its copy.

The chosen machine's claim stands though the machine the space came from may
still be connected. That machine forgets the space's restores, so the space
does not come back at boot. It retires its copy once its user is back or its
link opens, as after any takeover.

### The hub's record of a hand-over

The hub records each space that leaves a machine, handed over or taken over,
as one state, an operation of its operations kind of machines whose subject
is the machine the space leaves:

- **placed**: the hub placed it on a machine, wrote that back, and waits for
  the release;
- **kept**: the hub keeps it for want of a machine, wrote that back, and
  waits for the release;
- **released**: its machine released it, and the hub continues it on the
  machine it placed it on, or places it again as each machine reports its
  capacity, or keeps its row in the pool until a machine wins it;
- **continuing**: the hub asked the chosen machine to continue it;
- **importing**: that machine claimed it, in the write that records this
  state, and imports it;
- **claimed**: another machine has it, so the machine it left retires its
  copy.

The record says why the space left: handed over, or taken over while its
machine stayed dark. A pure decision moves the state on each placement,
release, grant, return, claim, answer and retirement, and each step is recorded before the effect it starts
on another machine. The machine the hub asks to continue a space answers once
its import ended. Its answer moves the hand-over from importing to claimed. So
does its report that lists the space, in the write that drops the hub's
package, since the machine may remove the space before a lost answer is asked
again. When the answer is lost, an importing hand-over has the hub ask that
machine again, saying it claimed the space already. The machine answers once
the space is there and prepared. During preparation it watches the space
and its worktree for changes. It answers at once when the space is absent.
The import recorded the space before claiming it, so the machine has since
removed the space or the import left it for `shoal restore` to open.
It never imports the package again, which would bring back a removed
space. A continuing hand-over, which no claim reached, ends, and the space
stays where it was. However it reached claimed, the hub then has the machine
it left retire its copy. A restart of the hub resumes each released,
continuing or importing space from its state, since no claim of the new daemon
run carries its step.

A takeover without a hand-over, by `shoal restore` or
[after going dark](#takeover-after-going-dark), starts in claimed. A placement
its machine never released holds no takeover back once that machine is away.
The operation ends once the machine the space left retires its copy, once that
machine is back before the hub chose another, or once the chosen machine does
not continue it. It outlives the space's listing, so a machine retires its
copy though the space ended elsewhere meanwhile. Whether a machine is leaving
is a field of its member record.

### The machine's record of a hand-over

The machine records each space's hand-over as one state, an operation of its
operations kind, before each step that reaches the hub:

- **packaging**: its final package is on its way, recorded before its stream
  starts;
- **placing**: the package reached the hub, which places the space;
- **unconfirmed**: the machine says it leaves the space, recorded before the
  word goes, and the hub has not confirmed it;
- **released**: the hub confirmed the release;
- **stayed**: the space stays here.

The machine forgets a space's restores, and sets its waiting launch aside as
its failed launch, only after it recorded the release as unconfirmed, and keeps that record until the space either resumes or is known
to have gone. So every space whose restores it forgot has a record that brings
them back. A claim carries the step from the record to the forgetting, and
asking the hub about an unconfirmed release waits until no claim carries it,
so a resume never precedes the forgetting. A release the hub refuses resumes
its space before the machine records that it stayed. The hub's own machine
settles its unconfirmed releases as it unpauses.

A later hand-over leaves out a space that is released or unconfirmed, and
tries one that stayed or that a restart cut off before its release. A
shutdown's packages leave out every space but those that stayed. Once the
user is back, the machine forgets each hand-over but an unconfirmed one.

`crates/shoal-hub/specs/handovers.qnt` models both sides' states with the
links the hub records, and the takeovers that wait in the pool, as
[the spec](states.md#the-spec) describes for specs. Its invariants say that
the space is never lost, that a copy on a machine it left retires, that no
copy outlives its machine's retirement, and that a heavy space goes only to
a machine that runs heavy agents.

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
[hand-over](#hand-over) does, and holds what it held for the space for the
machine it went to. A space stuck on a dark machine costs more than the work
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
[hand-over](#hand-over)'s does.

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

`[machine] keep_awake` decides what a machine does once its user walks away,
as [machine](../reference/machine.md#walking-away) says. Under `handover`, the
machine starts its hand-over at the walk-away or the sleep's announcement,
whichever comes first. It holds the machine awake until the hub confirms the
packages, for at most 10 minutes. It retires its copies once the user is back
or the machine wakes. A shutdown meanwhile tells the hub of every space that
did not go, as any [shutdown](#shutdown) does.

A machine that admits nothing new says so in its capacity, which placement
skips. The daemon reads the lid and idle state every few seconds, and only
while the `keep_awake` in effect is `finish` or `handover`, the values that
act on it, or on an `intermittent` machine, which walking away puts
[at risk](#at-risk). A
[caffeine](../reference/machine.md#caffeinating-a-machine) puts another
level in effect.

## Pauses

`shoal pause` frees a machine on demand, whatever its `keep_awake`, the hub's
own machine included. [Pausing a machine](../reference/machine.md#pausing-a-machine)
says what it stops. Its spaces with something to do hand over as a
walk-away's do.

The store keeps the pause until `shoal unpause`, so it holds through restarts.
Only the user pauses, since a pause acts on every space of a machine.
`--machine` reaches another machine through the hub.

The hub's own machine keeps running its daemon while paused. So it builds each
package itself and keeps it as the hub, placing the space among the other
machines. Unpausing retires the copies that went there too.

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
5. A start whose space reads other worktrees, with `--read`, goes to their
   machine, since a reader reads only worktrees on its own.
6. A copy of a workspace's files, with `--copy`, goes to that workspace's
   machine, which copies them without carrying them.
7. Otherwise the hub chooses, among the machines that register the start's
   repository, or any machine for a start without one: a heavy start waits
   in its [pool](#the-pool) for their bids, and the placement policy places
   any other.

Only spaces in the caller's scope count for rules 3 to 6, so neither the
start nor its refusal reveals where any other space runs. Two facts that
point to different machines refuse the start, such as a workspace it
reopens on one machine and one it reads on another. The refusal names each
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
workspace has since left loses. A copy whose workspace leaves the network
first is offered as any start, and fails on the machine that claims it, as
its coordinator hears.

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
to 5 fixed is refused instead, naming the machine that dropped out.

Placement is a policy in `shoal-schedule`, beside the queue's scheduler, under
the same rule. It reads only a snapshot of the start and of each connected
machine, never the hub's or a daemon's state. It ranks the machines with a
reason each, so a start and an app can say why a space went where it did.
The snapshot and the placement are protocol types in `shoal-protocol`: the
hub sends the snapshot to an `external` placer, and a start's answer carries
the reason. Only the policies live in `shoal-schedule`. The hub's log records every placement, under every policy: the machine it
chose and why, and each machine it skipped and why. A machine skipped as
`no_agent` names the agent the start asked for: that machine's daemon cannot
find the agent's tool on its `PATH`, or its config turns the agent off. The
capacity report does not say which. The start's report says the same, and
the daemon that placed the start logs it. Shoal reports a missing agent tool only
for a start that needs it, never as a standing list: a config shared across
machines defines tools that some machines are not meant to have.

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
[seed delay](#capacity-reports) for the task's repository, and whether the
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

Work that starts from its repository's seed waits a while for a machine
whose seed is warmer: a CI job, and a start whose mode makes a new worktree
without copying one. While a machine yet to bid fits the task and has room
for it by its last report, with a seed delay a step shorter than every
bidder's, the window stays open until the shortest seed delay among the
bidders has passed since it opened. Waiting at most what going without the
warmer seed costs, then going without it, never loses more than twice the
best choice in hindsight, and needs no guess of when the warmer machine
frees. A bidder that cannot tell its seed delay extends nothing, and a warm
machine that is full is not waited for. The bidders hold their room while
the window stays open.

A [replay of several machines](queue.md#pooled-work-across-machines) measures
this window and the seed delay stage against the work the machines recorded.

A bid's call waits at most two seconds for its answer. While the window
stays open past that, the hub keeps the bid and answers that it is pending.
The bidder keeps its claim and bids again on its next look at the pool, which
replaces its bid in the window, and learns there whether the window granted
the task.

A kept bid counts only while its claim holds room for the task. The hub
judges only the bids of connected machines that take the task, and a kept
bid whose machine no longer takes it loses. Once a machine's link ends, the
bids that came on it are withdrawn, and a bid whose call outlived its link
joins no window, so neither counts once the machine reconnects; a claim it
keeps bids again on its new link. A machine may find its link gone before
the hub does, so a bid call that never left it drops its claim only where
no earlier bid of the claim may stand in a window: none the hub answered
pending or left unanswered, counting each claim made before the daemon
started as one that may. A claim that ends takes that knowledge with it, so
a later claim of the same task starts with none. A machine that gives a job's claim back withdraws
its bid for the job, and a hub whose role ends withdraws its own bids before
it drops their claims. A start that `shoal stop` stops takes no bids: each of
its bids loses, and its bidders free the room they hold.

A pooled offer raises no machine's seed build; only a won job does, as
[Waiting commands](queue.md#waiting-commands) says. An idle machine still
builds its seed when the default branch moves, last in its queue, so its
seed delay stays near nothing.

A job that runs under a [jobserver](queue.md#concurrency) bids at one job,
as its machine's admission counts it, and its claim holds one job's room.
Each machine's admission grows it locally once it runs. Bidding at its
whole estimate would keep it in the pool while a machine could start it
now, and the later stages of `balanced` already send it where the most
memory is spare, which is where it grows most.

A grant writes the record's grant as before, and every other bid of the window
loses. A bid for a task the hub already granted the bidder wins again, so a
bidder that lost the answer, or restarted with its claim at the bid, asks
again to learn how its bid stands. A losing bid drops its claim and frees the
room, and so does one that never reached the hub. Any other failed bid keeps
its claim and asks again, since the hub may have granted it: room freed
then could go to local work before the grant's task takes it.

A machine settles its bids first in each look at the pool, so a bid the hub
cannot hear frees its room while the hub stays out of reach. A look that
fails drops the machine's offers, so admission bids for no task it could
not read again, and local work goes on as with no hub. A machine in no network
drops its bids, since no hub grants them. It drops its CI job claims too,
since no hub takes them back: a job queued here stays in the queue as a job
of its own, and one a crash left unqueued holds no room.

`shoal queue start` on a pooled start or CI job grants it to the machine
`--machine` names, or else to the one `balanced` ranks first, as a won bid,
under the caller's `skip_queue` permission. Only a machine that takes the
task counts: one that fits a start, or whose runner's reported labels cover
a job's. A named machine that does not take it is refused, with the reason.
The hub then has that machine record its grants at once, and start a job's
entry at once too, whatever its limits. The machine gives a job back to the
pool, saying why, where its runner no longer runs it, as when it turned the
runner off or passed the job over since its last report. Where that machine is offline, the
hub grants nothing, so the command fails and the task stays in the pool. A
grant the machine does not confirm stands, since the machine may have
recorded it: the machine records it as it next reads its grants, and the
command says so.

A job's command succeeds once the job starts on that machine, whichever of
admission and the command starts it, so a runner that took its entry over
meanwhile fails nothing. It answers with the job's space and number, which
the job keeps while it runs. The caller's own daemon first checks that the
caller's scope reaches a space the job's run is for, as its machine links
them, and the hub checks it again through the spaces its tree holds.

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

The hub keeps that lower bound by the job's run and name for a day, as long
as the stopping machine waits for the run to allow the rerun. A later stop of
the same job only raises it. Each report that lists a job of that run and
name, waiting ungranted, gives the job the bound, which the offers then
carry. Every machine's admission counts the bound as the latest run of the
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

Each machine reports its capacity with its spaces, as
[placement](../reference/network.md#placement) lists it. The daemon measures it
every 15 seconds, and at once as a pause starts or ends or its registered
repositories change. It also measures a second after an agent starts or ends, so
a burst of starts and ends makes one measurement, and the hub places and
offers pooled starts without waiting for the next 15 seconds. It sends a report when
the capacity changes enough to place by. The hub places from the latest report,
never a live query, and keeps it in memory alone.

The report lists, for each of the machine's repositories, what a launch
there starts under that repository's settings: the agents it can launch,
its default agent, and its modes, each with its label, weight and the kind
of space it starts. It lists the same for a launch outside a repository,
under the global config. The machine works them out at each measurement, so
an agent tool installed on the daemon's `PATH` or a mode added to a config
shows in the next report. The report reads the settings as a launch does,
with the mode and rule files beside the global config. The hub matches
agents and modes by name alone:
the machine that runs a start launches that name under its own definition.

A machine's room is what its admission would start now: the heavy agents,
and whether a light one. It follows the readings admission reads, so memory
counts its working set, active page cache included.

While its memory does not read [healthy](queue.md#memory-admission), a
machine reports no room, even where its admission would still start a light
agent. New work there would slow what already runs, so
the hard rules send lasting work to another machine with room.

A change in room sends a report at once. Spare memory sends one only once it
moves by a gibibyte.

A connected machine that has not reported yet is `undescribed`. Placement
skips it as such, never as lacking the repository or the agent. A placement
that meets one first waits 2 seconds for its report, as such a machine sends
one soon after its link opens, then places without it.

A machine that cannot measure its capacity, or cannot build or send the
report that carries it, tells the hub why in a call of its own. Building a
report reads the machine's whole state, so one broken record would otherwise
keep the machine undescribed with nothing on the hub to say so. The hub keeps
the reason in memory, beside the capacity, until a report with a capacity
arrives on the same link, and `network ls` shows it. A machine that measured its
capacity before keeps reporting that one, so a later failed measurement
leaves it described and says nothing.

The report also carries each repository's seed delay: how long until the
machine's [seed](repositories.md#seed-builds) holds the default branch's tip
under the current settings. It is nothing for a current seed, the rest of a
seed build that runs, and a whole seed build for a seed behind, each build
taking the median of the seed build's recent runs. A build that outlasts
that median counts as finishing now. The delay is unknown for a repository
without a seed, without a run of its seed build to estimate one, or whose
tip's build failed, since no build comes until the branch or the settings
change. A machine with two checkouts of one origin reports the shorter delay
it can tell. A seed delay sends a report only once it moves by a minute, so a
running build's countdown does not send one at each measurement, and a bid
carries the delay as the machine measures it then.

A machine also reports how long its runs take: per repository and run key,
the median duration of its whole runs over the last 7 days. It leaves out
runs the OOM killer hit, which ran short of memory rather than at the
machine's speed. It sends the medians with a report when they changed.

The hub derives each machine's speed per repository from these medians. It
compares two machines only on the keys both ran, since machines run
different jobs and commands. A machine's speed is the mean of its log ratios
against each machine it shares keys with, so it stays relative to the
machines that ran the same work. A machine that shares no key with another
has no speed there. The hub compares only the connected machines, and leaves
out medians under 10 seconds, whose startup outweighs their work.

The capacity includes each repository's demand on the machine. Its busy time
is how long its heavy agents ran and its CI jobs and commands took over the
last week. Its agents' time comes from the journal's agent starts and ends,
whose events name the mode that tells a heavy agent from a light one. Its
waiting work is its heavy agents waiting in the queue now.

From the reports, the hub reckons which repositories each machine alone
serves: those no other connected machine that is not at risk has registered.
The other machines then cannot take that work, so placement spares the
machine for it. An offline machine takes no work, and a machine at risk takes
no lasting work, so neither shares any.

### Policies

`[machine.hub] placement` picks the policy, as the
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
says.

`balanced` places by the task's profile. Its lifetime is `lasting` or
`disposable`: a `--disposable` start is disposable, and any other start is
lasting. Its requirements are its repository, by origin, its mode and its
agent tool. A hand-over, takeover or pause places a space by its own
profile, and only on a machine whose mode of that name starts a space in its
repository or without one as it is. Its kind may differ from its mode's, as
for a chat a start without a branch began in `worker`.

The start carries only what holds on every machine: its repository's
origin, the mode and agent it names, the labels of its issue or PR as the
forge gives them, and the kind of space its arguments call for. Each machine
then resolves the rest from its report, as a launch there would: the named
mode, else the one its labels select among the modes that start a fitting
space, else the default mode; and the named agent, else its default agent.
A machine where that mode or agent is missing fits the start no more than
one without its repository, and placement skips it as `no_mode` or
`no_agent`. A start made in a repository with an origin goes only to a
machine that has the repository, whatever its mode: a launch sent to a
machine without it carries the repository's tracked config, which may define
the mode otherwise, and placement never clones. A mode without a repository
starts under the global config alone, as [chats](chats.md) says, so that
config's definition decides its weight and agent on every machine. Its
repository's work is then not its own, so the stages below that read the
start's repository read it only on the machines where it starts in it.

The start's weight is its mode's on each machine, so it can be light on one
machine and heavy on another. Placement weighs the mode the start runs in, so
a caller that picks the mode picks it before placement, among the mode names
the fitting machines report, as
[Settling a start](spaces.md#settling-a-start) says; the hub matches modes
by name. Where the mode is still open, because the caller does not pick and
its labels select several modes on a machine, placement takes the start as
heavy there. A CI job is always heavy.

`balanced` ranks the machines by stages, each a function that yields a key
and a reason. A later stage only orders the machines an earlier one ranks
equal, so adding a preference adds a stage in its place. Each machine's reason
names the first stage that prefers it, so a start can say why it went there.
A stage that only ranks a machine later gives no reason; `network ls --json`
shows what it read. The stages, in order:

1. The hard rules. The machine must fit the start: not paused or away, with
   its repository, its mode and its agent tool, and for a heavy start, heavy
   agents to run, which a machine with `max_heavy_agents = 0` never runs.
   Lasting work goes to a machine with room that is not
   [at risk](#at-risk), since one at risk may go dark. Disposable work goes
   to any connected machine with room, since nothing keeps it. Otherwise the
   start stays on the caller's machine.

   An `intermittent` machine that is not at risk takes lasting work on the
   same terms as an `always_on` one. Its spaces' [packages](#packages-on-the-hub)
   and the [hand-over](#hand-over) carry its work on when it goes, so keeping
   lasting work off it would only leave it idle while other machines' queues
   grow. Placement sets no condition on `keep_awake`: the machine stays awake
   for its work only as its [power policy](power.md) keeps it awake for any
   work. While the machine is there, Shoal never moves its work off on its
   own.
2. Work of another repository avoids a machine where heavy work of a
   repository it alone serves waits now, while another machine fits. No other
   machine can take the waiting work, so the start would only delay it.
3. Disposable work prefers an `intermittent` machine, so the `always_on`
   machines keep their room for lasting work. Lasting work ranks every
   machine alike here.
4. The caller's machine comes first for a start that uses something that
   exists only there: a checkpoint it copies, a session it forks, a
   `--base` that may hold unpushed work, or worktrees it reads.
   Any other start skips this stage, since nothing ties it to the caller,
   and rules 1 to 6 of [Placement](#placement) already fix the starts that
   need one machine. It follows the lifetime stage, so disposable work
   leaves an `always_on` caller for an `intermittent` machine.
5. A light start goes where it takes the least from heavy agents, since
   memory admission gives them the same memory: first to a machine that
   runs no heavy agents, then to one where no heavy work waits, by spare
   memory, then to the one where the least heavy work waits. A light agent
   mostly waits on its model, so what it takes from heavy work matters more
   than any later stage. A heavy start ranks every machine alike here.
6. Work of another repository ranks a machine later the more the
   repositories it alone serves kept it busy over the last week, by steps of
   10% of the week. A share below the first step costs nothing, so a rarely
   used repository leaves its machine ranked as usual. The window and the
   step are fixed values, not settings.
7. A heavy start avoids a machine where it would wait: one where at least as
   many heavy agents wait as its admission would start now, since they take
   the free slots ahead of it. Starting now on a slower machine beats
   waiting on a faster one: the wait can outlast what the speed saves. A
   light start needs no slot, so this stage ranks every machine alike for
   it.
8. Work that starts from its repository's seed, a CI job or a start whose
   mode makes a new worktree without copying one, goes first where its
   [seed delay](#capacity-reports) is shortest, in steps of a minute, and
   last where the machine cannot tell it. A machine where the work starts
   from no seed ranks as one whose seed is current. A seed build costs more
   than speed or spare memory save, so this stage comes before them.
9. A heavy start prefers the machine fastest at its repository, and a light
   start, among machines with as much room, the slowest, which keeps the
   fast machines free. A machine without a speed there ranks as an average
   one, not a slow one. Speeds rank in steps of a factor of 1.25 from the
   average, so a machine less than 1.25 times faster or slower ranks as
   average, and the noise of medians leaves a heavy start's choice to room.
10. A heavy start goes where the most memory is spare, then where the least
    heavy work waits.

`balanced` never clones a repository onto a machine; that stays with
`--machine`.

`balanced`'s stages also rank the bidders for a pooled start or CI job, as
[Bids](#bids) says.

`external` lets an app on the hub's machine take the decision over, registered
as the placer. A start waits for it only briefly, and otherwise places by
`balanced`, so a slow or absent app never holds starts up.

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
