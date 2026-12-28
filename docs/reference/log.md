# Space log

Use `shoal log` to investigate a space or machine. Use the
[event stream](#space-events) to resume from a journal cursor. For
service diagnostics see [the daemon log](daemon.md#the-log).

## Read a log

```sh
shoal log                 # This space, or Shoal's log outside one
shoal log 3               # A space by number, or a removed one by ID
shoal log --all           # Every event Shoal recorded for the space
shoal log --limit 20      # The newest 20 entries (default 50)
shoal log --follow        # Keep printing new entries
shoal log --json          # One JSON line per entry
```

The default selection shows the newest 50 entries, printed oldest first
with local times. `--limit` accepts 1 to 1,000 and applies to the initial
listing when following.

## Entries

Outside a space, the log also shows the machine's own events: the daemon's
starts and stops, config reloads, cleanup runs and [machine
news](alerts.md#machine-news).

The default log highlights changes to the space and its children, agent
starts and exits, moves between machines, completion, blockers, linked
work, threads, approvals and alerts. Look for these details when
diagnosing an interruption.

- A stop gives its cause. With `--json` inspect the cause's `kind`. For a
  protection stop, `reading` identifies the pressure or limit that triggered it.
- A failed restore can include the wrapper's exit code and error even if
  the agent never started. `wake_failed` reports a [wake prompt](alerts.md#wake-prompts)
  failure.
- `outputs_reset` distinguishes a requested reset from disk cleanup.
  `bytes` estimates potential savings before deletion.

JSON entries use the [event fields](#lines) below. The log also derives a
`turn` entry when an agent's first turn finishes. It shows the model,
tokens and [prompt cache use](workspaces.md#tokens-of-a-turn). Its ID
comes from the first main-agent response's usage record. This entry
doesn't appear in the journal stream.

## Every event

Add `--all` for setup results, branch changes, turn states, progress,
forge comments and checks, demos, leases and attached files. The text
view dims these extra events.

## Retention

Use a removed space's ID to read its log during
[`cleanup.restore.retention_days`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup).
A restore record or unexpired files can keep it longer. A restored
workspace continues the same log. Retention starts at deletion even for
a task space. Each departure of a pooled CI job starts a fresh period.

Shoal caps turn states, progress changes and forge activity separately
at 100,000 events per kind per space. At the cap it logs an error, alerts
the user once for the space and drops the oldest excess events of that
kind. Closing, merging and reopening events remain.

## Scope

Agents can read logs for spaces they can read and removed spaces below
them. The machine log requires access to space 0 because it includes the
whole tree. Check [`read_any_space`](modes.md#permitted-actions).

## Shoal's log

Outside a space, `shoal log` combines all retained space logs with daemon
starts, stops, restarts, config reloads and cleanup outcomes. Shoal's own
events use the global retention period.

Use `shoal log --machine` from inside a space or
[`shoal log --machine m2`](network.md#inspect-one-machine) for another
machine. An empty one-time machine listing returns `"listing": null` in
JSON. If a machine follow loses its connection, rerun it after reconnecting.

## Space events

```sh
shoal internal events --json                       # Replay the journal and exit
shoal internal events --follow --json              # Also stream new events
shoal internal events --follow --json --since 123  # Replay after an event ID
```

`shoal internal events` gives an integration the journal's events. Without
`--since`, it replays every event the journal keeps. Without `--follow`, it
exits after that backlog. Reading events never marks alerts read. Scoped
callers cannot read events.

The journal keeps events as [space logs](#retention) do.

### Lines

Each line has a `type`:

- `event` records an event of a space.
- `file` records a file [attached](files.md) to a space, `kind: "file_added"`,
  or deleted from it, `kind: "file_removed"`, by any route. Attaching a file
  that is already attached records nothing.
- `shoal` records an event of Shoal itself, which belongs to no space.
- `gap` reports events that are [gone](#gaps).

Every line but a gap has an increasing `id` and a Unix-seconds `created_at`.
The `id` is the event's sequence number in the store's
[change log](daemon.md#the-change-log), which numbers other entries too, so
IDs skip numbers.

A space event names its space by `space_id` and `name`. Its `worktree` holds
the `path` and `branch` of the worktree the space had then, and is left out
for a space without one. `kind` names the event. `cause` says why Shoal made the
change, such as `merged` for [merged cleanup](removal.md#merged-workspaces),
and `error` says what failed. Each is null where it does not apply. An object
named for the event's subject, such as `thread`, `approval` or `job`, gives
its details.

The [`events`](../../crates/shoal-protocol/src/events.rs) module of
`shoal-protocol` defines each line, event kind and field. A Rust program reads
them with its types, as the [`shoal-client`](apps.md) library does.

Shoal records a `branch_changed` event when a sweep finds a workspace on
another branch. A detached HEAD gives the event a null `branch`, and the
workspace's recorded branch stays as it was.

### Gaps

A `gap` line gives `since`, `oldest_id` and `latest_id`. Shoal sends one when
the cursor falls outside the events the journal keeps, or when retention
deleted events after it. The replay then continues from `oldest_id`. A running
stream reports deletions after its cursor the same way.

Read `shoal list --json` on first connection and after a gap to rebuild
current state. The remaining events alone may omit earlier changes.
