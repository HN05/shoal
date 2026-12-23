# Output

## Format

Use `shoal status --json` in a script or `shoal status --text` for a
human-readable result. Choose one flag. Either overrides `SHOAL_OUTPUT`,
which accepts `json` or `text` and defaults to text when empty or unset.
An invalid value fails the command unless you override it.

JSON disables pickers and prompts. Supply targets explicitly and pass
`--yes` only when you intend to confirm the action.

`shoal shell` always emits shell input. Commands that pass through bytes,
such as `shoal run -- <command>` and `shoal forge download --output -`,
preserve those bytes in either format.

## Agents

Shoal defaults agents it launches to `SHOAL_OUTPUT=json`, including
queued starts, chats and resumes. A nonempty inherited value wins.
Ordinary commands and shells inherit their environment. Set the variable
yourself for agents launched outside Shoal.

## Errors

Read the exit status and both streams. A command error goes to stderr.
In JSON, branch on `error.code` and display `error.message` to the user.

```json
{"error":{"code":"not_found","message":"Space not found"}}
```

Handle unfamiliar codes too. Shoal passes through daemon codes and uses
`command_failed` for errors without a specific code.

For an approval response, look on **stdout** for `approval_pending` or
`approval_denied` and exit status 2. Other commands also use 2 for
outcomes such as resource contention.

Rust clients can use [output types](../../crates/shoal-client/src/output.rs)
and the `shoal-protocol` types they reference. See [Apps](apps.md) for
the Python package and JSON-RPC.

## Color

Text output uses color when it goes to a terminal. A nonempty `NO_COLOR` or
`TERM=dumb` turns color off. JSON and redirected output stay plain. Shoal
checks stdout and stderr separately, so one keeps its color while the other is
redirected.

## Progress

A command that waits shows a spinner after half a second. The spinner names
the pending operation and the seconds elapsed, and clears before the result
prints. Work that prints, such as setup, prints its lines above the spinner,
which names the current step. Progress shows only on a terminal's stderr, and
never with JSON output or `TERM=dumb`.
