# Apps

| If you're building | Start with |
|---|---|
| A Python script | [Python](#python) for CLI commands and [generated bindings](#generated-bindings) for RPC |
| An editor integration in Lua | [Lua](#lua) |
| A client in another language | [JSON-RPC](#json-rpc) over a `shoal rpc` subprocess |
| A Rust client that upgrades with Shoal | [The library](#the-library) for daemon operations and streams |

## JSON-RPC

A program in any language, such as an editor plugin, calls Shoal through
`shoal rpc`. The process serves Shoal's public API over JSON-RPC 2.0 on its
standard input and output until its input ends. One process serves many
requests at once while subscriptions send updates. It acts as the caller
that starts it: an agent's process with its scope, the user's terminal as
the user. A process below an agent that cleared its scope token is refused. Diagnostics go to standard error, never to the protocol stream.

`shoal rpc --schema` prints the API's [OpenRPC](https://spec.open-rpc.org/)
1.4 description and exits. It needs no daemon. Bindings are generated from it.
Without Shoal installed, download the same file as `openrpc.json` from a
[release](https://github.com/HN05/shoal/releases), such as the latest one's
`https://github.com/HN05/shoal/releases/latest/download/openrpc.json`.

### Messages

Each message is a `Content-Length` header giving the body's length in UTF-8
bytes, a blank line (`\r\n\r\n`), then the JSON body, as in the LSP base
protocol. Other headers are read and ignored. A malformed header ends the
session with a parse error. Batches are not supported.

A request names its method and gives its parameters by name, as an object.
Its ID is an integer or a string, unique among the requests still pending:

```json
{"jsonrpc": "2.0", "id": 4, "method": "shoal/threads/post",
 "params": {"thread": "s12/t3", "text": "Looks good!"}}
```

### Initialize

Send `shoal/initialize` first and wait for success. Use the string
`info.version` from the OpenRPC document **your client implements**.
Copying the server's version without checking compatibility can hide a
mismatch. This example uses jq to build a request body from the schema
you saved with your client.

```sh
jq -c '{jsonrpc:"2.0", id:1, method:"shoal/initialize",
        params:{protocol:.info.version, client:"my-editor"}}' openrpc.json
```

Frame the body as described [above](#messages). The reply includes
`protocol` and the Shoal release in `version`. On `protocol_mismatch`,
install matching bindings and start a fresh connection.

### Methods

Inspect the installed version's methods and their parameters with jq.

```sh
shoal rpc --schema | jq -r '.methods[].name'
shoal rpc --schema | jq '.methods[] | select(.name == "shoal/threads/post")'
```

Look up references such as `#/components/schemas/Thread` under
`components.schemas` in the same document.

### Spaces below an agent

A space's agent stops, removes, interrupts, restarts and resumes only
the spaces below its own, and lists the agents only of those. For its own
space or any other it is refused with `scope_denied`, so it names a space
below in `space`. Checks such as `shoal/spaces/check_stop` and
`shoal/spaces/plan_removal` do not test this.

### Issues and pull requests

Use `shoal/items/list` to search issues or PRs. Both kinds support
`shoal/items/close`, `shoal/items/reopen` and `shoal/items/edit`.
Edit the title, description, labels, assignees or milestone there.
For a PR you can also change the base, reviewers or draft state.

- Open an issue with `shoal/issues/open`. Change its blockers with
  `shoal/issues/edit_blockers` and its sub-issues with
  `shoal/issues/edit_sub_issues`.
- Push a workspace's branch and open its PR with `shoal/prs/open`, and
  revert a merged PR in a new PR with `shoal/prs/revert`. Each waits for
  the push and the PR to finish. Where they need approval, the call fails
  with `approval_pending`.
- Bring a PR up to date with its base using `shoal/prs/update`.
  Find eligible reviewers with `shoal/prs/reviewers` and submit a
  review with `shoal/prs/review`.
- Read issues and PRs with their comments using `shoal/items/view`.
  Set `items` to `{"kind":"one","item":"i42"}` for one issue or
  `{"kind":"every","of":"issue"}` for all linked issues. Omit `items` for
  all linked items. A selector such as `i42` uses the repository named by
  `repository` when given. Read the review thread of a PR's post with
  `shoal/prs/review_thread`.

See [Python migration examples](#moved-to-shoalrpc) for selectors,
attachments and typed arguments.

### CI runs

Use `shoal/ci/list` for recent runs on a branch or PR head and
`shoal/ci/start` to start a workflow on a branch. To rerun or cancel
work, use `shoal/ci/act_on_run` for a run or `shoal/ci/act_on_checks`
for checks on a PR head. Use `shoal/ci/approve` for runs awaiting approval.

Read a run with `shoal/ci/run`, its jobs with `shoal/ci/jobs` and a job's
log with `shoal/ci/job_log`, which takes the job's `id` or `name`.
`shoal/ci/check_log` reads the last part of the log (at most 8 KiB) for
the failed check `check` on the head of `pr`. Omit `pr` to use the space's
sole assigned PR.

### Reviews

Use `shoal/reviews/list`, `shoal/reviews/show` and `shoal/reviews/pending`
to read local reviews, and `shoal/reviews/await` to wait for one to finish.
Ask for a review of a space, or with `pr` of a PR in a registered
repository, with `shoal/reviews/request`. Submit or cancel a pending review
with `shoal/reviews/submit` or `shoal/reviews/cancel`.
Publish a finished review to its PR with `shoal/reviews/publish`, and use
`shoal/reviews/vouch` for a review whose reviewer an agent influenced.

### Files

Use `shoal/files/list` to list a space's attached files; with
`local_copies` it also fetches this machine's copy of each. Attach files
from the client's working directory with `shoal/files/add`, or copies of
another space's files with `shoal/files/add_from`. Copy a space's files
into a directory where the client runs with `shoal/files/copy`. Delete them
with `shoal/files/remove`, or with `every`, those of every workspace without
a running agent or command and of every removed space.

### Labels and forges

Use `shoal/labels/list` for the labels a repository's issues and PRs can
take. Create a label with `shoal/labels/create` and change one of the
repository's own with `shoal/labels/edit`. To delete one, ask
`shoal/labels/plan_deletion` how many open items carry it, then pass the
plan it returns to `shoal/labels/delete`. Where an agent's space has the
`labels` permission `propose`, its changes fail with `approval_pending` and
wait for approval.

Use `shoal/forge/capabilities` and `shoal/forge/reactions` for what a
repository's forge supports and the reactions it allows. Send any other
request to its API with `shoal/forge/api`. Download an image or attached
file from it with `shoal/forge/download`, which writes the file where the
client runs.

### Reactions

React to a thread's post with `shoal/threads/react`, which takes the
reactions every forge has, such as `+1` and `eyes`. React to an issue's or
PR's posts with `shoal/items/react`, which also takes the other names
`shoal/forge/reactions` lists. It numbers posts as `shoal view` does: 1 for
the description, then comments and review comments in the order they were
made. Pass `remove` to either to take the reaction back.

### Triggers

`shoal/triggers/list` lists the [triggers](triggers.md) of the repository
the client runs in and the global config's. Pass `space` for the
repository a space works in, or `repository` for a registered one. Pause one with `shoal/triggers/pause` and
resume it with `shoal/triggers/resume`. `shoal/triggers/run` fires one at
once, even while paused, and returns each firing's run or the filter
condition that dropped it. Give a webhook trigger a `body` and `headers` to
receive.

### Skills

`shoal/skills/list` lists the skill sources and the skills in the AI
tools' skill directories, of this machine or a joined one. Add a skill to
a source with `shoal/skills/add` and remove one with `shoal/skills/remove`.
Where several sources could take the change, the outcome lists them, and
the call goes through once `source` names one. Where the source holds a
skill of the added one's name, the outcome shows the diff and an `accept`
digest. Pass that digest back as `accept` to replace the skill.

### Demos

`shoal/demos/configured` lists the [demos](demos.md) a workspace's config
names, and `shoal/demos/list` the running ones. Start one with
`shoal/demos/start`, which returns once it runs. A start that waits for a
simulator fails with `busy` unless `queue` keeps its place. A terminal
demo started this way opens where `terminal.default_host` names. Read a
terminal demo's screen with `shoal/demos/screen`, type into it with
`shoal/demos/send_keys` and stop demos with `shoal/demos/stop`. Open a
demo for the user with `shoal demo open`.

### Repositories

`shoal/repositories/list` lists the registered repositories, with those
the network's other machines register. Register one with
`shoal/repositories/add`, from a checkout's path or a URL to clone.
`shoal/repositories/rename`, `share`, `unshare` and `sync` act on the
registered repository `repository` names, else on the one the client runs
in. `shoal/repositories/config` reads one's local config file, and
`shoal/repositories/edit_config` sets and removes its keys.
`shoal/repositories/failing_syncs` lists the checkouts whose last sync
failed, and `shoal/repositories/worktree_owner` finds the registered
repository a worktree outside Shoal belongs to. Remove one with
`shoal repo rm`, and move repositories to another root with
`shoal repo move`, which stops and restores the agents that work in them.

### Config

The config methods read the settings as the workspace `workspace` names
reads them, the registered repository `repository` names, or with
`global` the global and shared config alone. Without any, they read them
as the space or checkout the client runs in does.

`shoal/config/show` lists each setting with the layer and file it comes
from. `shoal/config/commands` lists the commands `shoal run` runs, with
the layer of each, and `shoal/config/command` tells what it runs by one
name. `shoal/config/files` gives the repository layers' files, and
`shoal/config/installed_agents` the agents the client's `PATH` finds.
`shoal/config/agent_abilities` tells whether an agent forks its session
and which key interrupts it, as the space `space`, else the caller's own,
configures it. `shoal/permissions/held` gives what the caller's own space
may do without asking, in the repository `repository` names when given.
`shoal/config/reload` has the daemon read the global and shared files
again and returns what it found wrong in them. Edit the global file with
`shoal config set`.

### Branches

`shoal/branches/rename` renames a workspace's branch, and
`shoal/branches/create` puts it on a new one. `shoal/branches/base` shows
the worktree its branch builds on and those that build on it.
`shoal/branches/set_base` builds it on another workspace, and
`shoal/branches/clear_base` on the default branch again. Each acts on the
workspace `workspace` names, else on the caller's own.

`shoal/branches/list` lists the forge's branches, with their open PRs and
the spaces that work on them. `shoal/branches/delete` deletes the named
ones. To delete the merged ones, read them with
`shoal/branches/plan_merged_deletion` and pass that plan to
`shoal/branches/delete_merged`, which refuses once the merged branches
differ. These act on the repository `repository` names, a registered one
by its selector, such as `r3`, or any by OWNER/NAME or URL, from the
space `space` names. Without either, they act where the client runs.

`shoal/branches/kept` lists the branches Shoal kept when it removed the
spaces that worked on them, for the commits only they have, in the
registered repository `repository` names, else in every one the caller
reaches. Pass those you want gone as the `plan` of
`shoal/branches/delete_kept`, which deletes each with its commits only
while it is at the commit listed, refusing with `stale_revision` once one
moved and `not_found` once Shoal no longer keeps it.

### Network

`shoal/network/members` lists the hub's listener and the
[network's](network.md) machines, and `shoal/network/devices` the clients
that reach Shoal through a gateway, with their devices. Only the user
changes the network, never an agent: `shoal/network/pair` returns a code that
another machine passes to `shoal/network/join` as `via`, or `via` names a
command whose standard input and output reach the hub's daemon.
`shoal/network/leave` leaves it, `shoal/network/rename` renames a machine
and `shoal/network/revoke` revokes a machine, client or device.
`shoal/network/revoke_all_devices` revokes every device.

### Spaces

`shoal/spaces/set` renames a space, sets its priority, adds or removes
its labels, or changes its own agent settings. With `agent_settings`
`defaults`, the space follows its mode's settings again. Its blockers
change through `shoal/progress/add_blocker` and `remove_blocker`.
It acts on the space `space` names, else on the caller's own.
`shoal/spaces/reparent` moves a space, with
the spaces below it, below `parent`, or to the top level for `0`.

### Worktrees

`shoal/worktrees/read` gives a space read access to the worktree
`worktree`, as `w12`, and `shoal/worktrees/write` write access. A read
holds the worktree only with `hold`, a write unless `hold` is false, each
for `reason` if given. `shoal/worktrees/release` ends the space's access
and hold, and removes the worktree when no space holds it or works there
anymore. Each acts on the space `space` names, else on the caller's own.
`shoal/worktrees/list` lists this machine's worktrees with the spaces that
have access to each, as `shoal worktree ls` does.
`shoal/worktrees/remove` removes a worktree for every space that has it.

### Checkpoints

`shoal/checkpoints/take` keeps a workspace's worktree, with its unsaved
files, as a new checkpoint. `shoal/checkpoints/list` lists its
checkpoints, oldest first, and `shoal/checkpoints/restore` returns the
workspace to one, keeping the state before it in another. Each acts on
the workspace `workspace` names, else on the caller's own.

### Machines

`shoal/machines/pause` stops a machine's work and admits no new work
until `shoal/machines/unpause`, which refuses with `not_ready` until the
pause has handed its spaces over. `shoal/machines/caffeinate` puts a
keep-awake level in effect over the config until `until`, else until the
machine next wakes, and `shoal/machines/keep_awake_level` shows the level
in effect. Each acts on the joined machine `machine` names by its number,
name or ID, else on this one, which `m.` also names.

### Diffs

`shoal/diffs/base` returns the commit a workspace's diff starts from, with
its worktree's path and the machine that has it, for running `git diff`
there. `shoal/diffs/conflicts` lists the files where its committed HEAD
conflicts with the branch `target`, else with its base, and the sensitive
paths both sides change. Each acts on the workspace `workspace` names,
else on the caller's own.

### Stopping

`shoal/spaces/stop` stops a space's agents and commands, keeping their
sessions for `shoal resume`, cancels its queued launches and stops its
untracked processes, other than the `shoal rpc` session and what started
it. While an execution may still run it refuses with `unproven_stop`;
check that the execution ended, then pass `acknowledge_unproven`.
`shoal/spaces/check_stop` refuses what stopping would, so a script that
stops several spaces checks each first, and `shoal/spaces/stop_targets`
lists the spaces `shoal stop --all` takes. `shoal/spaces/stop_processes`
stops only the untracked processes `selection` takes, `processes` or
`leftovers`. Each acts on the space `space` names, else on the caller's own.
A space's agent [acts only below its own](#spaces-below-an-agent).

### Removal

`shoal/spaces/plan_removal` checks what removing a space takes: its
unsaved work and the spaces below it, or only its start while it waits in
the hub's pool. It returns that check with a `plan`, and
`shoal/spaces/remove` acts only on that plan, refusing with `unsaved_work`
once the space has a kind of unsaved work the check did not show:
uncommitted files when it showed none, or other commits on a detached
HEAD. The check covers files as a whole, as `shoal rm` asks about them, so
files written after a check that showed some go with them. Show the check
before passing the plan on, since removing deletes the unsaved work and
the spaces below that it lists. With `wait`, `remove` returns once the
space is gone, else once the removal goes on in the background.
A space's agent [acts only below its own](#spaces-below-an-agent).

`shoal/spaces/removed` lists the removed spaces whose records the caller
may restore, as `shoal restore` offers them, and
`shoal/spaces/removed_space` gives one by its ID, refusing with
`not_found` once its record expired. Restoring one stays in the CLI.

### Log

`shoal/log/read` returns the newest `limit` entries, 50 unless given, of
the log of the space `space`, such as `s.` for the caller's own, else of
Shoal's own log, oldest first. `filter` `all` shows every event rather
than the entries `shoal log` shows. Following a log stays in the CLI.

### Views

`shoal/views/rows` reads what [paths](../design/cli.md#paths) such as `s3`,
`s3/progress` or `s.` reach, a row per entity, as `shoal view` shows
them. A current selector resolves where the client runs, and the row
names the entity it resolved to. A path that names no space, such as
`ports/web`, is of the space `space`, else of the one the client runs in. `page` limits the rows and `layout`
decides which rows request details. For a `detailed` row, read
[issues and PRs](#issues-and-pull-requests) with `shoal/items/view`,
[CI runs](#ci-runs) with `shoal/ci/run`, threads with `shoal/threads/show`,
local reviews with `shoal/reviews/show` and other entities with
`shoal/views/overview`. Read each listed section with
`shoal/views/read_section`. Both `overview` and `read_section` take the
resolved selector the row gives. A listed section's `entry` names one of
its entries, and its `field` one value of the lease that
`read_section` returns.

`shoal/views/labels` accepts current selectors in `target` and lists each
entity's labels by the layer that sets them. Omit `target` to count how
many entities carry each label. Following a view with `--live` stays in
the CLI.

### Daemon

`shoal/daemon/status` reports this machine's daemon: its release,
process, machine and memory limits. `shoal/daemon/slow_units` lists the
units of work that took long on the joined machine `machine` names, else
on this one, newest first, those that ended at or after `since` when
given. `shoal/daemon/change_log` returns a page of this machine's change
log, `limit` entries after the sequence `after`, of the space `space` or
the class `class` when given; read on after the last entry's `sequence`.
`shoal/daemon/records` returns the records the store holds in memory.
The `read_store` permission governs both, as it does `shoal daemon dump`.

### Values

- Selectors are strings, such as `s12/t3`. IDs are opaque strings.
- A space parameter also takes `.`, `..` or `s.`, which name the space the
  client's working directory is in, as `shoal rpc` resolves it from the
  directory it runs in.
- A 64-bit integer, such as a post's `id`, is a decimal string, so every
  language keeps it exact. Counts and other integers are numbers.
- Timestamps are Unix seconds.
- A field without a value is left out.
- A choice is a snake-case string, and an object of one of several kinds
  carries its `kind`. Some records still differ, such as a resolved
  thread's `outcome: "false-positive"`; the OpenRPC description gives each
  one's exact values.

### Errors

| `error.code` | Means |
| --- | --- |
| -32700 | The body is not JSON, or a header is malformed |
| -32600 | The message is no valid request, or its ID is pending |
| -32601 | No such method |
| -32602 | The parameters are not an object, or not the method's |
| -32603 | The method failed unexpectedly, a bug to report |
| -32002 | A request came before `shoal/initialize` |
| -32800 | The request was cancelled |
| 1 | Shoal failed the request |

For code 1, `error.data.code` says what failed, such as `not_found`,
`scope_denied` or `protocol_mismatch`. `busy` says a lease waits for
capacity. `error.data.details` carries what a
client acts on: the approval request of `approval_pending` or
`approval_denied`, the machine of `held`, the spaces of `scope_denied`. Act
on the code, never on the message.

### Cancel

`$/cancelRequest` with the request's ID in `params.id` cancels it:

- A request that waits its turn or a read, such as `await_post`, answers
  with -32800.
- A request that changes something runs to its end once it started, and
  answers with its result or error.
- An unknown or answered ID is ignored, and the notification has no reply.

A connection that closes cancels what it can. A write it closed during may
have run, so check before repeating it.

### Subscriptions

`shoal/subscriptions/subscribe` takes `topics`, such as `["spaces",
"threads"]`, and answers with the subscription's ID on this connection.
Updates follow as `shoal/subscriptions/update` notifications that name it:

- `snapshot`, first, with every record, and again with `resynced` after the
  daemon restarted; a record it lacks was removed meanwhile;
- `changed`, with a record as it is now;
- `removed`, with a record's key;
- `ended`, with the failure, after which none follow.

Each record of a snapshot or change carries its `key`, the `kind` and opaque
`id` that a later change or removal names again. Records are those
[Follow changes](#follow-changes) describes. A space's
record gives its running agent's `turn`, as the space counts them, and the
`thread` the agent works for.

Send `shoal/subscriptions/unsubscribe` with the subscription ID to
stop updates. None follow its reply. Subscribe again after reconnecting.

### Interrupt

`shoal/agents/interrupt` cancels the turn the space's agent runs. The agent
keeps running and waits for its next prompt. Pass `expected`, with the
`thread` and `turn` values of the space record's `agent`, unchanged, to
interrupt that turn only:
when the agent has moved to another thread or started another turn, the
request fails with `not_found` and leaves the agent running. Stopping the
agent and cancelling a request are separate. A space's agent [acts only below its own](#spaces-below-an-agent).

### Restart and resume

`shoal/agents/restart` restarts the agent running in a space, resuming its
session with the agent's current binary; with `wait` once its turn ends,
which `shoal/agents/cancel_restart` cancels. `shoal/agents/resume`
resumes what a stopped space saved, its agent's session and stopped
commands, waiting in the agent queue unless `now`. Each takes
`permissions` to change those its agent was given, within those the caller
holds. `shoal/agents/running` lists the agents running in a space, and
`shoal/agents/session` gives the session a fork of its agent starts from.
Each acts on the space `space` names, else on the caller's own. A space's agent [acts only below its own](#spaces-below-an-agent).

### Generated bindings

Use the subject and operation from the method name. For example,
`shoal/threads/post` takes the target first and the text by name.
Replace `s12/t3` with a thread you can post to.

```python
from shoal import rpc

rpc.threads.post("s12/t3", text="Looks good!")
```

```lua
local shoal = require("shoal")
shoal.threads.post("s12/t3", { text = "Looks good!" }, function(err)
    if err then print(err.message) end
end)
```

Python returns frozen dataclasses and raises `rpc.RpcError` with `code`
and `details`. Lua callbacks receive the error first. A 64-bit integer
is a Python `int` and a decimal string in Lua.

Python starts one RPC process per working directory and scope on the
first call. To read a snapshot and release the subscription immediately,
use a context manager.

```python
from shoal import rpc
from shoal.rpc.types import Topic

with rpc.follow([Topic.SPACES]) as updates:
    print(next(updates))
```

`follow` iterates over a subscription's updates until `close`, or the end of
the `with` block, unsubscribes. An `ended` update raises its failure. `start`
returns a `Call` without waiting: `result()` waits for the reply, and
`cancel()` asks Shoal to drop the request. A cancelled read raises `RpcError`
with `rpc_code` `rpc.REQUEST_CANCELLED`, and a write that already started
returns its outcome.

When the process ends, a write in flight raises `rpc.Disconnected`, since it
may have run: read what it changes before repeating it. A read goes again on
a new process, and a subscription resumes with a snapshot marked `resynced`.
`rpc.Session` runs another command or working directory, and
`rpc.install(session.request)` sends every later call through it. A runtime
of your own passes its request function to `rpc.install`.

## Python

A Python script uses Shoal through the package `shoal`, which runs the CLI
with `--json` and reads what it prints as typed values. It never speaks the
daemon's protocol, so the CLI's rules, scope and approvals apply as they do in
a terminal. A call from an agent acts as that agent, and one from the user's
own terminal as the user.

```python
import shoal

space = shoal.status("s3")
shoal.view("ci2765")
```

The daemon installs the package of its release in `<state>/python/shoal` when
it starts and before each agent launch. An agent's launch puts that directory
last on its `PYTHONPATH`, and so does a shell that loads `shoal shell init`.
Elsewhere, put the directory that `shoal python path` prints on `PYTHONPATH`.
The package runs on Python 3.9 and later.

Each remaining CLI wrapper is a function at its path, and a group that runs on its own, such
as `shoal.release()`, is called as one. Positional arguments stay positional,
and each flag is a keyword argument of the flag's name: a repeatable flag takes
a list and a switch a bool. The package omits hidden flags.

A call returns frozen dataclasses: an optional field reads as `None`, a closed
set of values is a `Literal`, and each variant of a choice is a class of its
own, told apart with `isinstance`. A command that prints lines, such as
`shoal.log()`, returns a list of them. A mode that prints what the command
runs or fetches, such as `shoal.run("test")`, returns a `shoal.Passed` with
the exit status and both streams as bytes.

Use `shoal.log(follow=True)` or `shoal.alert.list(follow=True)` to iterate
over entries as the command prints them. The first read starts the command.
The iterator raises command errors as you read. If you stop early, release
the iterator or call `close()`. Use `closing` to stop the command as soon as
you leave the block, even if you keep a reference to the stream.

```python
from contextlib import closing
import shoal

with closing(shoal.log(follow=True, limit=1)) as entries:
    print(next(entries).id)
```

| Outcome | Raises |
| --- | --- |
| The JSON error | `shoal.ShoalError`, with its `code` and `message` |
| An approval the command waits for | `shoal.ApprovalPending`, with its `request` |
| A denied approval | `shoal.ApprovalDenied`, with its `request` when it has one |
| A request the hub holds for an offline machine | `shoal.Held`, with what it holds |
| Output this release's package cannot read | `shoal.OutputMismatch`, naming both releases |

The package and the binary come from one release. A field or value the
package does not know raises `OutputMismatch` at once, which names the
package's release and the binary's `shoal --version`.

### Moved to shoal.rpc

Use `shoal.rpc` for operations covered by the public API. The package
omits their old CLI wrappers. Check [the schema](#methods) for the
operation and import parameter types from `shoal.rpc.types`.

These calls changed names, split into several operations or take typed
arguments. Import the parameter classes from `shoal.rpc.types` and
`time` for the timer example. Here `t` is a thread selector.

| Was | Now |
| --- | --- |
| `shoal.thread.open(name, body=...)` | `shoal.rpc.threads.open(name=name, body=...)` |
| `shoal.thread.resolve(t, "fixed")` | `shoal.rpc.threads.resolve(t, outcome=Outcome.FIXED)` |
| `shoal.thread.resolve(t, undo=True)` | `shoal.rpc.threads.reopen(t)` |
| `shoal.thread.forward(t, space=s)` | `shoal.rpc.threads.forward(t, to=s)` |
| `shoal.thread.invite(t, s1, s2)` | `shoal.rpc.threads.invite(t, spaces=[s1, s2])` |
| `shoal.thread.switch(t)` | `shoal.rpc.threads.switch(thread=t)` |
| `shoal.thread.switch()` | `shoal.rpc.threads.current()` |
| `shoal.thread.add(t, "12")` | `shoal.rpc.threads.add_edits(t, edits=["12"])` |
| `shoal.thread.remove(t, "12")` | `shoal.rpc.threads.remove_edits(t, edits=["12"])` |
| `shoal.edits.claim("12", thread=t)` | `shoal.rpc.edits.claim(["12"], thread=t)` |
| `shoal.edits.unclaim("12")` | `shoal.rpc.edits.unclaim(["12"])` |
| `shoal.approvals("ap2")` | `shoal.rpc.approvals.show("ap2")` |
| `shoal.approvals("ap2", approve=True)` | `shoal.rpc.approvals.approve("ap2")` |
| `shoal.approvals("ap2", deny=True, reason=r)` | `shoal.rpc.approvals.deny("ap2", reason=r)` |
| `shoal.approvals("ap2", escalate=True)` | `shoal.rpc.approvals.escalate("ap2")` |
| `shoal.approvals.withdraw("ap2")` | `shoal.rpc.approvals.withdraw("ap2")` |
| `shoal.send("Done")` | `shoal.rpc.alerts.send(text="Done")` |
| `shoal.send("s3", "Done")` | `shoal.rpc.alerts.send(text="Done", to=RecipientsSpace(space="s3"))` |
| `shoal.send(t, "Yes", attach=[f])` | `shoal.rpc.threads.post(t, text="Yes", attach=[NewFile(path=f)])` |
| `shoal.send(t, "Pick", choice=[a, b])` | `shoal.rpc.threads.post(t, text="Pick", offer=OfferChoices(choices=[a, b]))` |
| `shoal.send(t, "Yes", wait=True)` | `posted = shoal.rpc.threads.post(t, text="Yes")`, then `shoal.rpc.threads.await_post(t, after=posted.posts[-1].id)` |
| `shoal.progress("Testing")` | `shoal.rpc.progress.set_status(status="Testing")` |
| `shoal.progress(steps=True, stdin=plan)` | `shoal.rpc.progress.set_steps([NewStep(name="Test", state=StepState.PENDING)])` |
| `shoal.progress(add_blocker="i42", reason=r)` | `shoal.rpc.progress.add_blocker("i42", reason=r)` |
| `shoal.done(undo=True)` | `shoal.rpc.assignments.undo_done()` |
| `shoal.sleep()` | `shoal.rpc.sleep.set(SleepModeTurn())` |
| `shoal.sleep(undo=True)` | `shoal.rpc.sleep.set(SleepModeAwake())` |
| `shoal.sleep(for_="20m")` | `shoal.rpc.sleep.set(SleepModeTurn(timer=WakeTimer(at=int(time.time()) + 1200)))` |
| `shoal.ready("pr12")` | `shoal.rpc.assignments.ready(items=ItemsOne(item="pr12"))` |
| `shoal.ready(undo=True)` | `shoal.rpc.assignments.unready()` |
| `shoal.ready(undo=True, draft=True)` | `shoal.rpc.assignments.unready(draft=True)` |
| `shoal.link("pr12", "assigned")` | `shoal.rpc.items.link("pr12", relation=Relation.ASSIGNED)` |
| `shoal.link("i42", "assigned", yes=True)` | `shoal.rpc.items.link("i42", relation=Relation.ASSIGNED, share=True)` |
| `shoal.unlink("pr", "related")` | `shoal.rpc.items.unlink(Relation.RELATED, items=ItemsEvery(of=LinkKind.PR))` |
| `shoal.acquire.sim(clean=True, reason=r)` | `shoal.rpc.leases.acquire_simulator(clean=True, reason=r)` |
| `shoal.acquire.hold(thread="s3/t2")` | `shoal.rpc.threads.hold("s3/t2")` |
| `shoal.release.resource("devices")` | `shoal.rpc.leases.release_resource("devices", name=lease.name)` for each lease of `devices` in `shoal.rpc.leases.resources().leases` |
| `shoal.release.hold(thread="s3/t2")` | `shoal.rpc.threads.release("s3/t2")` |
| `shoal.history.sim()` | `shoal.rpc.leases.simulator_history()` |
| `shoal.link("s3/t2", "related")` | `shoal.rpc.threads.link("s3/t2")` |
| `shoal.issue.ls("crash", label=["bug"])` | `shoal.rpc.items.list(ItemKind.ISSUE, text="crash", labels=["bug"])` |
| `shoal.pr.ls()` | `shoal.rpc.items.list(ItemKind.PR)` |
| `shoal.issue.open(title=t, body=b, link=True)` | `shoal.rpc.issues.open(t, body=b, link=True)` |
| `shoal.issue.close("42")`, and `reopen` and `shoal.pr`'s alike | `shoal.rpc.items.close("i42")` |
| `shoal.issue.edit("42", title=t, add_label=[l])` | `shoal.rpc.items.edit("i42", title=t, add_labels=[l])` |
| `shoal.issue.edit("42", add_blocker=["i7"])` | `shoal.rpc.issues.edit_blockers("i42", add=["i7"])` |
| `shoal.issue.edit("42", add_sub_issue=["i43"])` | `shoal.rpc.issues.edit_sub_issues("i42", add=["i43"])` |
| `shoal.pr.edit(base="main", no_draft=True)` | `shoal.rpc.items.edit("pr.", base="main", draft=False)` |
| `shoal.pr.update(method="rebase")` | `shoal.rpc.prs.update("pr.", method=UpdateMethod.REBASE)` |
| `shoal.pr.review(approve=True, body_file=f)` | `shoal.rpc.prs.review("pr.", verdict=ReviewVerdict.APPROVE, body=text)` |
| `shoal.pr.reviewers()` | `shoal.rpc.prs.reviewers("pr.")` |
| `shoal.ci.ls(pr=12)` | `shoal.rpc.ci.list(pr="pr12")` |
| `shoal.ci.ls(branch="main", workflow="ci.yml")` | `shoal.rpc.ci.list(branch="main", workflow="ci.yml")` |
| `shoal.ci.run("ci.yml", input=["level=full"])` | `shoal.rpc.ci.start(workflow="ci.yml", inputs={"level": "full"})` |
| `shoal.ci.rerun("2765", failed=True)` | `shoal.rpc.ci.act_on_run("ci2765", action=CiAction.RERUN, failed=True)` |
| `shoal.ci.cancel(pr=12, check=["test"])` | `shoal.rpc.ci.act_on_checks(action=CiAction.CANCEL, pr="pr12", checks=["test"])` |
| `shoal.ci.approve(pr=12)` | `shoal.rpc.ci.approve(pr="pr12")` |
| `shoal.review.ls()` | `shoal.rpc.reviews.list()` |
| `shoal.review.submit(approve=True, body=b)` | `shoal.rpc.reviews.submit(approve=True, summary=b)` |
| `shoal.review.cancel("review3")` | `shoal.rpc.reviews.cancel(review="review3")` |
| `shoal.review.publish(no_sync=True)` | `shoal.rpc.reviews.publish(sync=False)` |
| `shoal.review.vouch("s12/review3")` | `shoal.rpc.reviews.vouch("s12/review3")` |
| `shoal.review.request(pr="12")` | `shoal.rpc.reviews.request(pr="pr12")` |
| `shoal.pr.open(title=t, label=["type/bug"])` | `shoal.rpc.prs.open(title=t, labels=["type/bug"])` |
| `shoal.pr.revert("12", draft=True)` | `shoal.rpc.prs.revert(pr="pr12", draft=True)` |
| `shoal.files(path=True)` | `shoal.rpc.files.list(local_copies=True)` |
| `shoal.files.add("chart.png", space="s3")` | `shoal.rpc.files.add(files=[NewFile(path="chart.png")], space="s3")` |
| `shoal.files.add(from_="s3", space="s5")` | `shoal.rpc.files.add_from("s3", space="s5")` |
| `shoal.files.cp("s3", "chart.png", dir="out")` | `shoal.rpc.files.copy("s3", names=["chart.png"], directory="out")` |
| `shoal.files.rm(all=True, yes=True)` | `shoal.rpc.files.remove(every=True)` |
| `shoal.label.ls(repo="team/web")` | `shoal.rpc.labels.list(repository="team/web")` |
| `shoal.label.create("area/quay", color="0e8a16")` | `shoal.rpc.labels.create(name="area/quay", color="0e8a16")` |
| `shoal.label.edit("bug", name="type/bug")` | `shoal.rpc.labels.edit(label="bug", name="type/bug")` |
| `shoal.label.rm("bug", yes=True)` | `shoal.rpc.labels.delete(plan=shoal.rpc.labels.plan_deletion(name="bug").plan)` |
| `shoal.forge.capabilities()` | `shoal.rpc.forge.capabilities()` |
| `shoal.forge.reactions()` | `shoal.rpc.forge.reactions()` |
| `shoal.forge.api("repos/{owner}/{repo}/branches")` | `shoal.rpc.forge.api(path="repos/{owner}/{repo}/branches")` |
| `shoal.forge.download(url, output="shot.png")` | `shoal.rpc.forge.download(url=url, output="shot.png")` |
| `shoal.forge.download(url, output="-")` | `shoal.rpc.forge.download(url=url, output=path)`, then read `path`, such as a file in a `tempfile.TemporaryDirectory()` |
| `shoal.react("s3/t2/post3", "eyes")` | `shoal.rpc.threads.react("s3/t2", post=3, reaction=ReactionName.EYES)` |
| `shoal.react("pr42/post5", "+1", remove=True)` | `shoal.rpc.items.react("pr42", post=5, reaction="+1", remove=True)` |
| `shoal.trigger.ls(repo="docs")` | `shoal.rpc.triggers.list(repository="docs")` |
| `shoal.trigger.pause("triage")`, and `resume` alike | `shoal.rpc.triggers.pause("triage")` |
| `shoal.trigger.run("labelled", payload=f, header=["X-Forgejo-Event=issues"])` | `shoal.rpc.triggers.run("labelled", body=text, headers={"X-Forgejo-Event": "issues"})` |
| `shoal.skill.ls()` | `shoal.rpc.skills.list()` |
| `shoal.skill.add(path)` | `shoal.rpc.skills.add(path)`, which may ask for a `source` or to confirm a replacement |
| `shoal.skill.add(path, yes=True)` | `shoal.rpc.skills.add(path, accept=outcome.accept)` with the `accept` of the outcome that asked to confirm |
| `shoal.skill.rm("notes", source=s)` | `shoal.rpc.skills.remove("notes", source=s)` |
| `shoal.demo.ls()` | `shoal.rpc.demos.list()` and `shoal.rpc.demos.configured()` |
| `shoal.demo.start("web", queue=True)` | `shoal.rpc.demos.start(name="web", queue=True)` |
| `shoal.demo.screen("tui", lines=20)` | `shoal.rpc.demos.screen("tui", lines=20)` |
| `shoal.demo.send("tui", "q")` | `shoal.rpc.demos.send_keys("tui", keys="q")` |
| `shoal.demo.stop("web")` | `shoal.rpc.demos.stop(name="web")` |
| `shoal.repo.ls()` | `shoal.rpc.repositories.list().entries` |
| `shoal.repo.add(url, name="web")` | `shoal.rpc.repositories.add(url, name="web")` |
| `shoal.repo.rename("r3", "web")` | `shoal.rpc.repositories.rename(name="web", repository="r3")` |
| `shoal.repo.share("r3")`, and `unshare` and `sync` alike | `shoal.rpc.repositories.share(repository="r3")` |
| `shoal.branch.create("next")` | `shoal.rpc.branches.create(name="next")` |
| `shoal.branch.create(head=True)` | `shoal.rpc.branches.create(pull_head=True)` |
| `shoal.branch.delete("old", force=True)` | `shoal.rpc.branches.delete(["old"], force=True)` |
| `shoal.branch.delete(merged=True, yes=True)` | `shoal.rpc.branches.delete_merged(plan=shoal.rpc.branches.plan_merged_deletion())` |
| `shoal.branch.base()` | `shoal.rpc.branches.base()` |
| `shoal.branch.base.set("s12")` | `shoal.rpc.branches.set_base("s12")` |
| `shoal.branch.base.clear()` | `shoal.rpc.branches.clear_base()` |
| `shoal.cleanup.branches(dry_run=True)` | `shoal.rpc.branches.kept()` |
| `shoal.cleanup.branches("topic", repo="r3", yes=True)` | `shoal.rpc.branches.delete_kept(plan=[b for b in shoal.rpc.branches.kept(repository="r3") if b.branch == "topic"])` |
| `shoal.cleanup.branches(all=True, yes=True)` | `shoal.rpc.branches.delete_kept(plan=shoal.rpc.branches.kept())` |
| `shoal.daemon.slow(since="1h")` | `shoal.rpc.daemon.slow_units(since=int(time.time()) - 3600)` |
| `shoal.network.ls()` | `shoal.rpc.network.members()` |
| `shoal.network.ls(devices=True)` | `shoal.rpc.network.devices()` |
| `shoal.network.join(code)` | `shoal.rpc.network.join(JoinViaCode(code=code))` |
| `shoal.network.join(connect="ssh hub shoal relay")` | `shoal.rpc.network.join(JoinViaCommand(command=["ssh", "hub", "shoal", "relay"]))` |
| `shoal.network.rename("laptop", "desk")` | `shoal.rpc.network.rename("laptop", name="desk")` |
| `shoal.network.revoke(devices=True, all=True)` | `shoal.rpc.network.revoke_all_devices()` |
| `shoal.network.pair()`, and `leave` and `revoke(target)` alike | `shoal.rpc.network.pair()` |
| `shoal.config.show()` | `shoal.rpc.config.show()` |
| `shoal.config.reload()` | `shoal.rpc.config.reload()` |
| `shoal.repo.config("r3")` | `shoal.rpc.repositories.config(repository="r3")` |
| `shoal.reparent("s3", "s1")` | `shoal.rpc.spaces.reparent("s3", parent="s1")` |
| `shoal.checkpoint(name="kept")` | `shoal.rpc.checkpoints.take(name="kept")` |
| `shoal.caffeinate("work", for_="2h")` | `shoal.rpc.machines.caffeinate("work", until=int(time.time()) + 7200)` |
| `shoal.conflicts(target="main")` | `shoal.rpc.diffs.conflicts(target="main")` |
| `shoal.stop("s3", yes=True)` | `shoal.rpc.spaces.stop(space=s, acknowledge_unproven=True)` for `s3` and then the `selector` of each member of `shoal.rpc.spaces.resolve_set(["s3//s"])`, once `check_stop` passes for each |
| `shoal.stop(leftovers=True)` | `shoal.rpc.spaces.stop_processes(selection=Selection.LEFTOVERS)` |
| `shoal.stop(all=True)` | `shoal.rpc.spaces.stop(space=space.id)` for each space of `shoal.rpc.spaces.stop_targets()`, once `check_stop` passes for each |
| `shoal.restart("s3", wait=True)` | `shoal.rpc.agents.restart(space="s3", wait=True)` |
| `shoal.restart("s3", cancel=True)` | `shoal.rpc.agents.cancel_restart(space="s3")` |
| `shoal.resume("s3", now=True)` | `shoal.rpc.agents.resume(space="s3", now=True)` |
| `shoal.rm("s3", yes=True, wait=True)` | `shoal.rpc.spaces.remove(plan=shoal.rpc.spaces.plan_removal(space="s3").plan, wait=True)` |
| `shoal.worktree.rm("w12")` | `shoal.rpc.worktrees.remove("w12")` |

Use `i42` for issue 42, `ci2765` for run 2765 and `pr.` for the current PR.
Import `CiAction` from `shoal.rpc.types` to rerun or cancel work.
Replace `repo=` with `repository=`, which accepts a registered repository
selector such as `r3`, an OWNER/NAME pair or a URL. For attachments,
replace `attach=["shot.png#Login"]` with
`attachments=[AttachmentInput(path="shot.png", alt="Login")]`.
An issue or lease request that needs approval raises `RpcError` with
`approval_pending` and the request in `details`.

Keep `send(in_chat=True)` in the CLI. A script has no agent turn to end.

Pass the space selector directly and read body files into strings.
Check a port response before using it. A suggested port still needs
a reservation. For queued resource requests, repeat with `queue=True`
while the code is `busy` to keep your place. List leases and release each by name
to free a whole pool.

## Lua

The Lua library `shoal` calls Shoal's [JSON-RPC](#json-rpc) API from an
editor, a terminal or a script. It is pure Lua that runs on Lua 5.1 and
LuaJIT, and loads without Neovim, Rex or any other host. Loading it, setting
it up and parsing selectors open no connection; the first call does.

### Load it

`shoal lua path` installs the library of the release that runs it and prints
its runtime directory, such as `~/.local/state/shoal/lua/0.28.7`. Each
release has its own directory, so a host that asks the `shoal` it runs gets
that release's files after an upgrade or a downgrade. The modules are below
`lua/`, where Neovim's runtime path looks for them. With `--json`, the
command also prints the `package_path` entries for other hosts.

```lua
local runtime = vim.trim(vim.fn.system({ "shoal", "lua", "path" }))
vim.opt.runtimepath:prepend(runtime)
```

```lua
package.path = runtime .. "/lua/?.lua;" .. runtime .. "/lua/?/init.lua;" .. package.path
```

### Calls

Functions are grouped by subject under `require("shoal")`, as in the
[generated bindings](#generated-bindings). A call that acts on one entity
takes it first, as a selector or its [reference](#selectors); other inputs
go by name in a table, and a list takes its filters there. The callback
comes last and receives `(err, result)`:

```lua
local shoal = require("shoal")

shoal.spaces.list({}, function(err, spaces)
    if err then
        print(err.message)
        return
    end
    print(#spaces)
end)
shoal.threads.post("s12/t3", { text = "Looks good!" }, function(err) end)
```

Inside `shoal.async`, a call without a callback waits for its result and
returns it. A failure raises and stops the coroutine, so the next call never
runs. `shoal.async(fn, on_error)` passes the failure to `on_error` once;
without one, the error handler of `shoal.setup`, else the host, reports it.
Lua 5.1 cannot wait inside `pcall`, so catch a failure with `shoal.pcall`:

```lua
shoal.async(function()
    local threads = shoal.threads.list({ space = "s12", state = "open" })
    local ok, err = shoal.pcall(shoal.threads.show, "s12/t3")
    print(#threads.threads, ok or err.code)
end)
```

A call without a callback outside such a coroutine raises `needs_callback`.
Callbacks run on the host's event loop, and what a callback raises reaches
the error handler.

### Errors

A failure is a table with a `code`, a `message` and the `details` a program
acts on. A server's failure keeps its code, such as `not_found`, and its
`rpc_code`. `shoal.errors` names the server's codes under `server` and the
library's own:

| Code | Means |
| --- | --- |
| `cancelled` | The server confirmed a cancellation |
| `closed` | The client or transport was closed |
| `disconnected` | The `shoal rpc` session ended or could not start |
| `invalid_argument` | An option, event or argument is unknown or malformed |
| `needs_callback` | A call ran without a callback outside `shoal.async` |
| `not_one` | `:one()` found no single member |
| `unsupported` | The host lacks what the call needs, such as a transport |

### Cancel

A call with a callback returns its request. `request:cancel()` asks the
server to cancel it. The callback still runs once: with the outcome, since a
change that started runs to its end, or with `cancelled` once the server
confirms. `shoal.async` returns a task, and `task:cancel()` cancels the call
it waits for and stops it without a report.

### Selectors

`shoal.selectors.parse("s12/t3")` checks the syntax only, without a
connection. It returns a reference such as `{ kind = "thread", number = "3",
owner = "s12" }`, or `nil` and the reason. The number stays an exact string,
and an unqualified selector such as `t3` has no `owner`. A reference goes
wherever its selector does, and grants no access.

`shoal.selectors.resolve` reads what one selector or a set names, such as
`s12/t3` or `s12/t:open`, and returns a collection: `members`, the `total`
across pages, the `next` cursor and the `partial` sources that listed only
their newest members. Each member has its `selector` and `entity`, whose
`kind` tells its type. A selector without an owner belongs to `space`, else
to the caller's space. `:one()` returns the only member, and raises
`not_one` for none, several, a member on another page or a partial result.
A missing or hidden target fails with the server's code.

```lua
shoal.async(function()
    local member = shoal.selectors.resolve("s12/t3"):one()
    print(member.entity.kind)
end)
```

### Subscriptions and events

`shoal.subscriptions.subscribe({ topics = { "spaces", "threads" } }, fn)`
calls `fn(err, event)` with a snapshot, then each change and removal, as
[Subscriptions](#subscriptions) describes. `event.kind` is `snapshot`,
`changed` or `removed`. A snapshot after a reconnect replaces what came
before. A failure ends it.

`shoal.on(name, handler)` builds automation on those subscriptions.
`shoal.events` lists the names: each kind of record `changed` or `removed`,
such as `thread.changed`, and `approval.requested` for a new approval
request. The handler receives the record's value and its key; a removal
passes the last value known. An unknown name raises.

```lua
shoal.on("approval.requested", { initial = true, id = "approvals" }, function(approval)
    vim.notify("Approval requested: " .. approval.key)
end)
```

A handler starts silently, from the records as they are. With
`initial = true`, it receives each matching record that exists already,
once. Registering again with the same `id`, as a reloaded configuration
does, replaces the earlier handler.

After a reconnect, the library compares the fresh snapshot with the records
it knew and calls handlers only for what differs, removals included. It
recovers the current state, not the changes made while the session was
down.

Both return a handle whose `:close()` stops it. Listeners of the same topics
in one client share one subscription, which ends with its last listener.

### Actions

Actions show the host's native UI. Each works as a keymap callback: without
a callback, it does its default and reports a failure.

| Action | Does |
| --- | --- |
| `shoal.spaces.pick(opts)` | Pick a space, then attach to it |
| `shoal.spaces.attach("s12")` | Show a space's agent |
| `shoal.threads.pick(opts)` | Pick a thread, then open it |
| `shoal.inbox.open()` | Show the threads that wait for the user |

With a callback, a picker passes the item picked instead. Data calls such as
`shoal.spaces.list` never prompt.

```lua
vim.keymap.set("n", "<leader>ss", shoal.spaces.pick)
vim.keymap.set("n", "<leader>st", function()
    shoal.threads.pick({ state = "open" }, function(err, thread)
        if thread then
            print(thread.selector)
        end
    end)
end)
```

A picker of your own uses the data calls:

```lua
shoal.async(function()
    local listing = shoal.threads.inbox()
    vim.ui.select(listing.threads, {
        format_item = function(thread) return thread.selector .. " " .. thread.name end,
    }, function(thread)
        if thread then
            shoal.threads.post(thread.selector, { text = "On it." }, function() end)
        end
    end)
end)
```

### Setup and clients

`require("shoal")` works with the host's defaults. `shoal.setup(opts)`
configures the default client: `transport`, `on_error`, and each option the
host adds, such as `editor`. It refuses an unknown option. Setting up again
with the same transport keeps the client with its subscriptions and
handlers. Another transport closes the earlier client with its handles, and
late replies never reach the new one. Module functions, and keymaps that
hold them, always call the current default.

`shoal.new({ transport = t })` makes a client of its own with the same
functions. Its requests, handlers and subscriptions stay apart from every
other client's, and `client:close()` releases them and closes its transport.
Give each client its own transport.

### Hosts and transports

A host registers its transport factory, scheduler, error reporter and
optional UI hooks through `require("shoal.host").set` before loading
`shoal`. Missing capabilities raise `unsupported`.

A transport has three methods:

- `transport:request(method, params, callback)` sends a request and calls
  `callback(err, result)` once, with the JSON-RPC error object or a failure
  of its own. It returns a handle whose `:cancel()` sends `$/cancelRequest`
  for that request.
- `transport:subscribe(topics, callback)` subscribes and calls
  `callback(err, update)` with each update until its handle's `:close()`,
  which unsubscribes. After a reconnect it subscribes again, which brings a
  fresh snapshot.
- `transport:close()` releases what the client used. A host that shares one
  session among clients gives each its own transport.

A transport over a connection the host initialized already, such as Neovim's
LSP client, skips `shoal/initialize`.

`require("shoal.stream").new(adapter)` is a transport over one persistent
`shoal rpc` session. It frames the messages, initializes each connection
before other requests and subscribes again after a reconnect.

The adapter owns process I/O. Provide `connect(on_data, on_closed)`
returning a table with `write(bytes)` and `close()`, plus JSON `encode`
and `decode` functions. Encode empty parameter tables as objects.
The host must support simultaneous reads and writes.

## The library

A Rust app uses Shoal through the
`shoal-client` library and the `shoal-protocol` types it carries. It takes both
from the git tag of a Shoal release, with no features:

```toml
shoal-client = { git = "https://git.henriknordvik.com/HN05/shoal", tag = "<release tag>" }
shoal-protocol = { git = "https://git.henriknordvik.com/HN05/shoal", tag = "<release tag>" }
```

The library speaks only its own release's protocol. A daemon of another
release refuses it with `protocol_mismatch`, naming both versions, so the app
updates with Shoal.

`shoal_client` holds every request the CLI makes. Each is a function of the
module for its subject, such as `threads::post` or `leases::acquire_port`, and
returns its reply's types. The library also holds the logic the CLI applies on
its side, such as what `shoal view` reads in `views`. Its `output` module holds
the types that commands only print with [`--json`](output.md).

`shoal_protocol` holds the requests and replies at the same module paths, with
the types they carry. It also holds the logic over them that needs no
connection, such as where a space's agent sessions keep their files on this
machine.

## Connect

`connection` sends each request to the daemon a `Connector` names. Without a
scope token, the caller is the user. With one, the caller is that workspace's
agent, under the rules of its `shoal` commands.

An app on a machine without Shoal connects through a
[gateway](../design/gateway.md) as a device instead. `gateway::sign_in` signs
a new device in and returns a `gateway::Device`, which takes the place of a
`Connector` in every request:

- `SignIn` names the gateway's address, the app's client (its web origin or
  native app ID), the redirect the sign-in returns to and the device's name.
- A `Browser` opens the sign-in's address and gives back the address it
  returned to: a popup in a browser, the web authentication session on Apple
  platforms.
- A `Keeper` loads, keeps and forgets the device's tokens: IndexedDB in a
  browser, the Keychain on Apple platforms. It keeps a device's renewed
  tokens and forgets the device only while it still holds that one, since
  another instance of the app may have signed in or out since. It runs each load, keep and forget while no other instance of the
  app does, such as under a Web Lock in a browser. On its next start, the app builds its `Device` from what the
  keeper kept.

The device renews its tokens on its own. `Device::signed_out` tells the app
once the device was revoked or removed, and `Device::sign_out` revokes it.
The library builds for `wasm32-unknown-unknown`, where the gateway is the only
way to Shoal.

## Follow changes

`subscriptions` follows records as they change: first all of them, then each
change. A subscription names its topics, such as repositories, spaces with
their agents, the issues, PRs and CI runs spaces link, the sessions their
agents reported, open threads, pending approval requests and alerts. It
subscribes again after a daemon restart.

A subscription's spaces, their links and their sessions are those its caller
reads. Its threads, approval requests and alerts are those of the spaces the
caller controls.

A subscription can also follow the open issues and PRs of registered
repositories, each with the spaces that link it, the queued launches that
start on it and the spaces it blocks. A record for each repository says when
its items were read, and why the latest read failed, such as a missing
`user_token` for its host. Shoal reads a repository's items every 30 seconds
while anyone follows them, on the hub for every machine joined to it.

`operations` follows work the daemon runs for a request, such as the setup and
post-setup hook of a workspace that `StartWorkspace` creates. It reports the
work's steps and its processes' output lines as they come. Then it reports the
result, or a typed failure such as `setup_failed` or `hook_failed`.

## Follow an agent's session

Use `transcripts::events::follow_session_events` for parsed
[session events](../design/agent-sessions.md). Follow a named session
or the space's current one, which can change tools. Start at the last
page and fetch older pages with `read_session_page` as the user scrolls.

Cache by file identity and record offset. Supply the identity and last
read position in `from` when reconnecting. If the next batch starts
later, fetch the intervening pages. On reset discard the old file's
records. Fetch large tool inputs or results separately with
`read_session_body` so the live stream can continue.

Use `transcripts::follow_session` for raw bytes if you parse the session
yourself.

For raw bytes, supply the offsets and lengths you have in `from`. A
shorter file triggers a reset. A rewrite of equal length can go undetected.
Use `transcripts::read_session_file` to fetch an earlier range.

Both streams resume after a daemon, machine or hub restart. A scoped
caller needs read access and revoking its token ends the stream.
Starting a follow counts as [interaction](sleep.md#interaction) with
the agent. Automatic reconnects do not keep the agent awake.

## Read attached files

`files::read` reads the bytes of a space's [attached file](files.md), by the
space and the file's record ID. An alert's or a post's file record gives both,
the space as its `space`. The read runs on whichever machine of the network
keeps the file's copy, and fails at once while that machine is offline. The
caller reads the space that keeps the file, or a thread the file was posted in.

## Open demos

`demos::open_stream` opens a stream to a running [demo](demos.md) of a space, by
the space and the demo's name, on whichever machine of the network runs it. It
returns the demo. Its connection then carries the demo's bytes both ways until
either side closes it:

- for a `server` or `web` demo, those of one TCP connection to the demo's port;
- for a `simulator` demo, those of one TCP connection to its
  [viewer](demos.md#simulator-viewer), which the first stream starts.

The app serves the stream from a local port, which its web view points at. The
listed demo's `viewer` names the `tool` the app speaks to, and gives its `port`
and `url` once it runs. On a phone, ask serve-sim for H.264 or a smaller frame:
full-resolution MJPEG is slow there.

`demos::open_terminal` opens a terminal demo's stream, an attach to the demo's
place on its machine. That machine shows the place on a terminal it makes, at
the size and `TERM` the app gives, and sends what the terminal shows. The app
sends keys and resizes, and renders the bytes in its own terminal emulator.

Shoal refuses a stream to a simulator demo whose viewer is off, and a scoped
caller's stream to a demo outside its scope. A scoped caller's stream ends once
its token is revoked.

## Settings

`apps::config` reads the app's own settings: its
[`[apps.<name>]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#apps)
table as every layer resolves it. It resolves it for a space, a repository or
the global config alone. A scoped caller
reads the config of its own repository and of the spaces its scope reaches.

## App store

An app keeps what it writes itself, such as its layouts or exports, in the app
store. `apps::write`, `read`, `list` and `delete` act on its entries. Each
entry sits under a key of the app's own, such as `layout/main`, and holds bytes
with a content type. An app stores its settings as `application/json`.

An entry is shared across machines and devices, or one machine or device's
own. Shoal keeps the entries in its state directory, reached only through the
protocol, and never reads their bytes. The
[`[machine.app_store]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#app-store)
limits cap each entry and each app's entries in all.

### Revisions

Each change gives an entry a new revision. A write or deletion names the
revision it replaces, or none for a new entry. Once another change took the
entry past that revision, the daemon refuses the request with
`stale_revision`, which `apps::stale` tells. So two devices never overwrite
each other unseen.

### Watches

`apps::Watch` follows the entries under a key prefix: first all of them, then
each one written or deleted. It reports all of them again after a daemon
restart. A watch of shared entries also starts again with all of them when its
link to the hub breaks off.

### Entries and the hub

After joining a hub, your machine reads shared entries from the hub.
Its previous shared entries stay on disk but remain inaccessible while
joined. Machine-local entries stay accessible. Removing a device removes
its private entries. See [storage and routing](../design/apps.md#entries-and-the-hub).
