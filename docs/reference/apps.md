# Apps

This file says how apps built on Shoal use it.

## The library

An app other than the CLI, such as Quay, uses Shoal's protocol through the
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

Send `shoal/initialize` once, before any other request, with the protocol
the bindings speak and their name:

```json
{"jsonrpc": "2.0", "id": 1, "method": "shoal/initialize",
 "params": {"protocol": "0.6", "client": "shoal.lua"}}
```

The result gives the server's `protocol` and the Shoal release as `version`.
The protocol must match exactly. Another value fails with
`protocol_mismatch`, whose details name both, and the connection stays
uninitialized. Initialize again only on a new connection.

The protocol is `major.minor`, a string. Its minor number rises with every
change to a method, parameter, result, error or notification, and stays
through releases that change none.

### Methods

Each method is `shoal/<subject>/<operation>`:

| Method | Does |
| --- | --- |
| `shoal/spaces/list` | List the spaces on this machine the caller reads, or with `question: "control"` controls |
| `shoal/spaces/status` | Inspect a space: links, agents, leases and assignment |
| `shoal/spaces/resolve` | Resolve one [selector](../design/cli.md#selectors), such as `s12/t3` |
| `shoal/spaces/resolve_set` | Resolve a page of what selectors name together, such as `s:-done` |
| `shoal/spaces/resolve_current` | Resolve what the client's directory is in, such as `.` or `pr.` |
| `shoal/agents/list` | List the running agents with their turn state |
| `shoal/agents/interrupt` | Cancel a space's running turn, keeping its agent running |
| `shoal/threads/list` | List a space's threads, or those of the spaces the caller controls |
| `shoal/threads/inbox` | Read the threads that wait for the user |
| `shoal/threads/show` | Read a thread with its posts and edits |
| `shoal/threads/open` | Open a thread, such as a request on code |
| `shoal/threads/post` | Post in a thread, with code, edits, files, choices, a surface or an answer |
| `shoal/threads/resolve` | Resolve a thread |
| `shoal/threads/await_post` | Wait for the other side's next post |
| `shoal/threads/reopen` | Reopen a resolved thread |
| `shoal/threads/forward` | Hand the caller's role in a thread to another space |
| `shoal/threads/invite` | Bring spaces into a thread as participants |
| `shoal/threads/link` | Hear a thread's new posts in a space |
| `shoal/threads/unlink` | Stop hearing them |
| `shoal/threads/switch` | Choose the thread a space's edits are for |
| `shoal/threads/current` | Read the thread a space's edits are for |
| `shoal/threads/add_edits` | Put edits into a thread |
| `shoal/threads/remove_edits` | Take edits out of a thread |
| `shoal/edits/list` | List the edits Shoal attributed in a worktree |
| `shoal/edits/diffs` | Read those edits with their lines |
| `shoal/edits/claim` | Make edits the caller's own |
| `shoal/edits/unclaim` | Make edits someone else's |
| `shoal/approvals/list` | List pending approval requests |
| `shoal/approvals/show` | Read an approval request |
| `shoal/approvals/approve` | Approve a request, editing a proposal's title and body |
| `shoal/approvals/deny` | Deny a request, with a reason or as a duplicate |
| `shoal/approvals/escalate` | Pass a request to the next party above |
| `shoal/approvals/withdraw` | Withdraw a request the caller's space made |
| `shoal/alerts/list` | List alerts, marking those it shows read |
| `shoal/alerts/send` | Send an alert up, to a space or to all, with files |
| `shoal/alerts/clear` | Clear the user's alerts |
| `shoal/alerts/withdraw` | Withdraw an alert before it is read |
| `shoal/subscriptions/subscribe` | Follow records as they change |
| `shoal/subscriptions/unsubscribe` | Stop following them |

The OpenRPC description gives each method's parameters, result and the
`shoal-client` operation it calls.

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
`scope_denied` or `protocol_mismatch`. `error.data.details` carries what a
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

Records are those [Follow changes](#follow-changes) describes. A space's
record gives its running agent's `turn`, as the space counts them, and the
`thread` the agent works for.

### Interrupt

`shoal/agents/interrupt` cancels the turn the space's agent runs. The agent
keeps running and waits for its next prompt. Pass `expected`, with the
`thread` and `turn` values of the space record's `agent`, unchanged, to
interrupt that turn only:
when the agent has moved to another thread or started another turn, the
request fails with `not_found` and leaves the agent running. Stopping the
agent and cancelling a request are separate.
`shoal/subscriptions/unsubscribe` stops one, and no update follows its
reply. After reconnecting, subscribe again for a fresh snapshot.

### Generated bindings

Shoal generates Python and Lua bindings from the OpenRPC description. Each
method is a function at `<subject>.<operation>`. It takes the entity it acts
on first and its other parameters by name, and sends one request through the
request function of the runtime it runs on. These calls send the same request,
`shoal/threads/post` with `{"thread": "s12/t3", "text": "Looks good!"}`:

```python
shoal.rpc.threads.post("s12/t3", text="Looks good!")
```

```lua
api.threads.post("s12/t3", { text = "Looks good!" })
```

Every enumerated value has a name that keeps its wire spelling: in Python a
string enum such as `shoal.rpc.types.ThreadKind.REQUEST`, in Lua a constant
such as `constants.threads.kind.REQUEST`. Failure codes are
`FailureCode.NOT_FOUND` in Python and `constants.errors.NOT_FOUND` in Lua,
and the events a subscription reports `Event.SPACE_CHANGED` and
`constants.events.SPACE_CHANGED`. `PROTOCOL` is the version
`shoal/initialize` names.

In Python, a call returns frozen dataclasses and raises
`shoal.rpc.RpcError`, whose `code` is the failure's code and whose `details`
carry what a client acts on. A 64-bit integer is an `int`. Calls go through
one `shoal rpc` process per working directory and scope, which the package
starts on the first call and ends when the program exits:

```python
from shoal import rpc
from shoal.rpc import threads
from shoal.rpc.types import Topic, UpdateChanged

opened = threads.open(name="Check the retry limit", body="Is 5 enough?", to="s12")
with rpc.follow([Topic.THREADS]) as updates:
    for update in updates:
        if isinstance(update, UpdateChanged) and update.record.record.id == opened.id:
            print(update.record)
            break

waiting = rpc.start(threads.await_post, opened.selector, after=opened.posts[-1].id)
waiting.cancel()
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
of your own passes its request function to `rpc.install`. The function takes
the method, the params as a dict and, for a subscription, the notification's
method with a handler of its params, and the keyword `write`, true for a
method that changes something. It returns the result or raises
`shoal.rpc.ResponseError`.

In Lua, `require("shoal.generated.methods")` returns a function that binds
the methods to a runtime. Its `request(method, params, decode, callback,
notification)` sends the request and passes the error and result through
`decode`, which turns a failure into a table with `code`, `message`,
`details` and `rpc_code`. Given a callback, `request` calls it with what
`decode` returns, `(err, result)`. Without one, it returns `result, err`,
which a method's call returns in turn. A 64-bit integer stays an exact
decimal string.
`require("shoal.generated.selectors").parse("s12/t3")` reads a selector
without a connection.

Shoal ships no Lua runtime yet and installs no Lua files: the generated
modules live in `crates/shoal-core/src/lua/` of the repository, and a host
that loads them from there supplies its own `request`.

## Python

A Python script uses Shoal through the package `shoal`, which runs the CLI
with `--json` and reads what it prints as typed values. It never speaks the
daemon's protocol, so the CLI's rules, scope and approvals apply as they do in
a terminal. A call from an agent acts as that agent, and one from the user's
own terminal as the user.

```python
import shoal

runs = shoal.ci.ls(pr=12)
issues = shoal.issue.ls("flaky", label=["area/cli"], limit=5)
shoal.view("ci2765")
```

The daemon installs the package of its release in `<state>/python/shoal` when
it starts and before each agent launch. An agent's launch puts that directory
last on its `PYTHONPATH`, and so does a shell that loads `shoal shell init`.
Elsewhere, put the directory that `shoal python path` prints on `PYTHONPATH`.
The package runs on Python 3.9 and later.

Each command is a function at its path, and a group that runs on its own, such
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

with closing(shoal.log("s3", follow=True)) as entries:
    for entry in entries:
        if entry.type == "event" and entry.kind == "completed":
            print(entry.name)
            break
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

The package is moving to [`shoal.rpc`](#generated-bindings), which calls
the public API over one session. A command's function goes once a public
method covers what it does:

| Was | Now |
| --- | --- |
| `shoal.thread.list(space=...)` | `shoal.rpc.threads.list(space=...)` |
| `shoal.thread.open(name, body=...)` | `shoal.rpc.threads.open(name=name, body=...)` |
| `shoal.thread.resolve(t, "fixed")` | `shoal.rpc.threads.resolve(t, outcome=Outcome.FIXED)` |
| `shoal.thread.resolve(t, undo=True)` | `shoal.rpc.threads.reopen(t)` |
| `shoal.thread.forward(t, space=s)` | `shoal.rpc.threads.forward(t, to=s)` |
| `shoal.thread.invite(t, s1, s2)` | `shoal.rpc.threads.invite(t, spaces=[s1, s2])` |
| `shoal.thread.switch(t)` | `shoal.rpc.threads.switch(thread=t)` |
| `shoal.thread.switch()` | `shoal.rpc.threads.current()` |
| `shoal.thread.add(t, "12")` | `shoal.rpc.threads.add_edits(t, edits=["12"])` |
| `shoal.thread.remove(t, "12")` | `shoal.rpc.threads.remove_edits(t, edits=["12"])` |
| `shoal.edits()` | `shoal.rpc.edits.list()` |
| `shoal.edits.claim("12", thread=t)` | `shoal.rpc.edits.claim(["12"], thread=t)` |
| `shoal.edits.unclaim("12")` | `shoal.rpc.edits.unclaim(["12"])` |
| `shoal.approvals()` | `shoal.rpc.approvals.list()` |
| `shoal.approvals("ap2")` | `shoal.rpc.approvals.show("ap2")` |
| `shoal.approvals("ap2", approve=True)` | `shoal.rpc.approvals.approve("ap2")` |
| `shoal.approvals("ap2", deny=True, reason=r)` | `shoal.rpc.approvals.deny("ap2", reason=r)` |
| `shoal.approvals("ap2", escalate=True)` | `shoal.rpc.approvals.escalate("ap2")` |
| `shoal.approvals.withdraw("ap2")` | `shoal.rpc.approvals.withdraw("ap2")` |
| `shoal.alert.clear()` | `shoal.rpc.alerts.clear()` |
| `shoal.alert.withdraw(7)` | `shoal.rpc.alerts.withdraw(7)` |
| `shoal.send("Done")` | `shoal.rpc.alerts.send(text="Done")` |
| `shoal.send("Done", space=s)` | `shoal.rpc.alerts.send(text="Done", to=RecipientsSpace(space=s))` |
| `shoal.send("Done", all=True)` | `shoal.rpc.alerts.send(text="Done", to=RecipientsAll())` |
| `shoal.send(t, "Yes", attach=[f])` | `shoal.rpc.threads.post(t, text="Yes", attach=[NewFile(path=f)])` |
| `shoal.send(t, "Pick", choice=[a, b])` | `shoal.rpc.threads.post(t, text="Pick", offer=OfferChoices(choices=[a, b]))` |
| `shoal.send(t, "Yes", wait=True)` | `post`, then `shoal.rpc.threads.await_post(t, after=posted.posts[-1].id)` |

`Outcome`, `NewFile` and the `Recipients` and `Offer` classes come from
`shoal.rpc.types`. An agent's turn-final message, `send(in_chat=True)`,
stays with the CLI, since a script has no turn. Where a function took `pr=` or
`issue=` to name a space, name the space itself, such as `s12`, or `.` for
the one the working directory is in. Read a body file in Python and pass
its text as `body`.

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

`transcripts::events::follow_session_events` follows an agent's session as the
events the daemon parses from its files, a named session or the space's current
one. It follows it on whichever machine of the network the space runs. It
reports:

- the session, with the tool whose format its files are in;
- the events of each of the session's files, from where the follow starts it
  and then as the tool appends records, each batch with the file, the file's
  identity and the range of its records;
- the current session again whenever the space goes on in another, of any
  agent.

Each event names its file and the offset where its record starts. An app keys
what it caches by them. [Agent sessions](../design/agent-sessions.md) describes
the events.

The follow starts each file at its last page, which still grows. An app that
already read part of a file gives, in the start's `from`, the file's identity
and where it read the file to. The follow goes on from there when that lies in
the file's last page, and otherwise from that page. A request carries as many
of these as fit well within a frame, those read furthest; the client passes on
only what it had not read of the others. A batch whose start lies past where
the app read to leaves out the records between, which earlier pages
hold. A batch marked as a reset comes of a file its tool wrote anew, so the
app drops what it holds of the file.

`transcripts::events::read_session_page` reads one page of a file's earlier
events, newest first, by the file's identity and the page's number. Page k
holds the records that start between k × 256 KiB and (k + 1) × 256 KiB. An app
opens a session at its end and reads the pages before the follow's start as
its user scrolls back. A page of a file its tool wrote anew is refused.

A tool call's input and a tool result's output come whole when they are small.
A larger one comes as its first lines and its byte range in the file, or as a
file of the session that holds it. `transcripts::events::read_session_body`
streams such a body on a connection of its own, so that it never holds up the
follow. `agent_sessions::output_text` reads an output's text from its bytes.

`transcripts::follow_session` follows the session's bytes instead, unread, for
an app that parses them itself or a tool that debugs the parser. It reports
the bytes of each file, each with its path in the tool's session directory, its
offset and the file's length, from where its `FollowStart` says:

- An app that already holds part of a file gives, in `from`, the offset it
  read the file to and the file's length then. The follow sends the file from
  that offset. These offsets hold for the session the follow names, or else
  for the space's current one.
- A request carries as many offsets as fit in a frame, those read furthest.
  The follow starts each other file as if `from` left it out, and passes on
  only the bytes past the offset the app gave.
- With `tail`, the follow starts each other file at its last `tail` bytes,
  from the first line start among them. When they hold none, it starts at the
  start of the line they lie in.
- Otherwise, the follow sends the file from offset 0.

When the tool writes a file anew, the byte follow sends it again marked as a
reset. It tells that only by the file's getting shorter, never by its content.
`transcripts::read_session_file` reads an earlier range of a file's bytes, as
many as fit in a frame.

A daemon restart does not end a follow, nor does a restart of the space's
machine or the hub, which the daemon reports as `machine_unreachable`. The
follow then follows again from where it read each file to. A follow and a read
under a scope token need a token whose space reads the space, as its
[`read_any_space`](modes.md#permitted-actions) permission allows, and a follow
ends once its token is revoked.

Following an agent's session and messaging it count as your
[interaction](sleep.md#interaction) with the agent. An agent you watch and talk to from an
app stays awake as one in your terminal does. A follow that follows again on
its own is no interaction.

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

An entry is either shared across your machines and devices, or one device's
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

Without a [hub](network.md), the daemon keeps every entry itself. Once it becomes
the hub, the same entries are the hub's.

A machine that joined a hub keeps its own entries, and reaches the shared ones
on the hub through its daemon. That daemon sends the hub the requests and
writes of shared entries and relays its answers, an entry's bytes on a byte
stream of its link. The shared entries a machine held before it joined stay in
its state directory, out of reach while it is a member.
