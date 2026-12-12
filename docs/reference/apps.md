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
