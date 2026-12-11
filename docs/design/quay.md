# Quay

This file covers Quay, Shoal's graphical and terminal client: its
architecture, its screens, the toolkit of each platform, its cache and its
crates.

## Architecture

### Quay is only a client

Shoal is Quay's only backend. When Quay needs something of Shoal, it goes
into Shoal's protocol or `shoal-client`, never into a service of Quay's own.

- On a machine that runs Shoal, a client connects to the local daemon's
  socket as the user.
- The iOS and iPadOS apps run no daemon. They reach Shoal through a gateway.
- A browser reaches Shoal through `quay serve`, a gateway that relays its
  protocol traffic to the local daemon as the user.

### One core, thin shells

One Rust core serves every client. It holds an Elm-style model, the
messages that change it, and `update`, which applies a message. `update`
does no I/O: it returns effects as values, and a runtime or the shell runs
them and reports each result as a message. The core has no UI and no async
runtime, and it builds for `wasm32-unknown-unknown`.

For each screen, the core computes a view model: what to show, already
sorted, filtered, grouped and formatted, with the actions available. An
action carries the message that does it. A shell only lays the view model
out in its platform's conventions and sends messages back. Four shells stay
cheap because none of them decides anything.

The core splits its effects by who runs them. Daemon effects, such as a
subscription or a write, go to a runtime. Shell effects, such as opening a
URL or a terminal, go to the platform. The native runtime runs daemon
effects with tokio and `shoal-client`. The web client will run them over
the gateway.

## Screens

### The baseline

