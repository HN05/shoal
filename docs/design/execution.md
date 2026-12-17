# Execution

This file covers the execution wrapper and the processes Shoal starts: their
terminals, reattachment, systemd scopes, process identity and configured
commands.

## The execution wrapper

The execution wrapper runs a command for Shoal. It owns the command's terminal
I/O, environment, exit code and process group. The daemon never proxies a
terminal, so terminal I/O stays in the process that has the terminal.
[Process tracking](../reference/daemon.md#process-tracking) says how a stop
ends the command's process group.

A wrapper registers through one request that carries its execution kind. The
daemon prepares each kind, then registers every kind the same way. The wrapper
keeps the daemon's controls in a buffer across start, stop and recovery, so it
never loses a control that arrives right after another.

Once its command runs, the wrapper reports the command's process group and
waits for the daemon to acknowledge that start. For an agent the report
includes the [usage account](usage.md#accounts) the wrapper identified
before spawning the child. The daemon records both in the same transaction.

While the daemon registers an execution or records its start, it sends the
wrapper keepalives. The wrapper's
time limit bounds the daemon's silence, not the whole wait, so a busy daemon
never makes a wrapper stop its command. A daemon silent past that limit makes
the wrapper stop the command, and its error says what it waited for.
A process that starts a detached wrapper waits for its launch report with no
limit of its own, since the wrapper's limits end that wait.

A wrapper names its space by number in the lines it prints once its agent
stops, such as how to resume it. A stopping daemon serves no new connection,
so the wrapper never looks the number up. When the hub renumbers the space,
the daemon sends the new number over the execution's connection, just before
the next control it sends there. A line the wrapper prints after a control
then names the space's number as it stood when the daemon sent that control.
A wrapper that reattaches says which number it knows, so the next daemon
sends a new one only when the space's differs.

A wrapper that fails on its own, before or after its command runs, reports
exit code 1 with its error, whose middle it cuts to a bound. Its stderr may be
a terminal nobody watches, so the daemon keeps that error where people look:
a failed restore's log entry and alert name it.

The wrapper and the workers run in a `shoal` process, so they read their
environment once as its entry point starts, as
[the CLI](cli.md#the-processs-environment) does. Each builds its caller from
it: its client, which carries the scope it inherited, its environment, its
launch values, its output format and the place a host opened for it. The code below takes what it needs from the
caller. A launch value, such as the queue entry whose slot the wrapper runs
in, reaches the wrapper alone: every command the wrapper starts leaves it out.

## The terminal

A command takes the terminal as its foreground job before it runs. It does not
wait for its registration, so its first read or terminal setting never stops
it.

The wrapper starts the command with the default stops for background terminal
use, whatever the wrapper inherited. A command that uses the terminal before it
has it then waits instead of failing.

After a command ends, the wrapper gives the caller back its foreground group
and terminal settings. When `TERM` is set and is not `dumb`, it also resets the
emulator's input modes for the shell. It writes that reset to the terminal
itself, even when output is redirected, and ignores a failure.

## Reattachment

A lost connection does not prove that an execution stopped or that its
resources are free. Wrappers therefore outlive the daemon. When the connection
drops, or a shutdown tells them to detach, they keep the command and its
terminal. They retry the socket with a capped backoff, spread at random so
the wrappers of a restarted daemon do not all reattach at once.

A wrapper reattaches with what identifies its execution: the execution ID, the
wrapper's and child's identities, the process group and the execution's scope
token. The daemon checks these against its record. It then restores the scope
and the agent's metadata and serves the connection as before. When it refuses
the execution, the wrapper stops the command as a manual stop does.
[Reattach to the next daemon](../reference/daemon.md#reattach-to-the-next-daemon)
says what the user sees meanwhile.

Reattachment is a permanent protocol method, which every version accepts, since
an upgrade leaves wrappers of the previous release running. A wrapper says at
registration that it can reattach. A restart or an update detaches those
wrappers and stops the others as a manual stop does, within the workspace stop
timeout.

Setup and merges hold daemon gates, so they never reattach. The daemon waits
for them before it restarts.

## Subprocesses Shoal waits on

Shoal runs the tools whose output it reads through one helper:

- An optional deadline covers the whole exchange. Its error names the command
  line and the directory, so it says what hung and where.
- Errors keep one bounded amount of the tool's stderr, which fits in a protocol
  frame.
- Cancelling the caller kills the tool.
- The helper drains the tool's output while it sends input, so a full pipe
  never blocks either side.

## Systemd scopes

On Linux, each process Shoal starts runs in a transient systemd scope of its
own. Who starts the process decides the slice the scope sits in.

### Processes the daemon starts

Every process the daemon starts in a session of its own, such as a worker, a
place or a CI job's wrapper, runs in a scope in the service's slice. The
managed daemon finds the launcher for these scopes at startup. systemd's stop
of the service, after the daemon exited or failed to start, then leaves
agents, places and CI jobs running for the next daemon. A live daemon's
SIGTERM still stops agents.

The service does not set `KillMode=process` instead. That would leave these
processes in the stopped service's control group. The next start would report
them as left over, and they would share its memory accounting and OOM kills.

Where the daemon's startup finds that no scope can start, it starts workers
directly. When `systemd-run` fails a start later, the daemon does not retry it
directly, since `systemd-run`'s exit status cannot be told from the worker's.

### Work commands

A wrapper starts the command it runs for work in a scope of its own in its
[tier](protection.md#tiers)'s slice of `shoal-work.slice`, through
`systemd-run --scope`, wherever the wrapper runs: an agent in
`shoal-work-agent.slice`, and other work, such as a CI job, in
`shoal-work-task.slice`. An agent in a terminal host's place thus keeps that
terminal but leaves the host's control group for one Shoal controls. The slice
holds Shoal's work, and only that, for the
[memory limit](protection.md#memory-limit) and the kernel's accounting.

A `shoal run` inside an admitted command or CI job shares the enclosing
command's work scope so its [admission](queue.md#memory-admission) counts
the work once. A `shoal setup` request goes through a detached
[operation worker](daemon.md#operations), which starts setup in its own
scope in `shoal-work-task.slice`.

The wrapper also starts the command at its tier's nice value and I/O priority,
on every platform.

`systemd-run --scope` runs the command in its own place. The command's PID,
process group, terminal and environment stay as a direct start leaves them.

The wrapper looks for the launcher once. Where no scope starts, it starts
commands directly. It names each scope for the space whose work it runs, so
what a command leaves there stays tied to the space after the command ends.
[Work slice](../reference/load.md#work-slice) lists where scopes cannot start.

### Repository hooks

On Linux, the daemon and the setup worker launch [repository
hooks](../reference/setup.md#hooks) at work priority. A hook can start a
build, so each gets a fresh scope in `shoal-work-task.slice` named for its
space. Where scopes cannot start, the hook still gets the work tier's nice
value and I/O priority.

The hook's time limit or cancellation covers scope discovery too. Cancelling
post-setup stops its process group. A successful hook can leave processes
running in its scope, as [process identity](#process-identity) describes.

### OOM kills

The service and every scope Shoal starts set `OOMPolicy=continue`. An OOM kill
then ends only the process the kernel chose, and only the daemon's own death
fails the service. A CI job's scope is the exception: the kernel kills all of
it with any one of its processes, as [OOM scores](protection.md#oom-scores)
explains.

## Process identity

Every process Shoal starts names its space in `SHOAL_SPACE`, whatever the
space's kind. That covers executions, hooks, exported environments and the
steps of CI jobs. Only a space with a worktree gives the worktree's variables,
so a space that reads another's worktree carries none of that space's.

Hooks run as untracked user processes. They carry the space's identity but no
scope token. A hook exists to start or stop what outlives it, such as a tmux
session, and what it starts must not become a survivor of an execution.

Nothing outlives the workspace. Removal stops every verified process that still
carries its identity, including what hooks and exported environments started,
and its leftovers.

## Leftovers

A leftover is a detached process that its space's worktree, temporary
directory, program, identity or, on Linux, work scope ties to the space.
[What belongs to a space](../reference/daemon.md#what-belongs-to-a-space)
defines it. The ties go beyond the identity because some processes cannot show
it: a platform binary hides its environment, and a program built in the
worktree may run elsewhere.

Live ancestry, not environment variables, decides what is never untracked: the
processes of tracked executions, the processes that started them, and terminal
session servers. `shoal stop` stops a space's untracked processes through the
same operation once its executions have stopped. `--processes` and
`--leftovers` stop them alone, so an agent stops what its commands left behind
without stopping itself.

### Reported, not stopped

Shoal reports leftovers instead of stopping them on sight. The agent knows
whether its own test servers should keep running.

The cleanup sweep finds every space's leftovers from one process listing and
keeps them in memory, so no tool call waits for a scan. The agent's hook names
each new leftover once. Leftovers raise no alert, and a space's `usage` section
lists them for the user.

The same holds once an agent exits, wherever it ran. What its scope keeps
stays the space's leftovers, since a restored agent may want its servers back.
They go with the space.

### Cleanup and CI jobs

Automatic cleanup counts a leftover that works in the worktree as use of the
workspace. It stops a program built there that runs elsewhere.

Shoal stops a CI job's leftovers as the job ends and names them in its
workspace's log. No agent is left to decide, and the workspace goes.

## Configured commands

A `[commands]` entry is an argument array. Shoal resolves it by name from the
configuration layers at launch. It runs through the tracked wrapper, with the
workspace's scope, terminal I/O and the caller's literal extra arguments.
[Configured commands](../reference/run.md) says what `shoal run` does with
them.

`shoal run <name>` is a configured command's only name, so it never competes
with a built-in command. Shoal has no `shoal <name>` shorthand. An unknown
top-level command prints clap's error and a line that points to
`shoal run <name>`, without reading configuration.

The [worktree selection](cli.md#targets) fixes the workspace for command
configuration, memory admission, execution and CI attestation. For a
direct command the CLI also passes the canonical process directory when
the selected worktree contains it. For an explicit selection the daemon
checks that the innermost match is that workspace. The wrapper keeps the
directory separate from the root used for workspace variables. It uses
the same directory for each retry and for commands that share an outer
admission. If the directory disappears, spawning fails.

`shoal edit` runs through the same wrapper. The editor thus gets the
workspace's scope and port variables, and counts as activity.

## Commands that wait for memory

A `shoal run` command, configured or not, waits for the agent queue to admit
it by its memory, as [queue.md](queue.md) says, before its wrapper registers
its execution. The wrapper runs in a runner the daemon starts, apart from the
caller, unless the run stays attached, as
[who owns a command](queue.md#who-owns-a-command) says. The runner writes the
command's standard output and standard error to the run's files and reports its exit code once the
wrapper ends. Its wrapper prints what holds it back. It holds the admission
over a connection of its own while the command runs, so a long wait holds back
no daemon update.

The wrapper identifies `shoal run` at registration, including nested runs
that share admission. The execution record keeps this flag across daemon
restarts. Older records lack the flag.

The wrapper tells the daemon what the command holds every few seconds. As the
command ends, it reports its peak, how long it ran, whether it ended on its own
and whether the OOM killer hit it. On Linux it reads the command's scope every
second for that. On macOS, and wherever no scope starts, it reads the command's
process tree every second, since the daemon's ten-second sample misses short
peaks. It sums what each process holds as the daemon's samples do, with what
it swapped out, which a scope's reads also count. On Linux without a scope,
the control group the command shares with its wrapper counts its OOM kills. A
kill of another process in that group counts too, which errs towards a higher
estimate.

Protection's stop reaches the command through its admission. The wrapper stops
the command, which counts as cut short, and reports its execution's end. It
then asks for admission again and runs the command again in a new execution,
after every stop. The stopped run raised its estimate, so its next admission
waits for more memory rather than a count of stops ending it. A command larger
than the machine thus runs again for as long as its caller waits, as the first
build, which takes memory from the idle agents and the work ranked below it.
A count would fail it for pressure that other work made, the error Shoal
caused, and the caller, or `shoal stop`, ends a command it no longer wants.

The command runs again only once the daemon verified that no process of the
stopped run survives. A second run beside a survivor could clash with it,
such as over a build's outputs, so the wrapper exits non-zero instead.

A daemon restart ends the connection of a command that still waits. Its
wrapper asks for admission again and waits on, behind the work queued since,
however often the daemon restarts.

After a daemon restart, the wrapper of a running command asks for admission
again as its execution's. The daemon admits it at once only when the connection comes from
that execution's wrapper, since that skips the wait that `--now` needs the
`skip_queue` permission for. A run that ends while the wrapper asks still reports
its end once the daemon is back, for as long as its completion waits.
