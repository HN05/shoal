# Usage

`shoal-usage` records model responses independently of app followers.
Keep enough context to report usage after a space disappears or changes
mode. Copy the repository origin and mode at collection time and keep
account identities opaque.

## The record

Treat [session events](agent-sessions.md#usage) as reports that can arrive
in pieces, out of order across files, and more than once.

- Keep the latest usage for a response until another response in that file
  or a safe completion point. Count an ID once across the machine's spaces.
  If a fork's copy arrives first, that space gets the credit.
- Main agent prompts define turns. Attribute subagent responses to the turn
  that started the call, recursively. Hold responses until the call arrives.
  At exit, count any still unmatched without a turn.
- Keep cache reads and writes separate from uncached input. Reasoning
  tokens are part of output. Preserve the model, tier and tool version
  the parser could identify for each response.

## When sessions are read

A session report and its position record commit together. Mark the session
for completion when its execution ends. This keeps unfinished work visible
after a crash, a session change such as `/clear`, or completion of the space.

Read appended bytes on the blocking pool. The event that requested the
read determines which responses can safely close.

| Event | What can close |
|---|---|
| Turn ends, including failure or interruption | Main agent responses reported strictly before the second the turn ended. A delayed read may already see the next turn. Subagents can keep running. |
| Execution ends or is proven gone | All remaining responses. A lost connection alone proves nothing. |
| Daemon starts | Catch up unread or unfinished sessions. Finish only those whose agents ended. |
| Space removal | After agents stop, attempt a final read before deleting session records. A read failure loses the outstanding usage but cannot block cleanup. |

A resumed execution takes ownership of the session. Discard a stale read
that would finish it for its former owner and read again. Otherwise the
old execution could close responses of the new one prematurely. See the
[position model](../../crates/shoal-usage/specs/positions.qnt).

### Replay after a crash

Commit responses and file positions together. Track the end of complete
records, unfinished responses and the offsets of reports without IDs that
still await attribution. Those offsets distinguish pending work from
already counted reports when IDs cannot.

Turn and call associations live in memory. Rebuild them from the start
after a restart or a failed write. If a file shrinks, discard its old
position and replay the session. Find Codex subagent rollouts by thread
and retry missing files on the next read.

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

At turn or execution end, check whether new assistant content or tool
calls appeared without readable usage. Log affected sessions and persist
the first alert per tool version to avoid repeating it after restart.

Judge whole turns in the main file only. Usage may follow text, and
subagents may outlive their caller. Defer prompts from the ending second
or later. Replayed bytes and fragments without a prompt cannot establish
drift, so a restart can delay detection until the next complete turn.

## Where records are kept

The store packs the `usage` class of the [change log](daemon.md#change-log)
by day. These records survive journal retention and space removal. They
are the source for rebuilding summaries.

## Hourly summaries

Group each machine's responses by UTC hour of response, repository origin,
mode, tool, model and account. Late reads update the original hour.

Advance the last counted log position with the totals in the same write.
Catch up in pages at startup to bound transaction time. To change the
aggregation, migrate away the position. Its absence triggers a clean
rebuild from the log.

## A turn's figures

Compute figures on demand for a turn of an execution's session. Sum all
responses including subagents. Use the main agent's first response for
model and cache hit, and its last response's input and output for context.
The space view finds the latest main turn within the newest thousand
records.

Anchor a first-turn log entry at the first main response's sequence and
time. An earlier subagent record could put the entry behind a follower's
cursor. Read through the journal snapshot's upper bound, even past later
turns, to include late subagent replies without skipping future events.
