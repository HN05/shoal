# Agent sessions

The daemon turns session files into events for both
[apps](../reference/apps.md#follow-an-agents-session) and [usage](usage.md).
The files remain authoritative. Following a session creates no second
transcript, and accounting works even when nobody follows.

## One parser, in the daemon

Add a format in `agent-sessions`. Implement `Tool` to frame records, decode
them and reset per-file state. Expose the parser through
`FollowedSession::parser` beside the file locations. Apps can still follow
raw bytes for debugging or for tools without a parser.

Keep I/O in the caller. The library supplies protocol types to clients,
including WebAssembly builds, and depends on no other Shoal crate.

## Events

Preserve the file and starting byte offset of each record so clients can
page and cache events. Ignore known bookkeeping. Preserve unfamiliar JSON
as `other` and report malformed lines as `unreadable` so a format change
doesn't hide the rest of the session.

Pair tool calls and results by ID, even when history arrives backwards.
For Claude Code subagents, prefer an explicit transcript description over
a path inferred from the result, regardless of arrival order.

## Bodies

Keep large inputs and outputs out of the event stream. Parse fields as
`RawValue` to avoid building a JSON tree just to show a preview. Send a
preview and byte range, or point to Claude Code's separate tool result
file. Fetch the full body on a separate stream so it cannot stall a follow.

## Pages

A record belongs entirely to the 256 KiB page where it starts. This fixed
grid lets readers share page keys as a file grows. History comes newest
first. A live reader buffers incomplete records and skips to the next
record after a gap. A read at offset zero resets that file's events.

File identity combines device, inode, creation time and a digest of the
first line. An in-place rewrite with the same first line can reuse a key.
A live follow can still detect a shorter file and reset.

The machine running the session parses appends once for all followers on
the blocking pool. The hub relays events. A new or lagging follower catches
up independently to the feed's position from the last page of each file,
then joins the stream. Fetch earlier history separately.

## ACP sessions

The [wrapper](agents.md#acp-agents) writes the same format for all ACP
agents. Updates are partial. Emit a call once, when its input arrives or
the call ends, and retain the latest output even if the final update omits
it. A reader starting after the announcement can still emit the result.

## Usage

Keep format quirks here and [durable accounting](usage.md) in `shoal-usage`.

- Claude Code repeats usage across content blocks. Keep the latest report
  per response ID in file order. Prime page reads with the preceding page.
  A repeat farther back can escape this check, so accounting still needs IDs.
- Codex's `token_usage_record` names the response. Ignore `token_count`,
  which repeats on rate limit changes and lacks an ID. Older rollouts with
  only those reports contribute no usage. For format changes check
  `codex-rollout`'s `policy.rs` and the `ResponseItem` and `EventMsg` types
  in `codex-protocol`.
- ACP v1 can supply cumulative totals per prompt. Subtract the previous
  answer's counts unless they fell, in which case count the new totals.
  These deltas have no response ID or model.

Preserve response IDs across forks. Copied history can have new timestamps.
Codex can also reference the parent's rollout without copying records.
Use version, model, tier and cache lifetime only where the format supplies
them. A reader starting after metadata may lack those values.
