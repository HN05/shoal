# Apps

This file covers `shoal-apps`, how apps built on Shoal connect to it and keep
their data in it, and `shoal-rpc`, the public API programs call it through.
The [apps reference](../reference/apps.md) says what an app can request.

## Callers

An app is the user unless it gives a scope token. With one, it is the agent of
the token's workspace, under the scope checks and approvals of that agent's
`shoal` commands. Only the `shoal` command reads a scope token from its
environment. An app passes its token itself, so it acts as an agent only when
it chooses to.

## Settings

The user edits an app's settings as its `[apps.<name>]` table, in any config
layer. Shoal checks only that the table is TOML. It layers the tables as it
layers its own options and hands the result to the app. An app thus gains a
setting without a change to Shoal. The
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#apps)
says how the layers merge.

## The app store

Apps keep their data in Shoal without Shoal knowing them. Every daemon keeps an
app store: entries per app, each holding bytes with a content type under a
path-like key. An entry is shared across the user's machines and devices, or
one machine's or [device](devices.md)'s own. The daemon keeps the entries in its state directory, reached
only through the protocol, and never reads their bytes. The
[`[machine.app_store]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#app-store)
limits cap each entry and each app's entries.

A request fits in one frame, but an entry need not. An entry's bytes therefore
follow its write as frames of their own.

### Revisions

Every change takes its revision from one counter. A write or deletion names the
revision it replaces. The daemon refuses it once another change took the entry
past that revision. Devices thus never overwrite each other unseen.

### Watches

A watch follows the entries under a key prefix. It compares them again after
each change of the entries its daemon keeps.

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

## The crate's boundary

The `Apps` service resolves an app's `[apps.<name>]` table over the config
layers the crate's interface reads. It keeps the app store's entries, and
writes each only from the revision its writer read. It takes a write's bytes
after its request, answers a hub member's requests and wakes the watches of its
app's entries.

The daemon's connections keep the socket and the hub link, the scope checks of
a running watch, and sending this machine's writes of shared entries to its
hub.

## The public API

The public API is the interface for programs outside Shoal's Rust code, such
as editor plugins and the bindings generated from its description. It is a
set of JSON-RPC methods that `shoal-rpc` declares and serves through
`shoal-client`. The [reference](../reference/apps.md#json-rpc) says how a
client uses it.

### Boundary

`shoal-client` stays the internal Rust client: it speaks the daemon's
protocol and refuses a daemon of another release. The public API sits on top
of it and versions its contract apart from both the release and the daemon's
protocol. A release that leaves the contract as it was keeps every public
client working.

Quay still uses `shoal-client`, and the gateway still relays daemon frames to
remote apps; both keep their release requirement. Moving them onto the public
API is a proposal for once it covers their needs, such as terminal streams
and file transfers.

### Versioning

`shoal_rpc::PROTOCOL` holds the contract's version as `major.minor` in a
string, so that `0.10` stays apart from `0.1`. A client names it in
`shoal/initialize`, and the session refuses any other value. During 0.x, the
minor number rises with every change to the contract: a method, a parameter,
a result, an error or a notification, added, removed or changed. CI checks
this against the [committed contract](#the-committed-contract). Internal
changes and fixes that keep the contract leave it as it is. Only the current
contract exists: no aliases, version ranges or negotiation. Distinguishing
compatible additions from breaking changes is a proposal for 1.0.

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

The repository commits the OpenRPC document as
`crates/shoal-bindings/openrpc.json`, and `shoal rpc --schema` prints the same
bytes. The document names no release, so a release that keeps the contract
leaves the file as it was.

`shoal run generate` runs `shoal-generate`, which writes the document from the
declarations once the [bindings](#bindings) render from it. The repository
commits no bindings: shoal-core's build script renders them from the
committed document, and the binary embeds them. Two branches that change the
contract thus conflict only in the document. A PR's diff shows no change to
the bindings, and editors and Python tools find the generated modules only
in what a build installs. CI checks the document:

- A test of `shoal-rpc` fails when the committed document is not the text of
  the declarations, and names the regeneration command.
- The `scripts` job runs `scripts/check_rpc_contract.py`, which compares the
  PR's document with its merge base's. The contract is every method with the
  parameters, results, errors and notifications it reaches, without
  descriptions, the `shoal-client` operation each calls, or the order of
  lists. A change to it needs a higher `PROTOCOL` than both the merge base
  and the base branch name: during 0.x, a higher minor number. A PR that
  only falls behind a base that changed the contract passes.

Each release attaches the document its tag commits as `openrpc.json`.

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

When shoal-core builds, `shoal-bindings` renders the Python and Lua bindings
from the committed `openrpc.json` alone: the standard method and schema fields and the
`x-shoal-*` extensions. It refuses a dangling reference or a schema keyword
it does not read, naming the method, param or schema and field. It reads
the document into one model of records, string enums and unions, and each
language's module renders that model by its own naming rules.

The bindings are the declarative layer. Each method is a function that
turns idiomatic arguments into the method's name and named params, calls
the one request function its runtime supplies, and decodes the result or
the failure. The required parameter that `x-shoal-target` names comes first
and by position; the others go by name. A method that starts notifications
also takes their handler, which receives each notification decoded.
Transports, `shoal/initialize`, cancellation, reconnection and sharing
subscriptions belong to the runtimes, such as the
[Lua library](#the-lua-library). Each generated Python call marks a
method that `x-shoal-effect` declares a write, so the runtime never sends one
twice.

The model follows the [wire representation](#wire-representation):

- An object with alternatives, from `oneOf`, `anyOf` or a flattened union,
  becomes a union of one record per alternative. A record takes the name of
  its tag's value, else of a required field the other alternatives lack.
- A union whose records share a field of distinct constant values is
  tagged by it. Decoding picks the record by that tag, and an enum of the
  tags, such as `EntityKind`, names them.
- A 64-bit integer is an `int` in Python and an exact decimal string in Lua.
- An absent field stays absent: Python reads it as `None` and sends none.

Every enumerated value gets a name that keeps its wire spelling: each
enum's values, each union's tags, the failure codes that the failure's
`code` lists, and the events. The events combine each update variant of a
notification with the kinds of record it carries or names by a key, such as
`space.changed`, or are the variant alone, such as `ended`. Two values that
take one name in the same namespace fail the generation.

The daemon installs Python's package `shoal.rpc` inside the package `shoal`.
Its types are frozen dataclasses and string enums, its type hints run on
Python 3.9, and a runtime passes its request function to `shoal.rpc.install`.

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
- A read in flight goes again on a new process, after a new
  `shoal/initialize`.
- Each subscription subscribes again under the ID it first reported. Its
  first snapshot is marked `resynced`.

A new release that changes the contract fails the new `shoal/initialize`
with `protocol_mismatch`, which names both protocols.

`start` sends a call without waiting for it and returns a `Call`. `cancel`
sends `$/cancelRequest` once the request went out, and drops a request that
has not. The call completes once, with Shoal's reply: its outcome, or -32800
once Shoal confirms the cancellation. `follow` returns an iterator of a
subscription's updates, and its `close` unsubscribes. An `ended` update
raises the failure it carries. Notification handlers run in order on one
thread per session, so a handler may send requests. Each listener gets a
subscription of its own: sharing one would deny a late listener its
snapshot.

shoal-core's build script renders Lua's generated modules into the
library's `shoal/generated/`. `types.lua` holds Lua language server
annotations, `constants.lua` the protocol, the failure codes, the events and
each enum under the subject that uses it, such as `threads.kind`, and
`methods.lua` a function that binds every method to a runtime.

`selectors.lua` holds the rules of single-entity selectors, which
`shoal-bindings` reads from `shoal-selectors`: each kind's prefix and
owner, the kinds a post or review belongs to, which kinds may leave out
their owner, and the largest number of each part. Its parser checks syntax
only and keeps numbers as exact strings. Sets and filters, such as
`s12/t:open`, stay on the server, through `shoal/spaces/resolve_set`.

The tests drive both languages, as shoal-core installs them, through a
minimal test transport against an isolated session, and check that both send `shoal/threads/post` with the
same params for the same call. The Lua tests run under `mlua` with a
vendored Lua 5.1, and compare the selector parser with the Rust one.

### The Lua library

The Lua library is the runtime of the Lua bindings. Its modules sit in
`crates/shoal-core/src/lua/shoal/`, in pure Lua that Lua 5.1 and LuaJIT load
without a host. The [reference](../reference/apps.md#lua)
says how to use it.

- `client` binds the generated methods to one transport. It implements each
  request once, with an error-first callback. `async` builds coroutines on
  those callbacks: a call without a callback yields to its task, which
  resumes with the result or raises the failure. Callbacks reach the host's
  event loop through its `schedule`, and what they raise reaches the
  client's error handler.
- A transport sends requests and subscriptions. `stream` is one over a byte
  stream the host's adapter keeps, such as the pipes of a `shoal rpc`
  child: it frames messages, initializes each connection first, cancels with
  `$/cancelRequest` and subscribes again after a reconnect. Process I/O and
  lifecycle stay in the adapter, and a host with a session of its own, such
  as Neovim's LSP client, supplies a transport over it.
- `subscriptions` shares one transport subscription among a client's
  listeners of the same topics. It keeps the records by the key each one
  carries on the wire, so a late listener starts from them. `events` builds
  `shoal.on` on those listeners and compares a snapshot after a reconnect
  with them, so a handler hears only what differs.
- `host` holds what the application supplies: the default transport,
  scheduling, reporting, the UI hooks that `actions` call, and its own
  options and modules. Without a host, every capability is absent and a call
  fails with `unsupported`.
- `init` delegates each module function to the default client at call
  time. A keymap that holds `shoal.spaces.pick` thus follows a later
  `shoal.setup` that replaces the client.

The binary embeds the library. `shoal lua path` writes its release's files
below `<state>/lua/<release>/lua/` and prints that runtime directory. Unlike
the Python package, which the daemon writes, the release that answers is the
one the host ran, so an upgrade or a downgrade never mixes files of two
releases. An installation rewrites a changed file, removes a Lua module
its release lacks, and removes the runtime directories of other releases;
a host that runs another release keeps the modules it loaded.

The tests install the library as `shoal lua path` does and run it under a
vendored Lua 5.1 against a fake transport in `shoal-core`, and `shoal-bindings` drives it over the stream
transport against an isolated `shoal rpc` session.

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

`shoal rpc` reads its working directory and its environment, without
secrets, once at startup. A space parameter of `.`, `..` or `s.` resolves
from that directory before the request names the space, as the CLI resolves
it. An approval the client gives runs the approved command with that
environment, as one from the CLI runs with the terminal's. It also notes whether
the client acts in a space of its own, as a scoped process or its chat's
agent does: such a client's alerts go up and list its space's alerts by
default, as the CLI's do.

`shoal rpc` runs without the CLI's supervision. A request that would reach
spaces outside the caller's scope therefore fails with `scope_denied` and the
spaces it asked for, rather than requesting an approval of the `shoal rpc`
command line.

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

### Later extensions

These are proposals that follow their providers: per-topic space selection
once #4617 lands, changing an open subscription's selection, and following a
live selector path such as `s12/t:open` once #5649, #5650 and #5651 land.
