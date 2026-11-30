# Agent sessions

This file covers `agent-sessions`, the library that turns the files of an agent
tool's session into events. Apps such as Quay use it on the bytes a
[followed session](../reference/apps.md#follow-an-agents-session) brings.

## Shoal copies, the library reads

The daemon finds a session's files and sends their bytes unread, as
[Streams](hub.md#streams) says. The library reads them on the app's side. A
change to a tool's format thus changes the library and the apps that take it,
never the daemon or the protocol.

The library depends on no other crate of Shoal's. It does no I/O and runs no
async runtime, so it builds for `wasm32-unknown-unknown` and an app runs it in
a browser. CI checks that build.

## One format per tool

Each tool Shoal integrates, Claude Code and Codex, implements the `Tool` trait.
It says how each session file holds records and what each record means. No
code matches on the kind of tool.

The protocol gives each integration's parser beside where its tool keeps its
files, as `FollowedSession::parser`. A tool whose format Shoal does not read
has none, and an app shows its bytes as they come.

Neither tool documents its format. Codex states what a rollout keeps in its
`codex-rollout` crate's `policy.rs`, and the records' shapes in
`codex-protocol`'s `ResponseItem` and `EventMsg`. When Codex's sessions parse
wrong, compare the parser with those first.

A tool's records become events of one set: user messages, the agent's text and
thinking, tool calls and their results, subagents, token usage and errors.
Records that carry none of these, such as a tool's bookkeeping, make no event.
A record, or a part of one, that a tool's implementation does not recognise
becomes an `other` event with its JSON. A line that holds no JSON becomes an
`unreadable` event. A new record type or field thus never fails a session.

Each event names the file its record came from. A subagent's event names the
file of the subagent's own records, where the session holds it, so an app
shows them under the call that started it. Claude Code's description of a
subagent states where its transcript is, which the call's result only implies,
so a description that differs replaces what the result told.

## Reading as bytes arrive

A session reads each file's bytes as the follow delivers them, with their
offset. It keeps a partial record until the bytes that complete it arrive.
A file's first bytes start a record wherever they start, since a follow from a
file's tail starts it at a line start. Bytes after a gap skip to the next
record.

Bytes from offset 0 of a file it read before start that file over, since the
follow sends a file its tool wrote anew that way. Under a tail, such a file may
come again from its tail, marked as a reset, and the app starts it over first.
The events the session made of that file before no longer hold, and the app
drops them.

A tool may report one response's usage more than once. The library tells it
again only when it changed, and a later usage of the same response replaces
the earlier.