Current upstream [T3 Code](https://github.com/pingdotgg/t3code)'s UI is the
layout every shell starts from, without the parts the old Quay's web app
removed as unneeded. It is a reference for components and navigation; Quay
uses its layout, never its name, wordmark or logos. Code ported from it keeps
its MIT notice.

On a wide screen, Quay has three columns:

- the sidebar, of projects and their threads, each with its status;
- the thread: its timeline, the plan card, the requests that wait for the
  user, and the composer, under the branch and environment toolbar;
- the right panel, with the diff, files, previews and PRs.

A terminal drawer opens below the thread. A command palette and settings
open over everything.

### Shoal's terms

| T3 Code | Shoal |
|---|---|
| Project | A registered repository; the spaces of no repository form one more group |
| Thread | A space with its agent's session |
| Environment mode | Whether a new space gets a worktree: naming a branch gives it one, as `shoal start` does |
| Branch | The branch of the space's worktree, and the workspace it builds on |
| Thread status | What most needs the user, else what the agent does |
| Timeline | The posts of the space's threads and the user's messages to its agent |
| Work log | The agent's tool calls, from its session |
| Plan card | The steps the agent reports with `shoal progress` |
| Pending approval | A Shoal approval request the user decides |
| User input request | A Shoal thread that waits for the user |
| Diff | The workspace's diff against its fork point |
| Files | The files attached to the space |
| Preview | The space's running server, web and simulator demos |
| PR panel | The PRs the space links, with their checks |
| Terminal drawer | The agent's terminal, attached as `shoal attach` does, and the space's terminal demos |

Quay treats every space alike, whether it has a worktree or not. A view
offers what a space has, such as a diff for a space with a worktree, rather
than asking its kind. The sidebar lists workspaces and chats together,
nests each space below its parent, and orders siblings by their latest
activity. A filter lists matching threads flat. A setting hides done
threads; the selected thread always shows. An issue proposal outlives the
space that made it, so the screen lists the requests the user decides whose
space is gone apart from any thread. It also lists Shoal's unread alerts to
the user, such as why a push the user approved failed.

A thread's status is the first that holds of: a pending approval the user
decides, a thread or agent waiting for the user, failure, a blocker, work
under way, a queued agent, completion, a ready-for-review mark, a stopped
agent. Otherwise it is idle.

The timeline and work log will take the agent's session events from the
daemon's event follow, which the core does not read yet.

Each project lists its repository's open issues and PRs, each beside the
space that works it, a queued start of it and what blocks it, to start work
from. Quay subscribes to a repository's open items while the list shows, and
never reads the forge itself, as [open items](links.md#open-items) explains.

A demo on another machine names that machine's ports, so its preview opens
through a forward to this one, which [demos.md](demos.md) describes. The
native runtime starts the forward when the user opens the preview, never for
every listed demo: each forward holds a port, and a simulator demo's starts
its viewer. The core keeps one forward per demo of a space and shows where it
serves on the row; opening the preview again reuses it. A web demo, or a
simulator demo's viewer, then opens as a page. A server demo's row shows its
address here, which no browser opens. A listing of the
space without the demo stops its forward, and so does the runtime's end. The
web client cannot listen on a port, so its previews of other machines' demos
have no link.

## Toolkits

| Client | Toolkit | Terminal |
|---|---|---|
| macOS, iOS, iPadOS | SwiftUI, through UniFFI bindings to the core | Ghostty (GhosttyKit or libghostty) |
| Linux desktop | iced with libcosmic | libghostty-vt in an iced widget |
| Terminal | ratatui | none: it runs in the user's terminal |
| Web | Leptos, over the core compiled to wasm32 | ghostty-web |

- **Native behaviour.** Each platform gets its native toolkit. SwiftUI
  follows Apple's conventions on the Mac, iPhone and iPad, and iced with
  libcosmic follows COSMIC's on Linux. A shared web UI would behave the same
  everywhere and native nowhere.
- **Thin shells.** The view models keep four shells cheap.
- **Ghostty everywhere.** One terminal engine runs on every platform.
- **The web client** serves any browser through `quay serve`. It has the
  lowest priority.

## Cache

### The UI never waits on the network

Every client renders from its in-memory model. Input reaches the screen
within one frame.

A write shows in the model at once, as pending: a message in the timeline, a
decision on its request, a new name, a new thread in the sidebar. It is
confirmed once the daemon accepts it and a subscription brings its change,
such as the user's post in the thread or the space a start created. Neither
confirms alone: a change can arrive before the daemon refuses the write.

The daemon's acceptance alone confirms a write whose change a later one can
hide from every subscription:

- a message to an agent, whose alert the agent can read before any
  subscription reports it;
- a rename, which another client can follow with its own before any update
  shows it;
- a decision whose approved work the daemon started, such as a push, whose
  request stays pending while the work runs and again if it fails.

A later rename of a space replaces a pending one.

When the daemon refuses a write, it rolls back with the daemon's reason.
What the user typed returns to where it came from, ahead of anything typed
there since; a refused start returns to its repository's draft. Text whose
place goes, before or after the refusal, such as an answer to a thread
another client resolved, moves to a notice. On a
healthy link, a confirmation arrives within a few hundred milliseconds.

### Replicas

One replica per machine lives in the daemon. The hub and every daemon
replicate every machine's records, and subscriptions serve them from the
replica. Every local client and the CLI read that one copy. The replica never
routes a request, and writes never touch it.

A client keeps the records its subscriptions report, by their keys, with the
source each came through. When a source cannot be reached, its records stay
and show as stale, with the time they were last current. Its next snapshot
replaces them.

A client without a daemon, such as the iOS app or a browser, keeps its own
replica in a store behind the core's storage trait: SQLite on iOS and iPadOS,
IndexedDB in the browser. Each change reaches the store as one batch, which
it writes whole. The store's futures need no runtime of their own, so either
runtime drives them. The core has an in-memory store; the others come with
their clients.

Session bytes, diffs, attached files and logs from other machines are cached
by keys that never go stale. Sessions load from their end and from offsets.

## Crates

Quay's crates depend only on `shoal-client`, `shoal-protocol`, `shoal-ids`,
the session parser and each other, as an outside app would.
`scripts/crate_dependencies.toml` enforces this. What Quay needs of Shoal
goes into those crates: the protocol, for example, re-exports the forge
types its records carry.

- **The core** (`quay-core`) holds the model, messages, `update`, the view
  models, the pending writes and the storage trait. It reads the protocol's
  types and never connects. CI builds it for wasm32.
- **The native runtime** (`quay-native`) runs the core's daemon effects
  against the local daemon, and drives a client's loop. The terminal client,
  the Linux app and the UniFFI layer of the Apple apps use it.
- **The session parser** (`agent-sessions`) turns agent session bytes into
  events, which the daemon runs and whose event types the protocol carries.
  It is pure, incremental and builds for wasm32. It depends on no Quay
  crate.
- **The gateway** knows nothing of Quay. It handles sign-in through
  Forgejo's OpenID Connect with an account allowlist, sessions and static
  files.
- **One `quay` binary** runs the terminal client by default, and the gateway
  as `quay serve`. Release builds embed the web bundle behind a cargo
  feature. The Apple and Linux apps ship as app bundles. `quay` ships with
  Shoal's version and tag, as its own Homebrew formula in the same tap.

The gateway, the binary and the clients are decided and not yet built.
