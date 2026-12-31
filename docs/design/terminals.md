# Terminal hosts

Commands describe the work to launch. `shoal-terminal` decides where it
runs. A *place* is the pane, block or session that holds the work. See
[Terminal hosts](../reference/terminals.md) for setup and
[Agents](../reference/agents.md#where-an-agent-runs) for launch options.

## Adding a host

Implement the relevant [host capabilities](../../crates/shoal-terminal/src/host.rs).
Keep the boundary the same for agents and demos.

| Shared code decides | Host callbacks supply |
|---|---|
| Which enabled host serves a terminal | How to recognize its environment and server |
| Focus, split, group fallback and whether to run in place | How to open, show or attach, and which failures allow retry |
| Label text and whether a rename is safe | How to read and apply a label |
| Who owns a place and when to close it | Its identity, state, what else a close would end and how to close it |

Keep state and daemon requests in shared code. A host knows its terminal
protocol and never calls the daemon. This lets a new host reuse the same
ownership checks and recovery rules without branches in each command.

Hosts can nest. Inherited variables cannot identify the innermost one,
so use a fixed order with opt-in multiplexers last. An ordinary zmx
session drops outer place variables. A [nested one](#nested-zmx-sessions)
deliberately keeps them. A disabled host gets no calls. Disabling new
windows or tabs affects only placement.

### The default host

zmx keeps an agent alive after detach and passes output through while
attached. This preserves terminal protocols that a multiplexer drawing
its own screen might lose. Track the wrapper inside the session because
zmx's exit status cannot tell the caller how the agent exited.

`terminal.default_host` serves a terminal no host serves. It is zmx unless set
to another host. That host's places join the group its config names, such as
`terminal.herdr.workspace_name`. Generic code reads the setting and renders the
name. A host only finds or creates a group by its label.

The daemon requires only the host `terminal.default_host` names. A user who sets
another one thus need not install zmx.

### Supported versions

A launch refuses a host older than Shoal supports, such as a zmx older than
1.0.1. Since 1.0.0, a zmx reaches only servers of its own version, and 1.0.0's
macOS release could not reach its own sessions. Shoal does not restart agents
left in sessions an older zmx started. It reports those sessions as
unreachable. A launch or restore waits up to 10 minutes for `zmx version`,
which reaches no server: only a stalled machine delays it, and a stall that
holds disk writes for minutes should delay a restore, not refuse it.

The [managed Rex server](#dedicated-server) requires the pinned API revision.
The existing host integration still accepts newer personal servers.

## Places

Keep one origin format for queue entries, saved agents, executions,
spaces without a worktree and demos. It identifies the host, server, group and
place, carries opaque host data and records whether Shoal created the place.
Only the host interprets its data. A display label can change and is never an
ID.

### IDs a host reuses

A host may reuse a place's ID once its server restarts. A record then names the
server's instance beside the ID, and a recorded place is Shoal's only on that
instance:

- tmux numbers panes afresh when its server restarts. A record names the
  server's socket and its instance, the server's process and start time.
- Zellij runs a server per session and numbers panes per server. A place's ID
  names its session and pane. The record names the socket directory, and the
  instance is the server's process and birth. Zellij takes no condition with a
  command, so the host checks the instance just before each command on a
  recorded pane.
- zmx reuses session names. A record names its session's process and creation
  time, so `attach` passes over a later session under the name. That session's
  own record replaces it.

A Rex block keeps its ID when it moves to another session, and Rex names only
the block to the programs in it. So a block's record names no session. Shoal
reads the session from the block when it opens a window beside it, and a start
queued from any block joins that session.

## Placement

### Focus

An interactive start waiting for input normally takes focus. A start
with input normally runs in the background. Apply the terminal setting,
then the mode override, then `--focus`. A user waiting for a focused
launch can bypass the heavy agent limit, even on another machine.
Explicit blockers still apply. A restore normally returns to the saved
place or runs in the background.

Keep `--here` in the caller's terminal so scripts can wait for the exit
status. A scoped caller without a slot leaves the entry queued. Detach
ordinary starts from tool calls so interrupting the caller cannot kill
the new agent. Give the new execution its own scope and process group.

Only split beside the caller's own place. A queued launch cannot assume
the caller is still there. Render labels in shared code and update only
labels that still match what Shoal set. A user may have renamed the
window or split off a pane since launch.

The daemon relabels a renamed space's places after the rename commits, so
every client gets the same result. Renames can finish out of order. Relabel
one at a time per space, from each rename's earlier name to the name the
space has now.

### Queued starts

A queued start falls back in order:

1. the origin's group,
2. the host's configured group on the same server,
3. `terminal.default_host`.

The host decides which failures allow another attempt. Rex allows one
when the caller's block has gone. A refused window or a lost reply fails
the launch, since another attempt could hide a capacity error or start a
second agent.

A start queued from a zmx session joins no group, so it goes to
`terminal.default_host`. With that host turned off, a terminal no host serves
runs work in place. A queued start or a demo without another fallback then
fails.

Zellij keeps no configured group. Generic code then hands the host no origin,
and the host decides between the origin's session and a new one. Only the host
can tell whether a client shows a session.

If disk protection returns a launch to the queue, end the attach wait
and report the hold. Keep the saved session so the user can attach again
after freeing space. Never present an empty shell as the queued agent.

## Handing off a launch

Finish interactive choices before opening a place. Pass the launch ID
so the worker can read an arbitrarily large issue from the queue. Keep
literal arguments, configuration and label choices in the launch plan.
Strip the plan from child environments. Where a host cannot set the
environment, use a private file that the launch step consumes and deletes
so the values stay off screen and out of shell history.

Prefer starting a command directly. When a host requires typing, wait
for the line editor to avoid echoing the command twice. A shell may
discard early input. Hold a queued entry until its worker acknowledges
startup by removing a file. After two minutes, fail with any diagnostics
the host can collect and leave the place open for inspection.

### An agent that continues in its place

A conversion stops its space's agent and restarts it from a fork of its
session, as [The agent moves after its turn](spaces.md#the-agent-moves-after-its-turn)
says. The restart runs where the agent ran, since the user may be watching it
there. Its stop tells the wrapper that the agent continues in its place, as
does its cancellation of an asleep agent's restore. The
restore then runs at that place's shell, when the place is open and back at its
prompt, as a host's rerun types it there.

A host whose places end with their work, such as zmx, would close the place
with the wrapper and detach the user. Such a host marks the place instead, and
the wrapper leaves the user's login shell there. The mark names that shell.
The rerun types the restore only into a marked place where that shell still
runs, holds its terminal's foreground and reads it through its line editor,
and clears the mark first. So it never types into a running agent, nor into
a program the user started there before its last check.

Nothing holds off the user in the moment between that check and the typing,
which one `zmx set` takes. A program the user starts then, or a session the
user opens under the place's name once its shell exits, receives the
restore's keys.

A place whose shell runs something else is the user's from then on. The rerun
clears the mark and the label that says Shoal created the place, so no close
ends what the user runs there, and the agent restarts in a background place. The restored agent ends the place when it ends, as a place the
host opened does.

Under `nested_zmx`, the agent's zmx session is the place that ends with the
wrapper, so the wrapper marks that session and leaves its shell there, and the
host's place keeps showing it. The rerun tries the nested session first, then
the host's place, so a user attached to either stays attached.

#### The spec

`crates/shoal-terminal/specs/reruns.qnt` models zmx's handoff: the wrapper's
mark, its reported end and the shell it becomes, the user's programs and
`exec` in that shell, competing reruns, closes, new sessions under the
place's name and the hand-over to the user. Its invariants say that a rerun
types only into the shell it waited for, at its prompt, and at most once
into each, that a mark names the process that holds the session, and that
no close ends a session the rerun handed to the user.

## Ownership

### Shoal closes only what it created

Shoal closes only the places it created. A place the user opened stays theirs,
even after an agent ran in it. A record names its owner, a space of either kind.
Every removal of a space closes its places through one operation, so no kind of
space keeps a place it cannot close.

An agent of another space that starts in a recorded place takes it over. A
nested command takes nothing. A place Shoal opens for a space without a
worktree is the space's from its start, which the space learns from the
place's environment.

### Labels prove ownership of zmx sessions

zmx reuses session names. So a recorded name does not prove that a later session
under it is Shoal's. A label goes with the session, so labels carry ownership,
and a close from a record checks the label.

- A session is labelled with its owner's ID and the canonical identity of its
  state directory. Daemons that share zmx thus tell their sessions apart.
- Creation sets `shoal.created=1`, which relabelling never adds.
- A detached session that Shoal starts labels itself once its workspace exists.
- Relabelling replaces obsolete ownership before any agent launches in place.
  So removal keeps a session another owner reused.
- A session from before the labels has no known origin, and Shoal leaves it
  alone.

The daemon still records the sessions Shoal creates, as it does other hosts'
places. So `attach` finds a session whose launch failed and left its shell.

A session zmx lists as unreachable, such as one a zmx of another version
started, shows neither labels nor instance. Every lookup of it, and every sweep
while one exists, fails naming it instead of taking it for another owner's or
for gone. When zmx's error says only that the session did not answer in time,
the failure asks for a retry instead of blaming another zmx version: a busy
session, such as one whose agent is recovering, answers again later.

zmx has no conditional kill. So ownership checks, relabelling and closes hold a
lock beside zmx's socket directory, which every state directory using that
server shares. Finding sessions needs neither the labels nor the lock: they
exist only for cleanup.

### Records prove ownership of other places

Rex blocks, Herdr panes and tmux and Zellij panes carry no ownership marks. The
daemon's records of the places Shoal created prove ownership instead. Neither
Rex nor Herdr reuses IDs on one server, Herdr not even across its restarts, and
tmux and Zellij records name their server's instance. So a recorded place that
still exists is Shoal's. Each state directory knows only its own records.

Rex's own `own_block` arbitrates terminal size between clients and is not
ownership.

### Removal and sweeps

The daemon closes a space's places when it removes the space, whatever
`terminal.close_when_done` says. Startup and cleanup sweeps close the places
whose space record is gone. A failed close stays pending and is retried, without
restoring ownership. Every host's places go through the same removal hook,
orphan sweep and pending-close retries.

A failed detached handoff closes its zmx session only while the session's
process and creation time still match.

## Closing places

A kept completion can close a place after the turn or tracked work ends.
Use agent hooks for turns, then host reports where available. Under
nested zmx the host sees only zmx. Keep a stopped agent's place for
resume. After a successful restore elsewhere, close abandoned places
only when no execution or other saved agent needs them.

A watcher must establish ownership before acting. Close recorded places
through the daemon under the same lock as the ownership check. A watcher
can handle an unrecorded legacy place only after the daemon answers.
Protect operations that would close their own terminal before finishing.
A close must spare neighboring panes, even when the host would normally
close a whole tab.

A watcher looks every two to four seconds, at random. A machine runs one
for each agent's place, so in step they would flood the daemon.

Record the watcher process, origin and any completion it should ignore
so the daemon can replace a dead watcher. After a protocol mismatch,
restart through the installation path to pick up the upgrade. Give up
without closing after two minutes without a daemon owning the state
directory.

## Nested zmx sessions

`nested_zmx` runs what the user attaches to in a host's place in a zmx session
attached there: agents and demos. So any terminal reaches it, such as one over
ssh. A block of a personal Rex server, which has no terminal client, becomes
reachable from one.

The option is off by default. A host that reads an agent's turn from its pane
sees only zmx there.

Generic code decides it from the resolved value and never names a host. The
host that serves a place nests the sessions zmx runs there. The option does
nothing on a terminal no host serves, whose launches use zmx already, or inside
a zmx session. Setup output, launch steps and the shells a place keeps stay in
the place, since nothing attaches to them.

The nested launch keeps the place's variables and sets `SHOAL_NESTED_SESSION`.
Shoal inside thus takes the place for its own: it opens starts beside it,
restores there and closes it as before. The record of where an execution or
demo runs nests the session in the place's origin.

Attach shows the place itself where its host serves the terminal, or to a viewer
whose app for the host shows it. From any other terminal, it attaches to the
session.

The session carries the labels of any zmx session Shoal creates. So removal and
the sweeps close it with its owner. A demo's close ends the session with its
place, whose closing ends only the zmx client.

## Rex

Rex is a host as Herdr is. Inside a Rex block, Shoal opens a window in the
caller's session, or splits the caller's block with
`terminal.rex.placement = "split"`. Rex keeps sessions running without a
connected client, so agents run in place in their block.

### Dedicated server

`shoal_terminal::managed_rex` starts one server on demand for a state
directory. The server runs in its own process group with its own
[`rex/init.lua`](#lua-config), snapshots under `rex/state` and one owner-only Unix socket
at `rex/control`. Shoal strips inherited terminal selectors, Shoal scope
and secret exports. Rex opens no network listener.

Selecting Rex as the default host opts into the dedicated server. The
terminal layer passes the state directory and HTTP client to the host's
`Dedicated` callback. It excludes origins on other servers, including
another state directory's Rex. A launch from a managed block reconnects
through the local state directory even after the default changes. Other
defaults retain the existing integration inside a personal Rex block.

[Sessions by space](#sessions-by-space) says where the server's windows
open.

Serialize startup until the server is ready. A second lock travels to
Rex on stdin and survives launcher failure and daemon restarts. Only a
caller holding both locks may replace a stale socket. A failed probe
alone cannot prove the server exited. Keep the running binary until the
last session and control connection close. The next natural start can
use a staged update. See [the server model](../../crates/shoal-terminal/specs/rex_server.qnt).

### Lua config

Rex reads one entry file. Generate a loader for the user's
[configuration layers](../reference/terminals.md#rex-config). Only global
or shared config may enable inheritance. A checkout must never inject Lua
into a server shared by all workspaces. Isolate module lookup and loaded
modules between layers so matching filenames cannot shadow later choices.
Keep the previous configuration on reload failure. On cold start, skip
a broken layer so the remaining configuration can still load.

### Sessions by space

The dedicated server keeps one session for each space and Home, the
user's own session. A start from outside its space's session opens a
window there. A start from a block of that session opens beside the
block, and a split needs a block there. So a background agent's session
holds its own block, and a focused start from Home shows its block
through the [view](#terminal-view) in the calling block.

Shoal creates a session on demand, with the space's name as its label,
or "Home". An association file names its ID: `rex/spaces/<space ID>`
for a space's and `rex/home` for Home. One lock covers every space's
association and another Home's, so no lock file outlives its space. Rex
never reuses IDs, so a session is Shoal's while an association names
it. Any other session is the user's, whatever its label. A new session
starts empty, so a refused window leaves no extra shell.

A block keeps its ID when the user moves it to another session. Records
name blocks, never their sessions, so a space's blocks stay its own
wherever they go. Removal closes the space's recorded blocks first, and
then its session. The windows the session still holds are the user's
terminals or other spaces' blocks that the user moved there. Shoal moves
them to Home before it destroys the session, then deletes the
association, also when the session had already ended. A stopped server
keeps its sessions in its snapshots, so the association stays until a
sweep finds the server running again.

### Closing blocks and sessions

Rex holds a block a person closes for its undo interval, about a minute,
and hangs up its program only once it frees the block. A transfer to
another session and a disconnected viewer hang up nothing. So when the
wrapper in a block receives a hangup, it asks the server for the block.
A server that answers that the block is gone confirms that the user
closed it. The agent then stops for `shoal resume`, and its space stays.
A server that does not answer may have been lost, and the agent queue
restores the agent as after any other hangup. Hosts that cannot tell a
close from a loss treat every hangup as a loss.

Closing a session hangs up each of its blocks, so its agents stop the
same way and the space keeps its records. The next start creates the
session again. A demo's wrapper ends with its block, which ends the demo.

### Restored blocks

Rex restores a stopped server's sessions as it starts again, with each
block under its ID. A program that reported a resume command under the
[Program Resume Protocol](https://www.superlogical.com/rex/docs/build/program-resume)
runs again in its block, if a resume rule trusts the command. Every other
block comes back as a shell. Rex runs a restored program only once, and
ignores a report it cannot authenticate or that arrives late.

Shoal's `init.lua` trusts one command: `shoal internal resume-here` with
an execution's UUID, through the [executable link](../../crates/shoal-core/src/executable_link.rs)
and the server's state directory. Rex runs only the exact command and
checks that the link leads to the program that reported it. Rex keeps its
built-in rules for the user's programs.

An agent's wrapper in a block of the dedicated server reports the command
for its execution before each start of the agent, so a report never
splits the agent's output. Rex gives the secret that authenticates
reports to each block's first process, whose descendants inherit it. The
wrapper removes it from its children, so an agent with its own Rex
integration cannot report for the block. Rex also prefers the wrapper's
report over its descendants'.

A wrapper in a [nested zmx session](#nested-zmx-sessions) reports
nothing, since Rex does not run it. Its agent outlives a restart of the
Rex server in that session, and `shoal attach` reaches it again.

A restored block asks the daemon to carry out the agent's restore there,
which a restored block alone never authorizes. The daemon decides from its
records, in one transaction under the queue's gate:

- The block carries out a restore the agent queue holds for the daemon to
  start, of an agent saved with that block as its place. The block's
  process links to the restore as a waiting wrapper does, and admission
  starts the agent there once its limits, holds and wakes allow.
- A restore a waiting wrapper carries, a claim of `shoal resume`, or a
  place other than the block leaves the block a shell, so the agent runs
  once. A restore the daemon's worker starts makes the block ask again.
- An agent left for `shoal resume`, such as one the user stopped, stays
  stopped. The block offers to resume it there.
- A run that has not ended in the daemon's records makes the block ask
  again for two minutes, since its wrapper reports the hangup that ended
  it within seconds.

The block's process reports the command again while it waits, so a second
restart restores it again. A daemon restart ends the request, which the
block sends again to the next daemon.

Rex starts only when Shoal asks for it. So after a crash or a reboot, the
queue's own start of an agent's restore usually starts the server. The
start then returns the restore to the queue, held for 30 seconds for its
block to link. A block that asks while the restore still starts is told
to ask again, since the restarted server may run it before the start
returns the restore. A block that does not link, as when Rex did not trust its
command, leaves the restore to the queue's next start, which reruns the
agent at the block's prompt or in a new block.

`crates/shoal-agents/specs/restored_places.qnt` models the server's
restarts, the block's link, admission, the worker's hand-back and the
user's stop. Its invariants say that the agent runs once, that a user's
stop keeps it stopped and that a link always belongs to Shoal's process.

### Managed Rex binary

Only a request for the dedicated server calls `prepare`. The caller
supplies a running server's API revision or a confirmed stop.

Shoal pins Rex 1.0.1 (API revision 31) for Intel and ARM64 Macs and for
x86-64 and ARM64 Linux. It downloads the publisher's stable disk image
or Linux archive and checks its SHA-256 before extraction. On Linux,
`tar` extracts `rex`. On macOS, Shoal preserves the signed helper bundle
so macOS can authenticate the executable, property list and icon. Shoal
reads the files directly from the image's XZ streams without mounting the
image. When updating the pin, map the files under
`Rex.app/Contents/Helpers/Rex Server.rex` in the HFS+ partition to the
image's block table. Record the compressed range and each file's decoded
extent and SHA-256, including `_CodeSignature/CodeResources`.

Shoal verifies every file before publishing under
`rex/releases/<executable-sha256>/` in the state directory. It renames
the executable into place last, at `rex` on Linux or
`Rex Server.app/Contents/MacOS/rex` on macOS. Rex packages its nested
helper with a `.rex` extension and uses `.app` for a standalone server.
Shoal keeps the signed contents unchanged. Concurrent installers can
publish only identical bytes. Shoal checks the cached release before
selection, repairs incomplete installs and needs no network on a cache hit.

A compatible running server stays in use even when staging fails. A
different API revision fails explicitly. Only a confirmed stop selects
a binary for launch. Shoal retains prior releases because a running
server may still use them. When changing the pin, list previously
verified compatible executable hashes for that platform in preference
order. A failed update can then select a verified older copy and report
the staging error. The initial pin has no predecessors.

### Native client

`shoal-rex` owns control and stream protocols. Server management and
placement stay in `shoal-terminal`. Check the pinned API revision, then
bootstrap from a snapshot and apply events in sequence. Gaps, dropped
events or unread backlog invalidate the snapshot. Drain queued updates
before reconnecting so a stalled consumer cannot cause a reconnect loop.

A replacement client loses ownership and streams. A new server instance
may also have lost blocks. Surface these cases separately from a refresh.
Fail calls during reconnect and never replay input.

Resume a dropped stream from the consumed byte count within the retention
window. Rex refuses a resume when bytes it had already sent never arrived,
since it keeps only output it could not send. If Rex refuses the resume,
acquire a fresh ticket and replace history with the new snapshot. After
control loss, wait for a new control snapshot first. A closed block or a
new server instance ends the stream.

### Terminal view

Run the viewer on the space's machine so its private socket stays there.
Use a control client per viewer. Draw Rex's formatted escape sequences
because only Ghostty can restore its binary snapshot. Retry if output
races the screen read. Omit palette and working directory changes that
would survive detachment.

A passive viewer must leave the owner's size alone. Claim on typing,
paste or click, resize, then forward the input once. Wait briefly for a
redraw after resize because programs may lose a key during SIGWINCH.
Filter terminal replies since Rex already answers program queries.
Detach resets modes and closes the view while the program continues.

Follow a moved block by stable ID. End the view if the block disappears
or the server instance changes. Never recreate a block to recover a view.

## Zellij under load

Zellij can answer wrongly under load, so the host checks again before it acts:

- Zellij can list none of the clients that show a session. The host asks a few
  times, briefly, before it takes a session as shown by none.
- Zellij counts a session only when its server answers a probe in time, so it
  can report a busy session as missing. A running session can also list no pane
  before it lays out its first tab, or while it is busy. The host asks again
  while the session's server process still runs, the recorded instance for a
  recorded pane. It takes a session as ended only once that process does not.
- Zellij can let a command return before its answer and hand that answer to the
  next command. The host takes a tab or pane a command printed only when the
  session listed no such one before. It asks a pane or client listing or a
  screen dump again when it holds another command's answer or none.

## Terminal status

Shoal reports each space's status to the terminal its agent runs in, through the
Program Status Protocol (OSC 7501). Any terminal that reads it, such as Rex,
thus shows which agents work and which wait on the user, without a plugin.
[Terminal status](../reference/agents.md#terminal-status) lists each report.

### A record of Shoal's own

Shoal writes the record `id=shoal`, never the root record, so it never
overwrites an agent's own report. A report replaces its record whole, so every
report carries `app=shoal` and the space's name as its title.

Each agent integration declares whether its agent reports its own turns there,
as Claude Code does. For one that does not, Shoal also reports the turn its
hooks report.

A thread or approval request that waits on the user blocks the space. One a
coordinating agent holds does not, since `blocked` means the user must act.
Completion and ready marks show as `done` only between the agent's turns, so a
new turn replaces them.

Subscribe before reading so the initial report cannot miss a change.
The wrapper probes for support before handing over the terminal. Skip
detached and dumb terminals. Send reports only after a positive answer
so multiplexers that drop them need no special cases. Input typed during
the probe may be lost.
