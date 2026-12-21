# Terminal hosts

This file covers the terminal hosts that run agents, chats and demos, the places
they open and the status Shoal reports to them.
[Terminal hosts](../reference/terminals.md) and
[Where an agent runs](../reference/agents.md#where-an-agent-runs) say what each
host does for the user; this file gives the design and its reasons.

## The terminal layer

### Commands say only what they launch

A command states what it launches, never where. One terminal layer chooses the
placement and the host that carries it out. So focus, splits and closing behave
alike under every host, and a new host plugs in without touching commands.

Generic code never names a host. Each host implements the callbacks for what it
does differently. Shoal's generic code keeps the state, the decisions and the
daemon calls, and a host never calls the daemon.

The layer is the `shoal-terminal` crate: the hosts, the places and sessions
they open, the placement of a start and the plan a new place runs. It sits
above `shoal-core`, so a change to it rebuilds only the crates that open,
show or read places. Core never asks the layer. A caller asks the layer what
core's checks need, such as the session host's program an agent also starts
and whether Shoal can type prompts to it, and passes the answer to core.

### What a host does

A host opens a place for a start, shows a place, closes one and reports on it.
Generic code decides the rest:

- whether a start stays in this terminal,
- whether an agent runs in place,
- which host takes a queued start,
- whether a focused place needs an explicit display step. A terminal
  already on the target server follows the focus change.

Showing is the host's own. Herdr attaches the terminal to the session that holds
the tab. Rex shows a block of Shoal's [dedicated server](#dedicated-server) in
the terminal through Shoal's [viewer](#terminal-view), and selects another
server's window in its app. zmx attaches the session. Across machines, a host callback decides how a place
shows, as [Attaching to another machine's session](hub.md#attaching-to-another-machines-session)
says.

### Which host serves a terminal

A host declares the environment variables that name its places. Hosts can nest,
and inherited variables cannot tell which one is innermost. So hosts claim a
terminal in a fixed order, the opt-in multiplexers last. A place of a host that
claims a terminal before tmux, such as a zmx session, keeps its own behavior
inside tmux.

A zmx session drops the other hosts' variables. Shoal inside it thus never takes
the caller's place for its own. A [nested session](#nested-zmx-sessions) is the
exception: it keeps the variables of the place it runs in.

A host's `enabled = false` turns off every call to it, so its places behave as
plain terminals. `new_tab` and `new_window` govern only whether starts open new
places.

### The default host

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

### One origin record

Shoal remembers every place as one host-neutral origin record. It holds the
host, its group and place, host-defined data, and whether Shoal created the
place.

The place is the one ID the host names it by, for its watcher as well. A Herdr
place is the pane, whose tab Herdr finds to close, rename or focus. Generic code
passes the record to the host that reads it and never interprets the data. For
Rex, the data says how to reach the server and its CLI.

Servers number places alike. So a record names its place by host, by the server
the host reads from its data, and by ID.

### Where records live

- A queued entry carries the origin of the terminal that queued it.
- A recovery record carries the stopped agent's origin.
- A demo carries its launch's origin.
- The daemon records the place each execution and chat runs in, and the places
  Shoal created for each workspace. These records outlive their sessions.

`attach`, a space's `session` section and attach completion ask the host about
these places, for every host.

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

By default, an agent that starts with input, such as an issue prompt or
forwarded arguments, stays in the background. A place that waits for the user's
input takes the terminal. A focus setting overrides this choice, the mode's over
the terminal's, and `--focus` overrides both. So each mode decides whether its
spaces take the terminal. The built-in chat modes, whose agents the user talks
with, take it, as does `configure`, whose agent the user works with straight
away.

A launch that opens focused is one the user waits for, since they work with its
agent and give it input. So it starts past `max_heavy_agents`, as `--now` does,
on whichever machine it goes to. Without `--focus`, only an interactive call
waits, and `--add-blocker` still makes the launch wait for its work.
`focus = false` keeps a mode's launches in the queue and in the
background.

A host that opens places focuses one or opens it in the background. A host that
keeps agents in sessions the terminal attaches to, such as zmx, attaches the
caller or starts a detached session.

A restore takes no new input. So it restores agents where they stopped, or in
the background. Only `--focus` restores one in the caller's terminal.

### Run in place

A launch in a place of an enabled host runs in place, for two reasons. A zmx
session cannot show another session to its terminal. A host such as Herdr reads
agent state from the place's process.

`start --here` keeps the launch in place. A script uses it to wait on the
agent's exit code. A scoped caller, such as a master session's terminal, uses it
to run an agent there. `restore --focus` keeps it for callers outside Shoal.

A scoped caller's `--here` claims its own launch's entry, as the user's does.
Only the user's terminal starts agents beyond the limits. So without a free
slot, a scoped `--here` leaves the agent queued and returns rather than hold
the terminal.

### Callers without a terminal

A caller without a terminal, such as an orchestrating agent's tool call, starts
the agents of `start` and `restore --now` detached through the daemon, as a
scoped caller does. Run in place, the agent would hold the call until it exits
and die with an interrupt of the caller.

An agent Happy runs leaves the call at once anyway. Such a caller therefore
runs it in its own process once the workspace is prepared, as a start here does.

### The agent belongs to its own space

An agent's execution belongs to its own space, with that space's scope. Its
wrapper, and what it started, never count among the processes of the execution
that started it. The wrapper leaves its starter's process group, which the
starter's wrapper signals as it stops, and takes the terminal along when that
group held it. So the caller's stops leave the agent running.

### Splits

Generic code decides a split. Only a start from the caller's own place passes
the split to the host. Queued starts, and starts without a place of their own,
open new windows or tabs.

A block or pane beside others carries its own label. Shoal renames a window or
tab only while the place it opened is alone there. So a split never renames the
user's window.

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

## Launching in a new place

### The launch plan

The CLI looks up the issue and makes the interactive workspace and agent choices
before it hands a start to a new place, such as a Herdr tab. The launch plan
travels in the new place's environment, as every place receives it. It names the
starting launch, whose issue the place reads from the queue, rather than carry
the issue's unbounded body. It keeps the state and config selection and the
literal arguments without hook scripts or state files. The plan also carries the
resolved label template, so the worker keeps the caller's naming choice.

The worker drops the plan before it starts children. A retained place's shell
keeps it, inert. A non-default state directory goes only to the worker.

### The launch step

Some hosts, such as Rex and tmux, cannot set a new place's environment. A new
place of theirs runs a launch step instead. The step loads the worker and its
variables from a private file and deletes the file, which keeps them off screen
and out of shell history. The user's login shell runs after it, so the place
keeps a shell, as a Herdr tab does.

tmux starts a pane with a command, so a new tmux window runs the launch step
directly, with nothing typed. The step also drops other hosts' place variables
that the tmux server's environment may carry. A tmux demo, whose worker needs
its pane, replaces the window's shell instead. Only a resume in an existing tmux
pane types the launch step at its prompt.

### Typing into a new shell

Herdr cannot start a tab with a command, and a Rex demo needs its block before
its command. So Shoal types those into the new shell. A line typed before the
prompt shows twice: the terminal echoes it, and the line editor draws it again.
Shoal therefore waits until the terminal no longer takes input a line at a time,
or long enough for a shell without a line editor.

### A place that never runs its worker

A shell can discard what Shoal types, such as a login profile that flushes
pending input. Input the shell discards is the shell's to fix, so Shoal keeps
typing. The process that opens a queued launch's place hands the worker a file
to remove once it runs, and holds the launch's entry until then. When the
file outlives two minutes, the launch fails. The error adds what the host's
`stalled_start` callback shows of the place: for zmx, the session's name, how
to look at it, and the last lines of its screen. The place stays open for the
user to inspect.

### The shell a place keeps

A place that keeps a shell, such as a Herdr tab, stays open after its tracked
agent exits. The shell enters the workspace through its own exported navigation
file, which it follows once at a prompt after the worker writes it.

A focused start follows its queue entry before attaching on another machine
and checks that entry when a local terminal host returns. If admission
returns the launch to the queue, the caller receives the refusal. An attach that
names no session also refuses a queued launch instead of selecting its empty shell.

An attach that starts a queued restore or launch stops waiting once disk
protection returns that entry to the queue under its ID. The refusal names the
machine whose queue holds the entry, the disk problem and the command that
shows it. The agent stays queued with its saved session, and an attach after
the hold clears starts it again. A return for a hold that passes on its own,
such as a wait for the hub, leaves the attach waiting for the entry's next start.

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

## Labels

### One layer renders labels

A place is labelled with the space's name by default, which a template's
`{name}` also gives. An optional template such as `terminal.herdr.tab_name`
follows the normal configuration precedence. It substitutes the repository,
branch and issue fields once, and updates the branch after allocation. Shoal
renders the label in its generic terminal layer, and a host applies only the
label it is given. So the naming rules, and their daemon and forge lookups,
live in one place.

### Renaming keeps the user's labels

A rename relabels the places the space's agents run in and the places Shoal
created for it, wherever the command runs. Each goes through the host that
opened it, on the server its record names, as a close reaches it.

A place takes a new label only while it still shows the label Shoal last
gave it. Shoal treats any other label as the user's. If the workspace's
template, issue or branch has changed, Shoal may leave a stale label in
place to avoid overwriting the user's label.

`shoal set --request-name` asks the agent to choose a name with a fixed alert, as
[Edit a space](../reference/workspaces.md#edit-a-space) says. It is refused
without a running agent, since the alert would stay unread until removal.

## Ownership

### Shoal closes only what it created

Shoal closes only the places it created. A place the user opened stays theirs,
even after an agent ran in it. A record names its owner, a space of either kind.
Every removal of a space closes its places through one operation, so no kind of
space keeps a place it cannot close.

An agent of another workspace or a chat that starts in a recorded place takes it
over. A nested command takes nothing. A place Shoal opens for a chat is the
chat's from its start, which the chat learns from the place's environment.

### Labels prove ownership of zmx sessions

zmx reuses session names. So a recorded name does not prove that a later session
under it is Shoal's. A label goes with the session, so labels carry ownership,
and a close from a record checks the label.

- A session is labelled with its owner's ID and the canonical identity of its
  state directory. Daemons that share zmx thus tell their sessions apart.
- Creation sets `shoal.created=1`, which relabelling never adds.
- A detached session that Shoal starts labels itself once its workspace exists.
- Relabelling replaces obsolete ownership before any agent or chat launches in
  place. So removal keeps a session another owner reused.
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

### When completion closes a place

Completion that keeps the workspace closes a place Shoal opened for it: for an
addition, an attached agent or a background resume. It closes the place only
once tracked executions have resolved or the agent's turn finished, since
interactive agents stay running at their prompt.

It never closes a place while stopped work waits for `shoal resume`. The place
then keeps the stop's cause, and `shoal resume --all` can restore the agent
there.

Removal closes a place at once. Completion closes it at the turn's end instead,
so completion cleanup leaves the agent its grace period.

Top-level `terminal.close_when_done` applies to every host, and a host's own
`close_when_done` overrides it for its places, as `terminal.focus` is shared.
Preparation failures and shell or untracked desktop handoffs keep their places
until that lifecycle change.

### Places a restore leaves

A restored agent can start in another place than the saved agents it restores
ran in, as a restore does when that place is not back at its prompt. Once it
runs, it closes the places Shoal created that those agents left. It keeps a
place where an execution is recorded or another saved agent waits. A place left
otherwise serves nothing, and `attach` offers only the sessions that show the
agent. The wrapper names the records it restores from, since a workspace may
save several agents.

### Where the turn comes from

An agent's turn comes from its hooks. The host reports it only for an agent
without hooks, as Herdr does with `idle` or `done`. zmx reads no turn, so its
sessions of such agents close with their execution.

### The place watcher

A watcher closes a place once its rule holds. The rule, the watcher and its
marker are generic. A host only closes a place and reports whether it is open,
what its agent is doing, and whether closing it ends another place. Closing a
Herdr pane's tab, for one, ends the tab's other panes.

Generic code tells the Shoal it starts in a new place whether to watch it. A
restore in the pane its agent stopped in leaves that place's watcher as it was.

A watcher asks the daemon whose its place is, until the daemon answers:

- A place the daemon records, for its workspace or another owner, or whose host
  labels it, is the daemon's to close.
- The watcher closes the place at removal only when the daemon knows nothing of
  it, such as a tab opened before Shoal recorded its places.
- It never closes before an answer, which could close what removal already
  did.

Only a watcher that closes its place through a host that closes more than the
place keeps the marker. A batch removal or a streaming export from a place that
would close with it then refuses to start, since the close would end it.

Place watchers close recorded places through the daemon. The daemon reads the
owner and closes under one lock. For a host whose places it cannot close, it
forgets the record and leaves the close to the watcher.

A watcher ends once its host reports the place missing, whatever the daemon
reports. It leaves the place open once no daemon has owned its state directory
for two minutes, which is longer than a restart takes.

Each watcher records itself with the daemon: its place, the kept completion it
ignores, its host's variables that name the place and its server, and its
process. A watcher that stops ignoring the kept completion records that too.
It sends its record with each poll until the daemon takes it.

The daemon starts another watcher from that record for each one whose process
is gone, so a killed watcher costs its place no close. It names the new
process in the record at once, so a watcher that has yet to record itself
starts no other. A watcher forgets its record when it ends, and the
workspace's removal forgets it too.

A watcher refused for a protocol mismatch restarts from the installation path
Shoal was started through, once another binary is installed there. It never
restarts from a resolved versioned binary. So places opened before an upgrade
still close.

### A close ends one place

A close ends only that block or pane. It leaves the user's other blocks in its
window and panes in its tab. Herdr closes a tab with its last pane.

Zellij closes a tab or session with its last pane only while a client shows the
session. So a close ends either along with the last pane there, as an attached
client would see it, and leaves no empty tab or session. A session's last pane
closes by ending the session, never its tab, since a `zellij action` whose
server ends before answering never returns.

## zmx, the default host

Terminal launches run in zmx sessions, so agents outlive the terminal. Detaching
or closing the terminal leaves the agent running, and `attach` reattaches.

zmx passes output through unchanged while attached, and restores the screen from
its own terminal state on attach. Terminal protocols such as images thus keep
working. Multiplexers that re-render output through their own emulator, such as
tmux, break them or support them only in part. So zmx stays the default host.

The tracked wrapper runs inside the session's pty. Tracking, scope, stop and
recovery are thus unchanged, and the daemon still never touches terminal I/O.

zmx reports no exit status, so a session launch exits 0. The daemon still
records the agent's exit.

When zmx returns control to the caller, the CLI resets the emulator's input
modes on the caller's terminal, as [The terminal](execution.md#the-terminal)
says. An addition whose agent ran in the session leaves the caller's shell where
it was. The workspace is the session's, and detaching returns to the shell the
user left.

## Nested zmx sessions

`nested_zmx` runs what the user attaches to in a host's place in a zmx session
attached there: agents, chats and demos. So any terminal reaches it, such as one
over ssh. A block of a personal Rex server, which has no terminal client,
becomes reachable from one.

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

### Lua config

Rex reads one entry file, and a repeated `--config` keeps only the last.
So the server's `rex/init.lua` is a loader that the daemon writes as it
starts and on each config reload. After Shoal's defaults, which set
nothing yet, it calls each layer that `shoal_core::config::RexLayer`
lists: the personal Rex
config when the global or shared config sets
`terminal.rex.inherit_config`, `shared/rex.lua`, then `rex.lua`. A
repository config cannot set the flag, so only the user's own files
reach the server. The daemon finds the personal file through the
environment it inherited, as Rex does: `REX_CONFIG`, else the XDG config
directory. It writes the loader only once the default host is Rex or a
server has run for the state directory.

The loader skips a file that is missing when Rex reads it, so a new file
needs no placeholder and no new loader. It points `package.path` at each
layer's directory while the layer runs, ahead of the path Rex set, so a
layer's `require` finds its own modules and anything Shoal's defaults
add. It forgets the modules a layer loaded once the layer ends, so a later
layer's module of the same name loads from its own directory.

Rex skips a `rex` call it rejects and applies the rest, but keeps the
previous config when the Lua itself fails. A reload therefore first runs
`rex config check` on each layer file with the running server's binary,
or the newest installed release while none runs, and asks the server to
reload only when no check finds an error. A check that cannot run counts
as an error. The loader runs each layer under `pcall` and logs a failure,
so a server that starts with a broken layer still loads the others. Rex
1.0.1 names no file for an error in a module a layer loads, so Shoal
checks each layer alone and names its file with each error. A check of
one file resolves its `require` from the file's directory, as the
loader does. `shoal config check` checks the layers the same way with
the newest installed release. The hub shares
`shared/rex.lua` as it shares `shared/config.toml`. The personal file
and `rex.lua` stay on their machine.

A startup lock serializes callers through readiness. On macOS, Shoal allows
up to three minutes for Rex to bind its socket because macOS checks new
executables on first launch. The status probe has its own deadline.

A second lock follows the server through its standard input. The launcher
writes the selected executable's digest into that file before spawning
Rex. If the launcher dies before the spawn, both locks release. Rex holds the
second lock until exit, even across a daemon restart. A caller that finds
the lock held verifies that executable and asks the server for its API
revision and listeners. A failed probe leaves the server and socket alone.
Only a caller holding both locks can replace a refused socket.

Rex decides when to exit with `--exit-empty`. Every session keeps the
server alive, even without a viewer. Once the last session and control
connection close, the next natural start can pick up a staged update.
`crates/shoal-terminal/specs/rex_server.qnt` models the lock handoff,
lost connections, restarts and upgrade boundary.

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

### Worktrees in Home

`shoal home` opens a shell in a workspace's worktree from Home, the one
place a user opens worktrees on purpose. Agents' sessions stay their own.
The shell's record is an owned place of the workspace, so removal closes
it, and its data marks it a Home shell. A later `shoal home` finds the
mark among the workspace's places and shows that block while it runs,
wherever the user moved it, rather than open a second shell. A split
goes beside the caller's block, in whichever session holds it.

### Session names

A space and its session keep one name. A rename of the space sets its
session's label once the rename commits. A daemon task follows the
server's session events over the [native client](#native-client) and
renames a space whose session the user relabels. A label that is no
space's name, such as an empty one, which Rex replaces with a name of its
own, or one too wide, takes the space's name again. Shoal's own relabel
comes back as an event with the name the space already has, which
changes nothing.

The follower connects only while an association exists and the server's
socket does, and checks again every 30 seconds. It disconnects once the
server holds no session, since its connection would otherwise keep Rex
from exiting to take a staged update. A relabel made while nothing
followed goes unseen, so each new connection gives every space's session
the space's name. Only a daemon restart or a stopped server leaves such
a gap, which a simpler rule covers better than a record of the labels
Shoal last set.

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

The `shoal-rex` crate speaks Rex's protocol to the dedicated server over
its Unix socket. It knows nothing of spaces, scope or the daemon.
`shoal-terminal` keeps server management and placement, and terminal
clients such as the [terminal view](#terminal-view) use the crate directly.
Shoal's other Rex operations still run the `rex` CLI until their consumers
move to the client.

A `Control` keeps one control connection. Its hello names the pinned API
revision without a minimum, so any server answers with its own revision.
The client refuses a server whose revision differs and names both
revisions. `session.bootstrap` subscribes to an event scope and attaches
the chosen sessions. The client delivers that snapshot first, then events
in `seq` order, and skips events the snapshot already includes. A gap in
`seq`, an `event_dropped` event, a malformed event, the server's close for
lagging or a backlog the caller has not read makes the client distrust its
state. It drops the connection and bootstraps again on a new one. After
a backlog, the client first waits until the caller reads every queued
update, so a caller that stops reading leaves one connection dropped
instead of starting a new one for each event.

A lost connection reconnects with the latest reconnect token and renews
the subscription, including sessions attached since. Each new snapshot
names its origin. `Refreshed` means the same client continues.
`ClientReplaced` means the server forgot the client, which ended its block
ownership and streams. `ServerRestarted` means a new `instance_id`
answered, and blocks may have ended. Calls during a reconnect fail with
`ControlLost` and the client never repeats them, so input is never
replayed. The client never claims a block or resizes a terminal on its
own.

`BlockStream::open` is the stream's only operation. It yields a
snapshot, output, metadata and the stream's end, so a later Rex
`block stream` command that keeps these guarantees can replace the
implementation behind it. It takes a ticket from a bootstrap or asks
`data.connect`, and replaces a ticket that expired or was used. An
incremental decoder finds the Ghostty snapshot's end and separates output
from the channel's metadata at any message boundary. It counts the stream
bytes it consumed, which a resume reports.

| Failure | Recovery |
| --- | --- |
| Dropped connection or keepalive close | Resume from the consumed byte count on a new connection |
| Refused resume, used ticket or close 1013 | New ticket and snapshot, marked as replacing the history |
| Control connection lost | Wait for the control's fresh snapshot, then resume |
| New server instance | End the stream as `ServerRestarted` |
| Close 4000 or a block that no longer exists | End the stream as `BlockClosed` |
| Close 1008 or 1011, a wrong subprotocol or a second stream | Fail with a typed error |

Retries stop once the server's retention window, 60 seconds for the pinned
release, has passed. Detaching closes the data connection with status
1000, which ends this stream and leaves the block, its program and other
viewers running. `shoal-terminal` tests the client against a disposable
server, as [CI](../ci.md) describes.

### Terminal view

Showing a block of the dedicated server, locally or to another machine,
runs a view in the terminal that shows it. It needs no Rex app and no nested
zmx. A terminal that is a block of the same session makes the block's window
active instead, so a focused start inside the server stays beside its caller
rather than nested in it. The view connects its own control client, so Rex tells its size and
input apart from other viewers'. Over the hub the view runs on the space's
machine, in the terminal Shoal made there for the viewer, so the server's
socket never leaves that machine.

The stream's snapshot is in Ghostty's binary format, which only a Ghostty
emulator can restore. The view instead draws the screen that Rex's `format`
method writes as escape sequences, with the cursor, the modes programs turned
on and the keyboard protocols. It leaves out the palette and the working
directory, which would outlast the view. Rex formats the screen apart from
the stream, so the view reads it during a pause in the output and drops the
output it read before. Output during the read makes it read again, up to
eight times. The format holds only the screen that shows, so a program on the
alternate screen returns to a blank primary screen.

Each view starts by watching. The block takes the size of its owner, so a
view that a person types, pastes or clicks in first claims the block, then
resizes it, then types the input once. Rex delivers input from every client,
so the first key of a view reaches the program, unlike with zmx. A program
can still drop a key it reads as the resize's SIGWINCH arrives, as nano does.
So when the resize changes the size, the view holds the input until the
program redraws, or for 250 ms. Rex reports each resize in the block's stream
ahead of the output the program writes after it. The redraw is the first output
after the report of the view's size, so output the program wrote before the
resize, such as the echo of another view's last key, never releases the input.
A view takes a block nobody owns, as when it opens first or the owner's view
closes. Rex answers a program's queries itself, so the view drops its own
terminal's answers. Focus reports, mouse motion and releases reach the
program only from the owner and never move ownership. A cursor position
report looks like Shift-F3, so the view drops one only while a query it
showed awaits an answer.

Ctrl-\ detaches, as in zmx, also under the Kitty keyboard protocol and
modifyOtherKeys. Detaching closes the stream and the control client, and
returns the terminal to the primary screen without program or input modes.
The block, its program and other views continue.

A window that Rex moves to another session ends its streams. The view finds
the block by its stable ID, as `target.resolve` reports its session, and
opens the stream there. A block that stays gone for a second has closed, and
the view ends without reviving anything. A new server instance ends the view
with an error, since the block may have ended with the old one. A dropped
link to another machine attaches again through the hub, which starts a new
view.

## tmux and Zellij

### Opt-in multiplexers

tmux and Zellij are opt-in hosts for users who already work in them. Agents then
run in their panes without a zmx session nested inside, unless `nested_zmx` asks
for one.

Each draws panes through its own emulator, so terminal protocols work only as
far as it supports them. tmux passes images and notifications to the outer
terminal only through its passthrough, which is off by default. Zellij handles
images, notifications and clipboard writes itself. An attach redraws either's
screen. Shoal documents these limits rather than work around them, and keeps
zmx the default.

`terminal.tmux.enabled` lets tmux serve its panes. Unset, it follows whether
`terminal.default_host` names tmux. Choosing the default host thus opts in
everywhere, and tmux users who set neither keep zmx. Zellij is enabled the same
way and claims a terminal after tmux.

### Groups and places

A tmux or Zellij session is a group and a pane a place, as a Rex session and
block are. Shoal opens a window or tab in the caller's session, or splits the
caller's pane, and runs agents in place. Outside tmux, it opens windows in a
configured session of the default tmux server and attaches the terminal to show
one.

A tmux server Shoal starts gets none of Shoal's own variables. A queued start
carries the caller's `TMUX` and socket directory, empty when unset. A daemon
started inside tmux thus never sends a start to its own server. A start queued
from a pane reaches its origin's server through the socket its origin records.

Zellij 0.45 drops tabs opened in a session no client shows, which would lose a
background start. So a place for a session without a client, or for a terminal
outside Zellij, opens as the first pane of a session of its own. The pane
records nothing of how its session began, since the place records itself from
its own environment.

### Zellij under load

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

### When the daemon reads status

Once a wrapper opts in, the daemon [watches](daemon.md#announced-changes)
the inputs for its space and execution before reading the first report.
A post reaches the space that shows the question. A stop reaches the space
that queued the automatic restore. A move reaches both the former and new
owners. Unlinking a ready item removes its [mark](progress.md#ready-marks)
in the same commit.

The first relevant change starts a 200 ms window. Later changes share
that window without extending it. When the window ends, the daemon drains
pending changes and reads all the current facts, even after overflow.
Changes during a read or send stay pending for the next window. The daemon
sends only changed reports and stops watching when the execution ends.

### The wrapper writes reports

The daemon decides each report from the space's records. It sends the report
over the wrapper's existing connection whenever it changes, and the wrapper
writes it to the terminal it holds. The daemon never opens a terminal, since
pty device names are reused and terminal I/O stays in the wrapper. Hooks write
nothing there.

The wrapper writes each report in one write. The terminal never splits a write,
so the report stays whole beside the agent's own output. It can still fall
between two writes of one escape sequence the agent draws. That garbles the
frame until the agent next redraws, a cost Shoal accepts for status a terminal
shows outside the agent's screen.

The wrapper reports the agent's exit itself, also while the daemon is away.

### Only terminals that answer

Reports go only to a terminal that answers the protocol's query. Before the
wrapper hands the terminal to the agent, it sends the query followed by a
primary device attributes request, which every terminal answers. A device
attributes reply that arrives first thus means the terminal does not read the
protocol. A generous time limit guards only against a terminal that answers
neither. A terminal whose `TERM` is unset or `dumb` takes no escape
sequences, so Shoal sends it no query and no reports.

tmux, zmx and Zellij answer only the device attributes request. So Shoal sends
nothing into a host that would drop the report. No host declares support, and
there is no option.

Each launch queries again, and a detached one sends nothing. Input typed during
the query, before the agent starts, may be lost.
