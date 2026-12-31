# Execution

The daemon decides what may run. The wrapper stays with the child so
terminal I/O and process control survive a daemon restart.

## The execution wrapper

Register the execution before launching work. Buffer controls across
registration, start and recovery so a stop arriving during a handshake
cannot disappear. After spawn, report the process group and wait for
acknowledgement. For an agent, record the usage account identified before
spawn in the same transaction as the start.

Keepalives bound daemon silence during registration and start. A busy
daemon can take longer while it answers. On prolonged silence the wrapper
stops the command. A detached launcher relies on these bounds when it
waits for the launch report. Wrapper failures report exit code 1 and a
bounded error so a failed restore leaves evidence even without a terminal.

These bounds, the wait for the completion acknowledgement and the wait for
the reply to a `shoal run` command's
[admission](#commands-that-wait-for-memory) request count only the time
the waiting process keeps up. A machine stall holds the daemon and the
waiting process together, so the process leaves out the time it was held
itself. A daemon that stays silent while the process keeps up still runs
the bound out.

Keep launch-only values such as the queue slot out of child environments.
Cache the space number for exit instructions because a stopping daemon
cannot answer a lookup. The daemon sends renumberings before controls and
checks the wrapper's last known number on reattachment.

## The terminal

Give the command the foreground before its first terminal access.
Restore default background stop signals in the child so a premature read
waits instead of failing. On exit restore the caller's process group and
terminal settings. For a non-dumb `TERM` also reset emulator input modes
directly on the terminal, even when output is redirected.

## Reattachment

A lost connection proves nothing about the child or its resources.
On disconnect or an explicit detach, keep the command and terminal and
retry with [jitter](daemon.md#retry-policies). The daemon checks the
execution ID, wrapper and child identities, group and scope token before
restoring scope and agent metadata. Only a failed check refuses the
execution, and the wrapper stops the command as for a manual stop. When the
daemon cannot decide, as when its store refuses a write, it closes the
connection without an answer. Wrappers of every release retry that, so it
needs no reply kind of its own. See [reattachment outcomes](../reference/daemon.md#reattach-to-the-next-daemon).

An upgrade can leave older wrappers running. Keep [`Reattach`](../../crates/shoal-protocol/src/protocol/wrapper.rs)
readable across versions, default new fields and send only controls the
wrapper understands. A planned restart stops wrappers that cannot
reattach. Setup and merges hold daemon gates, so the daemon waits for
them to finish.

## Subprocesses Shoal waits on

Use [`shoal_subprocess::Run`](../../crates/shoal-subprocess/src/lib.rs)
when the caller needs a tool's output at exit. It drains both pipes while
writing input, kills the child on cancellation and can time out the whole
exchange. A spawn callback suffices if all you need early is the PID.

Choose the limit that matches the risk.

- `capture` returns raw output even on a nonzero exit. Set `output_limit`
  to fail if either stream exceeds the byte budget. Without it, capture
  can buffer the entire output.
- `Run::checked`, `Run::output` and `checked_output` format a failed
  exit with at most the first 8,192 characters of stderr to keep the
  diagnostic within a protocol frame.
  Use `diagnostic` when constructing an error yourself.
  This truncation happens after capture.

Control the child directly when you need a foreground terminal, streaming
I/O, a long-lived protocol or shutdown of a whole process group. In those
cases the caller owns cancellation, pipe draining and reaping. Killing
only the direct child can leave descendants holding resources.

## Systemd scopes

On Linux, separate the lifetime of workers from the daemon and account
for work wherever it starts.

### Processes the daemon starts

Put detached workers and terminal places in scopes beside the service.
Otherwise systemd can kill them when removing the old service after exit.
`KillMode=process` would leave survivors in the service's control group,
sharing memory accounting and OOM kills with the next daemon.

Probe scope support at startup and launch directly if unavailable.
If `systemd-run` later fails, never retry the launch directly. Its exit
status could be the worker's own, so a retry could run the work twice.

### Work commands

Use `systemd-run --scope` to keep the command's terminal, PID and group
while moving its memory use out of the terminal host. Put agents under
`shoal-work-agent.slice` and tasks such as setup under
`shoal-work-task.slice`. This lets the [memory limit](protection.md#memory-limit)
cover work across terminal hosts. Name scopes for the space so detached
processes remain attributable.

Nested `shoal run` shares an admitted outer command's or CI job's scope
to avoid counting memory twice. The [operation worker](daemon.md#operations)
gives `shoal setup` its own task scope. Apply [tier](protection.md#tiers)
priority even [without scopes](../reference/load.md#work-slice).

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

Usage follows descent instead, since a space's memory is what its processes and
theirs use, whatever environment they keep. A test's daemon cleared
`SHOAL_SPACE` but still runs on the job's behalf. Inventories remember each
member by unique ID, so it keeps counting after launchd adopts it. A process
carrying another space's identity counts there, and one whose owner cannot be
read counts nowhere rather than in a guessed space. Stopping keeps to markers
and ties: a cleared environment is how a process such as a demo leaves its
execution.

## Leftovers

Use [process ancestry and space ties](../reference/daemon.md#what-belongs-to-a-space)
to find detached descendants. A cleared or hidden environment can hide a
marker, while a terminal server may serve several spaces. Never infer
permission to kill from a directory alone.

Report leftovers on discovery and leave them running. A restored agent
may still need its test server. A process working in the worktree counts
as use during automatic cleanup. A binary built there but running elsewhere can be stopped on
removal. CI jobs clean up their leftovers at exit and log what they stop.

## Configured commands

Resolve [configured commands](../reference/run.md) at launch and pass
extra arguments literally. Run them through the tracked wrapper.

The [worktree selection](cli.md#targets) fixes the workspace for command
configuration, memory admission, execution and CI attestation. For a
direct command the CLI also passes the canonical process directory when
the selected worktree contains it. For an explicit selection the daemon
checks that the innermost match is that workspace. The wrapper keeps the
directory separate from the root used for workspace variables. It uses
the same directory for each retry and for commands that share an outer
admission. If the directory disappears, spawning fails.

`shoal edit` runs through the same wrapper. The editor thus gets the
workspace's scope and port variables, and counts as activity. For a worktree
opened through [space 0](spaces.md#space-0) or a chat, the CLI starts the
editor itself. Space 0 has no scope, ports or idle cleanup for a tracked
execution to serve, and a chat runs only its agent.

## Commands that wait for memory

Obtain [memory admission](queue.md#memory-admission) before registering
a run. Keep admission on its own connection so waiting cannot delay an
update. Preserve the run flag even for nested commands sharing admission.
[Command ownership](queue.md#who-owns-a-command) determines whether the
caller stays attached or a separate runner keeps the output and result.

Sample the work scope or, without a scope, the process tree more often
than the daemon samples the machine. Short peaks affect the next estimate.
Count swapped memory too. A shared Linux control group can attribute
another process's OOM kill to the run, which raises the estimate.

After a protection stop, report the interrupted execution and seek fresh
admission with the higher estimate. Pressure from other work can subside,
so there is no retry count. **Never retry beside a survivor.** If the
daemon cannot verify that the previous run ended, exit unsuccessfully
to avoid concurrent writes to the same outputs.

After a restart a waiting command queues again. A running command can
recover admission immediately only from its recorded wrapper. Otherwise
a caller could bypass the `skip_queue` permission. If the command ends
during recovery, still report completion when the daemon returns within
the [reattachment window](../reference/daemon.md#reattach-to-the-next-daemon).

A shutdown that ends the machine's work ends the waiting commands before
the system's signals do, so none ends as an ordinary failure. Each sends
its command line, and the handed run its runner runs, to the daemon. The
daemon keeps the command as a stopped command and ends the run in one
write. The command then exits as a command its stop ended does.
