# Apps

Choose the boundary by the client's upgrade cycle. The CLI and native
Quay use named `shoal-client` operations and `shoal-protocol` types from
the daemon's release. The [gateway](gateway.md) carries the same frames
to devices. Programs that need an independently versioned contract use
[JSON-RPC](../reference/apps.md#json-rpc). Moving Quay and the gateway
to that API is a proposal pending support for streams and transfers.

## Settings and data

Use layered [settings](../reference/apps.md#settings) for user choices.
Shoal merges TOML tables and leaves validation of their contents to the
app. Use the [app store](../reference/apps.md#app-store) for opaque data.
`shoal-apps` owns entries, quotas and prefix watches. The daemon's
connections handle transport and ongoing access checks.

Stream entry bytes separately so the request fits in a frame. Require
the revision the writer read for replacement and deletion. A shared
revision counter keeps a stale client from overwriting a newer value,
even after deletion and recreation.

### Entries and the hub

Without a [hub](hub.md), the local daemon keeps every entry, so a single
machine needs no hub. Turning the hub on keeps the entries, since the hub is
the same daemon.

A machine that joins a hub keeps its own entries. It sends requests of shared
entries to the hub over its link, on a stream of the link when the answer goes
on, as an entry's bytes or a watch do. The shared entries it held before it
joined stay in its state directory, out of reach while it is a member.

A device's own entries are kept with the devices: on the hub, or on the
local daemon without one. The daemon keys them by the device's ID, which the
request's caller carries, and removes them with the device.

## The public API

`shoal-rpc` serves the public contract through `shoal-client`. Keep the
daemon responsible for authorization. Capture the caller's directory
and environment at startup for current selectors and approved commands.
A request beyond scope fails with `scope_denied`. Approving the whole
long-lived RPC process would grant more than the request asked for.

### Declarations

Each method is its parameters type, which implements `Declaration`: the
method's name, the `shoal-client` operation it calls, whether it reads or
writes, the parameter naming its target, the refusal codes it reports and
the notification it starts. Its doc comment describes the method, and its
`Method::call` delegates to the client operation. `methods::each` lists the
methods once. The catalog, the session's dispatch and the OpenRPC document
all walk that list, so a method's schema and the parameters its handler
reads come from one type.

### Selectors and targets

A method resolves selectors, scope and the space or repository it acts in
through the operations the CLI uses, so the two never diverge. `shoal-client`'s
`named_items` resolves item selectors. `shoal-core`'s `item_targets` decides
where a request about issues, PRs or CI runs acts, from the caller's kind and
where it runs. The CLI learns those from its environment and the public API
from the client's directory and scope. Only the CLI's pickers stay its own.

### The committed contract

The [OpenRPC document](../../crates/shoal-bindings/openrpc.json) is the
input to binding generation and the output of `shoal rpc --schema`.
Commit it with the declarations. During 0.x, raise the minor version of
`shoal_rpc::PROTOCOL` for every contract change, including additions.
Initialization requires an exact string match. An unchanged contract
works across releases.

CI checks that declarations reproduce the document and compares the
reachable schemas, errors and notifications with the merge base.
Descriptions and ordering alone need no bump. If another contract
change lands first, use a version higher than the updated base too.

### Coverage

`shoal_rpc::coverage` says, for each request of `shoal-protocol`'s method
enums, whether the public API covers it:

- `Exposed` names the public methods that send it.
- `Planned` marks a request no method sends yet.
- `Excluded` gives the reason no method will, such as a report that the
  agent hooks send or a transfer between daemons.

One exhaustive match decides each request's coverage, so a new request
fails to compile until its entry says. A test checks that each `Exposed`
entry names declared methods, and another sends each method's request to a
recording daemon to check that its `shoal-client` operation sends a request
whose entry names it.

`shoal run generate` prints how many requests have each coverage, and
`shoal run generate -- --coverage` lists them.

To expose a request, declare its method as [Declarations](#declarations)
describes, change the request's entry to `Exposed` with the method's name,
give the method parameters in the coverage test of `session/tests`, raise
`PROTOCOL` and run `shoal run generate`.

### Bindings

Generate Python and Lua from the committed document during the build.
Reject unknown schema keywords and dangling references so a binding
cannot silently lose information. Keep transport in the runtime.
The [examples](../reference/apps.md#generated-bindings) show how clients
supply one.

#### The Python runtime

Without a runtime that `install` names, `shoal.rpc` sends each call through
its caller's session. The caller is the working directory and Shoal's
variables, such as the scope token, so a change of either starts another
session: the space a call acts on may follow either. A session starts
`shoal rpc` on its first request, sends `shoal/initialize` with `PROTOCOL`
before any other request, and ends the process's input when the program
exits.

When the process ends, the session settles what it carried:

- A write in flight raises `Disconnected`, with the end of the process's
  standard error. It may have run, so the session never sends it again.
- A read in flight goes again on a new process, after initialization.
- The runtime resubscribes, keeps the original local subscription ID and
  marks the first new snapshot `resynced`.

### The Lua library

Build coroutine calls on the same error-first callbacks as asynchronous
calls. Keep framing and initialization in the stream transport and process
lifetime in the host adapter. A host that already owns a session can supply
a transport. Loading modules and parsing selectors must work offline.

### Wire representation

The methods reuse `shoal-protocol`'s types. Where their serialization breaks
the public wire rules, the catalog rewrites their schemas once, and the
session converts each value along its schema:

- An integer with a 64-bit format travels as a decimal string, so Lua and
  JavaScript keep it exact. `UnixTime` stays a number, since Unix seconds lie
  well within the range every client reads exactly. Counts of type `usize`
  and narrower integers stay numbers.
- A null field of an object is left out, and the schema makes it optional.
  Null values of a map stay.
- A value under a union takes the branch whose constant tag it carries.
  Where no tag decides, every branch applies, and the catalog tests check
  that the published schemas describe what the session sends.

A type that differs between what the session reads and what it sends, such
as one with defaulted fields, gets a second definition with the suffix
`Input` for its parameters.

Some reused records still carry enum values in kebab case, such as a
resolution's `false-positive`, and some unions tag their branches by a field
other than `kind`. Parameters the methods declare themselves use snake case.
#5862 tracks the records.

### Sessions

`session::serve` reads framed messages from one client until its input ends.
It answers `shoal/initialize` itself and dispatches other requests on
tasks, at most 16 running at once; the rest wait for a slot. Responses and
notifications share one ordered queue to the output.

- A cancellation drops a request that waits for a slot, and interrupts a
  read in flight. A write runs to its end once dispatched, so a cancellation
  never claims to undo one. A request gets exactly one response.
- A subscription sends nothing until its reply is queued. It sends only while
  it is in the connection's table, under that table's lock, so no update
  follows an unsubscribe's reply.
- When the input ends, the session cancels what it can, waits for the calls
  in flight and ends every subscription. A subscription that a call starts
  after that never runs.

### Guarded interrupts

An editor offers to interrupt an agent while it works on the thread the
editor shows. By the time the user clicks, the agent may have moved on, so
`shoal/agents/interrupt` takes the turn and thread the client saw. The space
counts the turns its agents start, and the coordination records hold the
thread each agent works for. The daemon of the agent's machine reads both,
with the agent's turn state, in one snapshot before it types the interrupt
key, and refuses with `not_found` when any differs. A turn that changes
between that check and the key reaching the agent is a window this design
accepts.
