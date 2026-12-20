# Demos

This file covers `shoal-demos`: demos and how what they show reaches the user.
The [demos reference](../reference/demos.md) says what the `demo` commands do.

Demos let the user try a change where the agent's windows are out of sight,
usually over SSH. A demo is a named command that the repository configures or
an agent gives. A workspace runs several demos.

## The wrapper

A demo runs in a wrapper, an ordinary tracked command that records the demo
with its execution. Stopping, removal and recovery therefore handle a demo
through that execution, as they handle any other.

The wrapper runs the command again when it exits. It waits longer after each
quick exit, so a failing command keeps its error on screen.

## Where a demo runs

The user opens and reads a demo, and the agent reads and types into it. A demo
therefore needs a terminal. The wrapper runs where queued agents start,
through the [terminal hosts](terminals.md). A start that no host takes fails,
since a demo without a terminal is of no use.

The daemon places the wrapper through a detached worker, as the agent queue's
start worker does, since terminal launch logic stays in the CLI's worker code.
The worker carries the variables of the terminal that asked, so a demo opens
beside it. A start from no terminal, such as an app's, opens where a queued
agent from no terminal does.

A demo's session closes once the demo's end is verified. That includes a
disconnected wrapper the daemon stops. Shoal closes it only while the host
still verifies that the demo's launch owns it, so a close never ends a session
that another launch took over.

The request to close commits with the deletion of the demo's execution. A
failed close thus stays recorded, and Shoal retries it, even while the
workspace remains.

## Starting a demo

One request starts a demo, so a client such as an app starts and replaces
demos as the CLI does. The daemon decides everything the start needs: which
demo to run from the space's config and the request's options, replacing the
running demo of its name, its preset's ports and simulator, and the alert that
tells an agent's coordinator. A port or simulator that needs approval answers
the request as an acquisition does.

A start is a record the daemon keeps by the launch ID its client picks, in
one of these states:

- `placing`: its worker places its demo, and its wrapper has yet to run the
  command.
- `running`: its demo ran its command.
- `failed`: it failed, as its error says.

The request chooses the demo, then stops the running demo of its name and
waits for it to end, since that demo releases what it leased, such as the
workspace's simulator, only as it ends. It then reserves what its preset
needs and records the start. Nothing is recorded before then, so a request
sent again repeats those steps safely. A demo that took the name meanwhile
may hold what the request reserved, so the request replaces it and reserves
again instead of recording its start. A driver in the daemon moves each start
on, as the agent queue's dispatcher moves its entries. The driver applies a
transition decided from the start and its own demo in one transaction. It
then starts that transition's effect: the worker that places the demo, or
the alert to an agent's coordinator. Each event from elsewhere is a
transition of the start too: the worker's failure, a wrapper that ends before
its command runs, with what its place showed, and the forgetting of an
execution in recovery.

