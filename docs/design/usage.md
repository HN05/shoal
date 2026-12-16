# Usage

This file covers `shoal-usage`: the record of the tokens each model response
used, where it comes from, how long it stays and the hourly summaries of
the records.

Shoal records each response's tokens on every machine, whether or not anyone
follows the session. Reports read the records to show token use over months,
by space, repository, model and machine.

## The record

A usage record stands for one model response. It holds:

- its time, machine, space, execution and agent session;
- whether the session's main agent made it, or which subagent;
- the turn it answered;
- the agent tool and its version, the model and the service tier, as the tool
  names them;
- the space's mode and its repository's origin, copied in, since spaces go and
  modes change;
- the account as an opaque hash, never the email or a key, with how the tool
  signed in: a subscription, an API key or a gateway;
- its tokens: the input the cache did not hold, the cache's reads, its writes
  for 5 minutes and for an hour, the output, and the part of the output that
  was reasoning.

A machine no hub has paired records no machine.

## Where records come from

Records come from the events the daemon's parser makes of an agent's session
files, as [agent sessions](agent-sessions.md#usage) describes. A reading of a
session, a pure function of its events, turns them into responses. Its caller
parses the files and adds what a session's records share, such as the
execution, the tool name and the account. Each response supplies its own
tool version.

- **One response, one record.** A tool may report a response's usage on each
  of its content blocks. The latest report of a response replaces the earlier
  ones. A response is complete once its file reports another response, or once
  its turn ends.
- **Counted once across the space.** A response's ID counts once in its space,
  its forks included. A fork's session copies its parent's records with their
  IDs, so the copies count no more. Codex's usage records name the response
  too. A report without an ID counts each time.
- **The turn.** A response of the main agent answers the turn its session's
  prompts before it make. A subagent's responses answer the turn of the tool
  call that started it. A call a subagent makes takes the subagent's turn, so
  a subagent it starts answers that turn too. While a subagent's file is read
  before its start, its responses wait. A subagent whose start its session
  never tells counts once its agent exits, without a turn.
- **Independent of reads.** The records do not depend on how the files' bytes
  are split into reads, or the order in which the files are read.

## When sessions are read

The daemon reads the sessions of every space's agents, whether or not an app
follows them. It reads a space's sessions when its agent's turn ends, when
its agent ends, and as it starts. Each reading takes the bytes the tool
appended since the last one, one space after another, on the blocking pool.

- **A turn's end**, a failed or interrupted turn's too, completes the open
  responses of its session's main agent that it reported in a second
  before the turn ended. A reading may run
  after the next turn started, whose responses stay open. So does one
  reported in the second the turn ended, until its file reports another
  response or the next turn ends. A subagent may run on past its caller's
  turn, so its open response waits for its next report or the agent's end.
- **An agent's end**, as its exit or the forgetting of its execution once
  its processes are proven gone, completes the rest of its session, those
  of subagents whose start it never told included.
- **A start** reads each session whose files hold bytes no reading read, or
  a response a reading left unfinished, as after a crash. It completes the
  sessions of agents that ended.

An agent has ended once its end was recorded or its execution is gone. One
whose execution stays, as one that lost its connection and waits for its
wrapper to reattach does, may still run, so a reading leaves its responses
open.

The store keeps a record of each session an agent reports, written in the
transaction that records the report. The agent's end marks it, in its own
transaction, as a session to finish. The record thus keeps the session
after the agent reports another one, as after a `/clear`, after a done space
forgets it, and through a crash before the reading. A reading takes every
session of the space that the space reports or that no reading finished.

An execution that resumes a session records itself as the session's agent.
A reading that finished the session for the earlier execution then records
nothing, since it may have completed the resumed agent's responses too
early, and the next reading reads the session again. A reading of the
earlier execution that keeps the session open leaves it to the later one.
`crates/shoal-usage/specs/positions.qnt` models these steps, as
[states](states.md#the-spec) says.

A space's removal waits for a reading of the space once its agents have
stopped, ahead of the readings asked for before, since the removal deletes
the records of its sessions. The daemon serves these readings before it can
remove a space, so a removal at startup waits for the reading loop too. A reading that fails does not hold the removal
back, so a session file Shoal cannot read never keeps a space. The usage
that reading would have recorded is lost.

A Codex subagent keeps a rollout of its own, which its start names by the
subagent's thread. The reading finds it there and reads it as a file of the
session that started it. A start whose rollout is not written yet waits for
the next reading.

A reading records its responses and where it ended in one write. The
record of each session, which goes with its space, keeps its agent and
execution, whether its agent ended and a reading finished it, and for each
file:

- where the whole records it read end;
- whether a response there is unfinished;
- where each report without an ID that waits for its subagent's turn starts.

A file shorter than what a reading recorded of it was written anew. The
reading forgets what it recorded of that file and reads the session again
from its first prompt, since the turns and calls it kept no longer hold.

What a reading keeps between turns, such as the turn of each subagent's
call, stays in memory. A daemon that lost it reads a session again from its
start. The responses that the usage of this machine's spaces names then
count no more, and a report without an ID counts again only where the last
reading did not record it. A reading that fails to record forgets what it
kept in memory, since it may have counted responses it did not record.

A response counts once among the spaces this machine has, so a fork in
another space, as `shoal start --fork` makes, counts the copies of its
parent's responses no more. A copy read before its original counts for the
space that read it first.

Shoal reads the sessions of the agents it launched whose files it parses:
Claude Code's, Codex's and those it serves over ACP, whose files it keeps
for their space. A session whose files cannot be looked for is left out,
and the space's other sessions are read.
An agent's session started outside Shoal has no execution and makes no
record.

## Accounts

The wrapper asks the integration for the login at launch, before routing
requests through a proxy. A proxy that replaces credentials supplies the
gateway key instead. The wrapper sends only the login kind and the first
128 bits of the SHA-256 digest of the identity. A login change inside a
running agent takes effect in usage records at the next launch.

The usage subsystem keeps each account a wrapper reports under the
execution ID until the space goes away. A reading can then find the account
after the execution ends or the daemon restarts. Each launch replaces
the account, including a restore in the same execution. A launch that
reports no account clears the previous login for subsequent readings.

Claude Code's integration checks its effective settings and environment.
It hashes a gateway token or an API key when one supplies the login. A key
for a custom API endpoint counts as a gateway key. For a subscription it
hashes the account UUID from `.claude.json`, or the email when the UUID
is absent. Shoal runs no credential helper to discover an account.

Codex's integration reads the selected provider and credential store.
It hashes the ChatGPT account ID or API key from `auth.json` according to
the login mode. A custom provider that takes a key from an environment
variable uses that key as its gateway identity. Shoal leaves a keyring
login unknown.

## Format drift

A change in a tool's session format never quietly stops the records. A
reading judges each session once its turn or its agent ends: a session
whose files gained assistant messages, text, thinking or tool calls, but no
usage since the last judgement, gained none Shoal can read. The daemon logs
each such session. It alerts the user of the first one of each tool
version, and keeps that version's drift in the store, so a restart alerts
no more. A reading while a turn goes on judges nothing, since a tool may
write a response's usage after its message.

A turn's end judges the turns whose prompts came before it ended, each
whole, so a response and its usage stay together. A turn whose prompt
came in the second the turn ended, or later, waits for its own end. Only
the main agent's file is judged: a subagent may run on past its caller's
turn, and its files hold the same format.

A reading judges only the records past where the last reading of each
file ended, so a daemon that reads a session again from its start judges
only what is new. A restart thus drops what no step judged yet, such as a
later turn that waited. What comes before the first prompt a reading
reads belongs to a turn whose start it left out, and what comes after a
step judged every turn, before the next prompt, to a turn it judged.
Neither judges anything, since a tool does not repeat a response's usage
on its later blocks. A changed format shows again in the turns that
follow, so the alert comes a turn later.

## Where records are kept

The records are the `usage` class of the store's
[change log](daemon.md#change-log). Each is an entry whose header names its
space and time, and whose body holds the rest. The sweep packs a day's
records into blocks against the class's dictionary, as it packs the journal.

The store keeps every record. Neither a space's removal nor
[journal retention](daemon.md#journal-retention) drops them, since a day's
records take little room once packed.

## Hourly summaries

Each machine keeps hourly summaries of its own records, which reports over
long periods read instead of every record. A summary counts the records of
one hour of UTC that share a repository origin, mode, tool, model and
account. It holds how many responses they stand for and the sum of their
tokens. The hour is that of the record's time, so a record a reading makes
late adds to the hour of its response.

Summaries are records of the store that derive from the usage records. A
record of what they count names the last usage record they count. A
reading's write counts every usage record after it, its own included, so the
summaries match the records whenever the write commits. As the daemon
starts, it counts the records the summaries do not, a page of the log in
each write, so a long history holds the store for no long write.

Without the record of what they count, the summaries count none: the next
count removes every summary and counts the log from its start. A change to
how summaries derive from the records rebuilds them that way, with a
migration that removes that record.

## A turn's figures

A turn's figures derive from the records of its responses when a command
asks for them, and the store keeps no figures of its own. A turn is a turn
of an execution's session: the records of its main agent's responses and of
the subagents that answer it.

- **Its tokens** are the sum of its records' tokens.
- **Its model** is that of its main agent's first response. A subagent may
  run another model.
- **Whether its first request found the cache warm**: that response read
  the cache.
- **Its context at the end** is the input and output of its main agent's
  last response.

A space's `usage` section shows the latest turn of the space: that of the newest
record of a main agent, among the space's newest thousand records.

`shoal log` shows the first turn of each agent whose start it shows, as
an entry the log derives, which the journal never holds. Each start, as a
restore, a fork or a move makes, runs an execution of its own, and its
first turn is that of its execution's first record of a main agent. The
entry takes that record's sequence number and time, so it follows the
start and lies among the events by when the reading recorded it. A
subagent's record of the turn may come earlier, as when a reading at
startup completes it while the main agent's response stays open. The turn
is no turn before its main agent's record, so the entry never takes an
earlier place, past which a followed log has printed. A log that follows
the space shows the entry once the reading records the turn, since the
records' write changes the store. The entry names the space by the name
the agent's start recorded.

A log reads the space's records from the oldest start it shows to the
last entry of the change log that its read of the journal saw. A turn
recorded after that entry comes after the events the log shows, so a
followed log never moves past an event it has not printed. A subagent may
answer a first turn after its main agent's later turns, so the log reads
the records through that entry rather than stopping at a later turn.
