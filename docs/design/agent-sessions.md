# Agent sessions

This file covers `agent-sessions`, the library that turns the files of an agent
tool's session into events, and how the daemon uses it to send apps a
session's events.

## One parser, in the daemon

The daemon parses each session with the library, in one place. Apps such as
Quay [follow a session](../reference/apps.md#follow-an-agents-session) as its
events and never parse its bytes. Usage records need the events whether or not
an app follows the session, so the daemon parses sessions in any case. A change
to a tool's format thus changes the library, which the daemon and the apps take
from the same tag.

The tools' files stay the source of truth. The daemon keeps no copy of a
transcript or of its events. The raw follow, which sends a file's bytes unread,
stays for apps that want them and for debugging the parser.

The library depends on no other crate of Shoal's. It does no I/O and runs no
async runtime, so it builds for `wasm32-unknown-unknown`, as the protocol's
event types come from it. CI checks that build.

## One format per tool

Each format Shoal reads implements the `Tool` trait: Claude Code's, Codex's,
and the session file Shoal's wrapper writes for every agent it serves over ACP.
It says how each session file holds records and what each record means. No
code matches on the kind of tool.

The protocol gives each integration's parser beside where its tool keeps its
files, as `FollowedSession::parser`. A tool whose format Shoal does not read
has none: its session has no events, and an app follows its bytes.

Claude Code and Codex do not document their formats. Codex states what a
rollout keeps in its `codex-rollout` crate's `policy.rs`, and the records'
shapes in `codex-protocol`'s `ResponseItem` and `EventMsg`. When Codex's
sessions parse wrong, compare the parser with those first.

## ACP sessions

ACP states each message's shape, so the ACP format reads every agent that
speaks it. [Agents](agents.md#acp-agents) says how the wrapper writes the
file. A prompt the wrapper sends is the user's message, and the chunks of the
agent's message and thinking are its text and thinking. A tool call is told
once: an agent may announce a call before it knows the input, so the call's
event comes with the first update that brings the input, or with the call's
end. A reader that starts past a call's announcement tells only its result,
never the call again. An update holds only what changed, so a call's result
is the latest output its updates gave, whichever update ends it. A diff in a
call's content is an `other` event, since the set has no event for one.

ACP v1 reports no tokens per model response. An agent may report the
session's tokens so far in its answer to a prompt. The parser tells what each
answer adds to the one before as the turn's usage, without a response ID or
model, and an answer whose counts fell, as from an agent that counts anew,
whole. A reader that starts at a page reads the page before for the last
answer, as it does for other repeats. An error in answer to the prompt is an
error event.

## Events

A tool's records become events of one set: user messages, the agent's text and
thinking, tool calls and their results, subagents, token usage and errors.
Records that carry none of these, such as a tool's bookkeeping, make no event.
A record, or a part of one, that a tool's implementation does not recognise
becomes an `other` event with its JSON. A line that holds no JSON becomes an
`unreadable` event. A new record type or field thus never fails a session. The
events' shapes are protocol.

Each event names the file its record came from and the offset where the record
starts, which apps cache and page by. A subagent's event names the file of the
subagent's own records, where the session holds it, so an app shows them under
the call that started it. Claude Code's description of a subagent states where
its transcript is, which the call's result only implies. Its event is marked as
described, and an app keeps it over the result's, in whatever order pages and
catch-ups bring them.

## Bodies

A tool call's input and a tool result's output are bodies. A body whose JSON
is at most a few KiB comes whole with its event. A larger one comes as its
first lines and the byte range of its JSON in the file. The parser reads a
record's fields from the line as `RawValue`s, so it never builds a large
body's tree. Claude Code keeps a large output in a file of its own under the
session's `tool-results`, which its library marks as making no events; the
result's body names that file.

An app fetches a body by file and range on a request of its own, which streams
it as chunks. On the hub it is a stream of its own, and locally a connection
of its own, so a body never delays a follow. Quay bounds how many bodies it
fetches at once.

## Reading as bytes arrive

A session reads each file's bytes as they arrive, with their offset. It keeps
a partial record until the bytes that complete it arrive. A file's first bytes
start a record wherever they start, since a read from a file's tail starts it
at a line start. Bytes after a gap skip to the next record.

Bytes from offset 0 of a file it read before start that file over. The events
the session made of that file before no longer hold.

## Pages

History reads backwards, by pages on a fixed grid. Page k of a file holds the
records that start between k × 256 KiB and (k + 1) × 256 KiB. Every client
thus asks for the same pages. A page's key, the file's identity and k, never
goes stale: the earlier bytes of a file that only grows never change, and a
file its tool writes anew has a new identity. The identity is the file's
device, inode and creation time with a digest of its first line, so a file
truncated and written again in place gets a new one too, unless it starts with
the same record. The daemon keeps no state that would tell such a file apart.
A follow still tells it by its getting shorter, and starts it over as a
reset. A page that holds a record's
start holds all of the record, however far it runs. The library finds a
page's records in bytes the daemon gives it.

A page's events come newest first. An app pairs a result with its call by the
call's ID.

## Usage

Each usage names the response it counts, by the ID the model's API gave it. A
tool may report one response's usage more than once. Claude Code repeats a
response's usage on each content block: the parser keeps the latest in file
order, by response ID, reading forwards or a page at a time. A reader that
starts at a page, as a page request, a catch-up and a feed do, first reads the
page before for what it leaves, so a repeat across the page's start is not
told again. A repeat more than a page after the report it repeats, past a
large tool output, is told again there.

Codex writes each response's usage once, in a `token_usage_record` that names
the response. Its `token_count` report repeats the latest usage, and repeats
it again when only the rate limits changed, so the parser reads the records
alone. A rollout of a Codex that wrote only `token_count` reports thus tells
no usage.

A fork's session holds records of its parent's responses, which keep the
parent's response IDs, so a reader that counts each response once counts
them once. Claude Code's fork copies the parent's messages with their IDs.
Codex forks a thread by its history mode:

- A `paginated` thread, Codex's default, forks by reference. The fork's
  rollout holds none of the parent's records. Its `session_meta` names the
  parent's rollout and the ordinal where the fork's own records continue.
- A `legacy` thread's fork copies the parent's records into its rollout. Each
  copy gets a new timestamp and loses its ordinal, and its payload, the
  response ID included, stays as it was.
- A subagent that inherits its parent's context copies the parent's records
  without its usage records, but with its `token_count` reports, which name no
  response.

`shoal move` copies a session's files byte for byte.

Each usage names the tool version where the file supplies it. Claude Code
writes `version` on the assistant message. Codex writes `cli_version` in
the rollout's `session_meta`. The parser keeps that version for the rollout
and ignores metadata a legacy fork copied from another thread. A reader
that starts past the metadata has no version.

A usage names the model and the service tier as the tool records them, and
splits the cache writes by lifetime where the tool does. Claude Code states
all three on each response. Codex names the tier in the thread's settings. Its
usage record names the model in later versions, and each turn's context names
it in all. The parser gives a record the latest of each that the rollout
stated before it, where the record leaves it out, so a reader that starts past
them leaves them empty until the next. Codex records no cache lifetime, so its
1-hour part stays 0.

## The daemon's reading

The daemon reads a followed session once for all the followers of the space
that reported it. Its feed of the session reads what the tool appends to each
file and parses it on the blocking thread pool, never on the async runtime or
the store's thread. It sends the events to every follower. The feed runs while anyone follows the
session.

A follower first reads, for itself alone, each file's last page up to where
the feed's reading ends, or from where its client read the file to when that
lies in the last page. It then takes the feed's events. A follower that falls
behind the feed, or whose file its tool wrote anew, reads what it missed the
same way. Earlier pages come through page requests.

The owning machine caches nothing. It reads a page from the file again each
time, which costs a few milliseconds. The machine that runs a session parses
it, also when another machine's app follows it. The hub relays the events
without decoding them.