The driver checks only the starts that need it. It
[watches](daemon.md#announced-changes) every start, and each demo whose
launch has a kept start, by that start's launch. Each pass checks the launches
that changed since the last pass, together with the starts whose deadline
came: a timeout while the start places, or the end of the hour a start that
ran or failed stays. It keeps each waiting start's deadline between passes and
sleeps until the earliest. Its first pass after a restart, and the pass after
lost changes, check every start. A pass the store refuses keeps its starts for
the next pass, which retries after a delay.

The request then waits for its start to run or fail, without a timer, and
answers its demo or its error. It wakes only for changes to its own start,
and waits for a replaced demo only on the demos of that name in its
workspace. Nothing of the start lives in the request. A request sent again
after a daemon restart finds its start by its launch, and a hangup ends only
the wait. A start that ran or failed stays for an hour for
such a request. One generous limit fails a start whose replaced demo never
ends or whose wrapper never records its demo. A start whose demo is recorded
ends with that demo instead: the demo runs, or its execution ends first and
fails the start. A demo thus never runs once its start failed, even behind a
slow setup.

A start in `placing` claims its demo's name. A later start of
that name takes over, failing the earlier one, as starting a demo replaces
the one that runs. A wrapper records its demo only while its own start
places it and no other start claims the name, so a worker whose start ended
never runs while that start is kept. A stop of the demo, or of every demo,
therefore fails a start whose wrapper has not recorded its demo yet, which
would otherwise run after the stop.

A start holds the daemon's operation guard while it stops, reserves, or
records a transition and starts its effect, so an update never quiesces
between the two. It waits for its demo without the guard.

A start that waits for a busy simulator asks for it again each second. That
keeps its place in the simulators' queue, which drops a waiter that stops
asking.

### The spec

`crates/shoal-demos/specs/starts.qnt` models the starts of one demo name in
one workspace: each start's request, its worker and its demo's wrapper,
through stops, a removal, the end of the agent that leased the simulator, and
daemon restarts. Its invariants say that at most one demo of a name is
recorded and runs its command, that at most one start claims the name, that
a stopped demo never runs again, that a failed start never runs its demo,
and that a demo runs only while it holds its preset's simulator lease. It
assumes that a worker places its wrapper within the hour that a start
which ran or failed stays.

## How a demo reaches the user

Shoal knows how a demo reaches the user only through its preset. A preset
reserves ports or leases a simulator, and says how to open the demo. The
repository's `open` command replaces the preset's way on the demo's own
machine.

A serving demo prints where it listens in its own place before each run. A
terminal host that forwards a `localhost` link from another device, such as a
Rex app, then opens it there. Opening it from a plain SSH session names the
`ssh -L` forward.

An agent runs its own workspace's demos without approval, as
[its own space](permissions.md#its-own-space) allows. The agent can already
run the command, and a demo only keeps it running and tells the user.

## Reading a screen and typing

The [hub](hub.md#requests-across-machines) routes a screen request and a key
request to the workspace's machine. Its daemon looks up the demo by workspace
and name, and the recorded launch's terminal host reads the screen or types
the keys there. The caller needs no local session or terminal, and a session
of the same name on the caller's machine receives nothing.

A screen read needs read access to the workspace and returns the requested
last lines. Typing needs control of the workspace. A command that an update
interrupts after the daemon typed its keys does not run again on its own,
since the demo would receive the keys twice.

## Streams to a demo

Shoal carries a demo's bytes to a device or another joined machine. It renders
nothing and parses no demo's protocol.

One request opens a stream to a demo. The request names a space and a demo,
never a raw port or device, so a client reaches only what a demo exposes. The
[hub](hub.md) routes it to the space's machine as any other request. The user
and devices open any demo, and an agent the demos in its scope, without
approval, as they type into one.

The demo's kind decides what the stream carries.

### Server and web demos

A `server` or `web` demo's stream is one TCP connection. The demo's machine
opens it to the demo's reserved port on loopback, `127.0.0.1` else `::1`, and
relays it both ways. Shoal never reads HTTP, so WebSockets and hot reload
work.

An app listens on a local port for the stream and points its web view there.
The demo listing still shows the demo's own URL. `shoal-client` forwards a demo
another machine runs, for an app or for `shoal demo open` on the command line. It
listens on the demo's own port when that is free here, and relays each
connection through its own stream. The caller owns the forward: it ends when
the caller stops serving it.

### Simulator demos

A `simulator` demo's stream carries the port of a viewer of its device, as a
`web` demo's does. The viewer is an external tool, serve-sim unless the demo
names another. Shoal starts it and relays its bytes without parsing its
protocol, so a change to the protocol changes only the UI that speaks it.
serve-sim's HTTP mode suits the hub's TCP streams, where WebRTC needs UDP.

The daemon starts the viewer on the demo's first open from elsewhere, so a
demo nobody opens runs none. The viewer carries the marker of the demo's
execution, so stopping, removal and recovery stop it with the demo's other
processes. It outlives the command's runs and the daemon's restarts, which find
it by the process recorded with the demo.

Shoal installs no viewer. A missing one leaves the demo running and fails the
open. Agents drive the device with serve-sim's or AXe's own commands, which
Shoal does not wrap.

### Terminal demos

A terminal demo's stream is an attach to another machine's session, pointed at
the demo's place. The demo's machine runs a worker on a terminal it makes at
the viewer's size. The worker shows the place through the host callback that
shows a session there. It carries the same frames as any attach: the screen
one way, keys and resizes the other. The host's own detach key thus detaches,
and a device renders the bytes in its own terminal emulator.

### Agents on another machine

Shoal does not support an agent on one machine building and running a demo on
another. That needs leases across machines.

## Following demos

The [journal](daemon.md) records a demo's start at its command's first run, and
its stop when its record goes with the execution. Clients that show demos thus
follow them without polling. Restarts between runs are no changes.

The listing carries each demo's kind and a web demo's URL. The daemon derives
the URL as opening does, so clients neither infer the kind from the preset nor
rebuild the URL.

## The crate's boundary

The `Demos` service starts demos and drives their starts, records each with
its execution, lists demos, stops them and runs a demo's command again. It starts, reuses and retires the viewers
of simulator demos. Its locks keep a viewer's spawn and its demo's stop from
overlapping.

The crate's interface reaches the spaces demos run in and their settings, the
executions that run them and stop their processes, the ports and simulators
they lease, the coordinators a start tells, and the terminal hosts that place
demos and show their screens. Relaying a
client's stream to a running demo stays with the daemon's connections.
