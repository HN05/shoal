# Demos

A [demo](../reference/demos.md) gives the user a way to try a change
even when the agent's terminal is on another machine. The unit of
ownership is a named demo in a workspace. The command inside can exit
and restart many times during one demo.

## Starting a demo

`shoal-demos` resolves configuration and overrides, replaces the previous
demo, acquires resources and tells the coordinator. Keeping these decisions
in one daemon operation gives apps and the CLI the same approval and
replacement rules.

1. Wait for the old execution to end before reserving resources. It may
   still own the simulator. Renew a queued simulator request while waiting
   so it keeps its place. If another demo took the name meanwhile, repeat
   replacement and reservation.
2. Record the placing start under the client's launch ID. It claims the
   name. Replacement or stop must also fail an outstanding start, or a
   late worker could resurrect a stopped demo.
3. Commit each transition before starting its effect. Hold the operation
   guard across the commit and dispatch so an update cannot separate them.
   Release it during waits. A detached worker uses the caller's
   [terminal environment](terminals.md#queued-starts) to open a place.
4. Only the wrapper for the current claim can register the demo with its
   tracked execution. Report success when the command first runs. If the
   wrapper ends first, report failure with the screen output. Limit the
   wait for placement, but let a registered execution finish setup even
   when setup is slow.

A disconnect ends the client's wait. Retrying with the same launch ID
finds the recorded start, including after a daemon restart. Keep completed
outcomes for an hour. The driver rescans all starts after restart or lost
change notifications so no pending work depends on a particular connection.

### The spec

`crates/shoal-demos/specs/starts.qnt` models the starts of one demo name in
one workspace: each start's request, its worker and its demo's wrapper,
through stops, a completion's stops due across restarts, a removal, the end
of the agent that leased the simulator, and daemon restarts. Its invariants
say that at most one demo of a name is recorded and runs its command, that at
most one start claims the name, that a stopped demo never runs again, that a
failed start never runs its demo, that a demo runs only while it holds its
preset's simulator lease, and that a due stop names only a recorded demo. It
assumes that a worker places its wrapper within the hour that a start which
ran or failed stays.

## Stopping for completion

`shoal done` records the stops of the workspace's demos in the completion's
transaction, so a crash after the commit neither loses them nor lets them
reach a demo that started later. Each stop names one demo's execution. The
same transaction fails each start still placing without a registered demo,
as `shoal demo stop` does.

After the commit, each stop takes the path of `shoal demo stop`: it asks a
connected wrapper to stop and stops an away one only once its processes'
identity is proven. A stop ends in its own write once it has run, whatever
its outcome, and the daemon's start runs the stops that had not ended. A
demo whose execution ended takes its stop with it, so a restart never
rediscovers what to stop and spares a later demo of the same name. A stop
that ran but whose end a crash lost runs again, which a stopping or ended
demo tolerates. A failed stop fails `done`, or after a restart reaches the
daemon log, and is not retried.

## Running and closing

The wrapper backs off after quick exits so the user can read errors.
Publish the first run and final removal to subscribers. Restarting the
inner command leaves the demo and its leases in place.

Verify that the execution ended even after a disconnect. Commit the
request to close its terminal with deletion of the execution. Retry a
failed close at startup and cleanup, checking the launch still owns the
place each time. Another launch may have taken it over.

## Reaching a demo

Route by workspace and demo name through the hub. Resolve the place or
reserved port on the workspace's machine. Accepting arbitrary ports or
device IDs would let callers reach unrelated services. Reading a screen
requires read access. Opening and typing require control. Never replay
a key request after an interrupted reply because the keys may have arrived.

The daemon's connections relay streams. The demo service chooses the
endpoint and owns any viewer.

- **Server and web** use one bidirectional stream per loopback connection.
  Forward bytes unchanged so WebSockets work. The client owns the local
  listener and its lifetime.
- **Simulator** uses the same transport for a viewer started on demand.
  Serialize viewer startup with demo stop and mark the viewer with the
  execution so recovery can find it. A missing viewer fails only the open.
- **Terminal** uses remote attach. The host shows the recorded place on
  a terminal sized for the viewer. Keys and resizes travel back to the
  host, so its detach key still works.
