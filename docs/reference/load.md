# Overload protection and stops

| Goal | Command for space 3 |
| --- | --- |
| Cancel a turn and leave the agent running | [`shoal interrupt 3`](#interrupt-a-turn) |
| Stop work until explicitly resumed | [`shoal stop 3`](#shoal-stop) |
| Reload a running agent after its turn | [`shoal restart 3`](#shoal-restart) |
| Clear a running agent's context | [`shoal restart 3 --fresh`](#conversation-and-prompt) |
| Continue interrupted or stopped work | [`shoal resume 3`](#shoal-resume) |
| Forget saved work without removing files | [`shoal restore --discard-agent 3`](#discard-a-stopped-agent) |

After an unexpected stop, read the alert and `shoal log` for the reason.
Check [the queue](queue.md) before starting another agent. Shoal may
already be waiting to restore the session.

## Protection

Set [overload thresholds](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#overload)
and apply them with `shoal config reload`. Shoal can stop work for memory
pressure or low disk space. CPU, disk I/O and GPU contention alone never
trigger a stop. A failed reading resets its timer and cannot trigger a stop.
The OS can still kill processes.

### Memory pressure

Linux reacts immediately to RAM usage above `memory.used_percent` or to
sustained stalls above `memory.stall_percent` for `memory.sustained_seconds`.
The stall reading measures the share of the last ten seconds when every
task stalled on memory. macOS uses native critical pressure.

Stall counts only while memory is short: the kernel evicts some because it
runs out, and either memory in use is past `recovery.memory_used_percent` or
most of what it evicts is soon read back from disk. Other stall neither stops
work nor holds new work. Examples are a backup that fills the
page cache, memory compaction, and a program outside Shoal at a memory cap of
its own. This applies at every `load`. If a reading is missing, all stall
counts.

When a program outside Shoal makes the whole machine short, Shoal can stop
its own work to relieve it, at every `load`, even if that work does not stall.

The daemon log gives the readings, swap activity and work usage against its
limit, and says why it counts a stall or calls it harmless.

### Overruns

If builds exceed planned memory, Shoal may wait for them to finish while
holding new starts. The default allowance uses free disk swap. `light`
allows none, `balanced` allows half for two minutes and `full` allows all
for ten minutes. Zram provides no allowance. Override the size or duration
with `memory.overrun_gib` or `memory.overrun_minutes`.

On Linux, Shoal measures whether builds that share memory through swap get more
done together than in turn. While they do, `full` waits past its ten minutes.
Setting `memory.overrun_minutes` ends the wait at that time regardless. `full`
also starts builds that need swap, unless the running ones keep reading swapped
memory back or such overlaps recently slowed work on this machine.

The daemon log says after each overrun whether sharing memory helped, and at
what pace the builds ran.

Shoal waits for builds predicted to end, or giving back jobserver tokens.
A run without a predicted end, or past it, gets no allowance, except when
only Shoal's work has passed its stop level against a
[memory limit](#memory-limit) the kernel enforces, on a machine without zram.
The kernel then moves what the work holds past the limit to swap, so the
work keeps the allowance's size, whatever its duration, until swap fills it
or full stall passes its stop level. It stops sooner where less free swap is
left than the share of the limit that `memory.used_percent` keeps free.

If the allowance runs out, full stall is too high or waiting cannot free
enough, Shoal can pause or stop work. Among comparable builds it tries to
free enough while losing the least work.

### Stop order

Shoal stops gate runs first. It generally takes lower [priority and
tier](queue.md#queue-order) first, then uses this order within a band.

1. Idle agents.
2. Paused commands.
3. Commands and seed builds, normally newest first.
4. Demos, newest first.
5. Working agents.

CI jobs come last. Agents below a coordinator stop before it. Shoal waits
for a cooldown and samples again between memory stops.

### What a stop must free

Commands and seed builds must hold at least 64 MiB. For demos and heavy
agents Shoal checks the space's processes against that threshold and
includes spaces with missing samples. A light agent only stops as part of
another stop. CI jobs always qualify.

### Leases of asleep agents

Before stopping an agent or CI job, Shoal releases [sleepers' simulators
and containers](resources.md#leases-while-asleep) one at a time, lowest
rank first.

### Protection stops

Check `agent_stopped` for the reason, execution ID and whether you need
`shoal resume`. Shoal saves the agent before signalling its wrapper and
checks for surviving background processes. The workspace stays.

### Idle agents

An agent counts as idle only after a reported turn end with no active
subagent or process outside its group. Without turn reports Shoal assumes
it was working.

### Stopped CI jobs

Check the workspace log. On Forgejo the stopped job normally appears
cancelled. On Forgejo 17 or newer Shoal can request a retry before the run
ends. Dependent jobs can restart too. On GitHub the job appears failed
and retry waits for the run to finish. Shoal checks for an existing retry
and reports `runner_failed` if still unsuccessful after a day. A stop
before the machine's runner took its job leaves the job waiting for any
runner, and Shoal records no retry.

### OOM scores

On Linux Shoal adjusts kernel OOM scores to favour stopping lower-ranked
work. Process size also matters. Killing one process in a CI job's scope
ends the job.

## Warnings

Warnings reach you and every running agent, once each until the load drops.
Memory must stay at its recovery level for `recovery.sustained_seconds`, CPU
below its warning level for `warning.cpu_sustained_seconds`, and disk space a
quarter above its warning level before a return warns again. Reduce
concurrent work and check the reported threshold. A disk warning can also
[delay new work](queue.md#readings-and-disk).

## Work slice

Linux groups agent and task scopes under `shoal-work.slice`. The daemon
runs outside it. Under contention the daemon gets priority over agents,
which get priority over tasks.

### Priorities

Use [shoal run](run.md) for builds. A direct tool call inherits agent
priority. Task commands normally run at nice 10 and low I/O priority.
Without scopes, nice and I/O policy alone determine preference. Linux disk
priority depends on BFQ or a delegated I/O controller.

### Memory limit

On Linux `memory_limit` sets the work slice's throttling point. The hard
cap is 5% higher. Past the throttling point the kernel moves the work's
memory to swap. Protection counts that swap toward the limit, and past its
stop level gives the work the [overrun allowance](#overruns). Work running
outside the slice, such as in a container, or beside zram gets the allowance
only for predicted ends. Use `"none"` to remove the default limit. Reload config
to apply a change. Admission and protection check both host and work
pressure. If a required reading fails, starts can wait even when the
host has free memory. See [memory accounting](../design/protection.md#work-usage).

## Disk space

Disk protection reads the space available to unprivileged processes on each
filesystem that holds workspaces or daemon state. A filesystem whose reading
fails is skipped, so protection removes and stops nothing there. No agent
restores until every reading succeeds.

### Disk cleanup

Below `disk.reset_free_gib` (48 GiB by default), the daemon runs step 3
on that filesystem. Below `disk.cleanup_free_gib` (5 GiB by default),
it runs the full sequence in order.

1. It deletes the copies of [files](files.md) fetched from other machines that
   nobody changed since.
2. It deletes the Xcode data that removing a workspace of a repository using
   the [`xcode` preset](setup.md#build-tool-presets) deletes, for every
   worktree in the repository's directory that no longer exists.
3. It retries deleting old outputs from previous resets and checks free
   space again. If space remains low, it deletes the warmed caches'
   [kept snapshots](setup.md#kept-snapshots). If space still remains low, it
   [resets workspaces’ build outputs](removal.md#build-outputs) to
   their caches' snapshots, largest estimated gain first. Each reset must offer at least
   1 GiB. The daemon waits for deletion and checks free space after each
   reset. It stops resetting at `disk.reset_free_gib`.
4. It removes the workspaces that idle cleanup would remove, without waiting
   for their idle delay. A repository with idle cleanup disabled keeps its
   workspaces.
5. It deletes the [CI cache](ci.md#cache) entries that jobs restored least
   recently, across repositories, until enough space is available.
6. It empties the [shared caches](setup.md#shared-caches) that nothing uses.
7. It deletes the [files](files.md) kept for removed spaces, oldest first,
   until enough space is available. Each deletion records a `results_deleted`
   alert.

Steps 4 to 6 stop at `disk.cleanup_free_gib`. Each reset records the
`disk_space` cause in the space log and alerts the agent without waking it.
One `disk_outputs_reset` alert per pass lists the workspaces and the total
estimated savings for resets whose deletion finished. The daemon logs
failed deletions separately. Removals record `workspace_removed` alerts and the
`disk_space` event cause. A pass that cannot free enough space retries
after 30 seconds. A drop from the reset level into full cleanup starts
full cleanup immediately.

### Disk stops

If space remains below `disk.stop_free_gib` after cleanup, Shoal stops
agents after their descendants and stops other tracked executions,
including new ones. A failed cleanup does not prevent these stops.

It sends `agent_stopped` alerts as memory protection does, or `stop_failed`
when a stop fails. Once running `shoal run` commands exit, the next pass
can reset their outputs. Agents [restore](#automatic-restore) once every monitored
filesystem has `disk.cleanup_free_gib` available again, even when the full
disk kept Shoal from recording their stops. Only `shoal stop` cancels such a
restore. If cleanup cannot free enough space, for example when no compatible
seed exists, free disk space. The agents then restore on their own, and
`shoal resume` lists the stopped commands.

Until space recovers, an agent start that bypasses the queue, such as
`shoal resume --focus`, is refused, since the stop would end the agent at
once. The agent stays stopped, and `shoal resume` without `--focus` queues it
to start once space recovers.

## Restore commands

Shoal uses the tool's [resume_command](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
or built-in session resume arguments. If the reported transcript is absent
on this machine, it can start a fresh session. Interrupted agents receive
a continuation prompt explaining the stop. Idle agents wait for updates.
A custom command receives the prompt in `{prompt}`. Shoal never replays
the original task prompt.

## Automatic restore

After memory pressure, expect one restore at a time through the
[queue](queue.md#restores), each after a fresh healthy interval. On Linux
both usage and the last minute's stall of some task must recover. Every
monitored filesystem must have at least `disk.cleanup_free_gib` free.
Changing overload settings restarts the interval.

An idle agent usually waits for an update. Check the alert if a restore
command is missing or recovery was disabled. Use `shoal resume` for saved
work left stopped. A `recovery_blocked` alert means Shoal cannot yet
prove the previous processes exited. Check [unknown executions](#unknown-executions)
before retrying.

## `shoal stop`

`shoal stop 3` stops tracked agents and commands in space 3 and its
descendants. Use `--skip-children` for that space alone. Readers of a
worktree are separate. `--all` acts across eligible spaces and reports
partial failures.

The files stay. [Agent leases](resources.md#who-holds-a-lease) can end.
A manual stop cancels automatic restore. A launch still waiting to start
has no session to resume. A launch already starting can proceed.

Shoal saves UTF-8 arguments of stopped `shoal run` commands for reporting
only. Check what finished before rerunning them.

### Executions whose wrapper is gone

For an execution whose wrapper is gone, `shoal stop <workspace>` stops the
processes it verifies as the execution's. It forgets the record once nothing
of the execution is visible. Processes it cannot verify or read fail the stop
with their PIDs, for you to check and stop yourself.

Shoal cannot prove that an execution whose launch it never recorded has
ended, even then. `shoal stop` asks you to confirm that it did, and `--yes`
confirms without asking. A scoped process confirms only for the spaces its
scope reaches. For several spaces Shoal reports a failure wherever
confirmation is required and `--yes` is absent.

## Signals and shutdown

### Signals to an agent

Closing a terminal, logging out or shutting down can send SIGHUP or
SIGTERM to the wrapper or agent. Shoal saves interrupted work. A SIGKILL
of the agent itself can also leave saved work despite exit status 137.
Check [the log](log.md) for the signal or an OOM kill.

After execution ends, [the queue](queue.md#restores) can bring agents
back even after reboot. To keep them down, run `shoal stop --all` first.

An agent the OOM killer ended also waits for memory to recover. Killed again
before it finishes a turn, it waits out a delay as well, 5 minutes after the
second kill and doubling with each further one, up to 2 hours. `shoal list`
and the space's `session` section show it asleep with its kills and when it next tries, such
as `OOM-killed 3 times; wakes once memory recovers after 16:40`. Its first
message says the OOM killer ended it. `shoal resume` restores it at once.

### System shutdown

On Linux Shoal uses logind's bounded shutdown delay to stop work and
save agents. Check `system_shutdown` for recovery instructions,
`stop_failed` for incomplete stops and `environment_problem` for a
refused lock. A [daemon signal](daemon.md#signals) follows the same
path and reports `daemon_stopped`. A [hub](network.md#shutdown) can
continue work elsewhere if the machine stays away.

Working agents normally continue after reboot. Idle agents wait for an
update. Done assignments and sessions needing a picker require manual
resume. Other commands end. A `shoal run` command that waits for memory ends
with exit code 143, and `shoal resume` lists it with the stopped commands.

## Interrupt a turn

`shoal interrupt 3` sends the agent's interrupt key through its terminal
host. The agent, background shells and subagents stay running. Until the
next turn, `shoal resume 3` sends a continuation message. Shoal checks
all selections first. An unsupported key or host can prevent interruption.

## `shoal restart`

```sh
shoal restart 3                 # Once its turn ends, in a new terminal
shoal restart 3 --now           # Interrupt its turn
shoal restart 3 --fresh         # Start a new session
shoal restart 3 --fresh --prompt "Check disk usage"  # With a new task
shoal restart 3 --in-place      # In the same terminal
shoal restart --all --sequential  # Every agent on this machine, one at a time
shoal restart 3 --cancel        # Cancel a pending restart
```

A restart continues the agent's session, normally in a new terminal. It keeps
the heavy slot and running commands. `--in-place` reuses the terminal.
Without a space, an agent restarts itself.

### When an agent restarts

An idle agent restarts at once. During a turn the restart is pending until the
turn ends, also while the agent waits for input or hangs, and across daemon
restarts. The command returns at once and says what the restart waits for.
`shoal list` shows pending restarts.

- `--now` interrupts the turn instead. Shoal never does so on its own.
- `--sequential` brings agents back one at a time per machine, each once its
  turn ended.
- `--cancel` drops a pending restart with all its options.

An agent whose tool does not report when its turns end restarts only with
`--now`.

A newer request replaces the pending one and names the options it drops.
Only permission changes carry over, unless the newer request sets the same
key. For example, `shoal restart 3 --now` replaces a pending
`shoal restart 3 --fresh --prompt "Check disk usage"`: it resumes the
conversation at once, without the prompt.

### Conversation and prompt

| Options | Conversation | First message |
| --- | --- | --- |
| None | Continues | The continuation of an interrupted turn, if any |
| `--prompt` | Continues | The prompt |
| `--fresh` | New | None |
| `--fresh --prompt` | New | The prompt |

Pending alerts and messages arrive in each case. A fresh agent without a prompt
or pending work waits for the next one. `--prompt -` reads the prompt from
standard input.

`--fresh` keeps everything of the space but the conversation: its agent, mode,
permissions, worktree, links, threads, watches and files. The new session gets
the space's guidance and its mode's rules, not the original task. Later resumes
continue the new session. [`shoal view 3/sessions`](workspaces.md#the-session-section)
still lists the transcript of the earlier one.

`--fresh` needs no command to resume a session, only an agent Shoal can start.
Shoal checks that before it stops the agent. If the new session then fails to
start, `shoal resume` starts it with the same prompt.

### Select agents

- A named space is restarted on whichever [joined machine](network.md) runs it.
- `--all` selects every space of this machine that the caller's scope reaches,
  but its own. A space it only reads is left out.
- `--machine <number, name or ID>`, repeatable, selects every space of that machine
  instead. It skips an offline machine and names it.
- `--agent <name>` selects only the agents of that name, on any machine.

### Agents it does not restart

- An agent without a command to resume its session is skipped. `--fresh`
  restarts it in a new session.
- An execution whose wrapper is gone is skipped. It is left to `shoal stop` and
  `shoal resume`.
- An agent that protection stopped waits for its restore and is left out. A
  named space whose only agent waits is reported with why it stopped, and that
  `shoal queue start` restores it now.
- An agent that does not start again, as when no terminal host can open its
  new place, stays stopped for `shoal resume`, with the permissions
  `--permission` gave it. The exit status is 1.

An agent whose stopped processes do not exit is reported as pending, with their
PIDs and the command that ends them. It restarts once they exit, unless
`shoal stop` cancels it.

## `shoal resume`

```sh
shoal resume 3                  # Queue the restore of the space's agent
shoal resume                    # The current workspace, else a picker
shoal resume --all              # Every space whose assignment is not done
shoal resume 3 --now            # Start it now, regardless of the limits
shoal resume 3 --focus          # Restore one agent in this terminal
```

Resume queues saved agents for [admission](queue.md). Name a space or use
`--execution` to select a saved execution. With no space Shoal uses the
current workspace when possible, otherwise a picker or listing. `--all`
skips done and removed spaces. For a removed space use [shoal restore](removal.md#restore-a-removed-space).

`--now` bypasses admission limits. `--focus` restores one agent immediately
in this terminal, useful when no background host is available. Both still
require proof that the old processes stopped, and both wait out
[disk stops](#disk-stops).

The queue starts the agent's turn with the messages people and agents sent it
while it was stopped, with or without `--wake`. An agent that stopped between
turns and has no message opens idle, so send one to give it work. A message
sent after the resume and before the agent's first turn starts that turn too,
within a few minutes of the agent opening idle.

### Failed setups and launches

A workspace whose setup failed, or never started, is refused. The refusal names
`shoal setup <space>`, which retries the setup, creating the worktree first
when that failed too. The agent waiting for it in the queue then starts as the
queue admits it. A workspace whose preparation
[waits](queue.md#preparations-that-wait) for blockers or disk space is refused
too, naming what it waits for.

A named space whose agent's launch [failed to start](queue.md#failed-starts) queues that
launch again exactly as it was, with its task, prompt and permissions. It
starts as the queue admits it, or at once with `--now`.

### Last sessions

An agent leaves a last session when `shoal stop` stops it, or when it exits on
its own, such as when you quit it. A workspace keeps one per agent. The next
new agent started there, or `shoal done`, replaces them. Unlike stopped work,
last sessions use no heavy slot and never delay cleanup.

A workspace without stopped agents continues its last sessions at once when
resumed by itself, or only the `--execution` one. It places them as `--now`
places an agent.

### Stopped commands in a restore

The restored agent's prompt lists the stopped commands and asks it to rerun the
ones still needed. An agent stopped between turns gets them as its prompt on
their own. Built-in agents receive the prompt as their prompt argument, and
resume commands through `{prompt}`.

When no agent was stopped, or no agent restores, `shoal resume` prints the
commands as `shoal run` commands. Either way, they are reported once.

### Done spaces

`--all` leaves out a done space. Its agent restores only when its space is
named. Restoring it says the work is not finished, so it withdraws the space's
completion, as `shoal done --undo` does. A later protection stop then restores
the agent on its own. Shoal's own restores and restarts keep the completion.

### Permissions

For restart or resume, repeat `--permission KEY=VALUE` to change persistent
overrides. Use `KEY=mode` to drop one. Unmentioned keys stay set. You
cannot grant permissions you lack or change them while continuing an
interrupted turn.

## Discard a stopped agent

```sh
shoal restore --discard-agent 3     # Discard the space's stopped agent
```

`shoal restore --discard-agent [space...]` discards each space's stopped
agent, last sessions, stopped commands and failed launch. `--all` selects every
space, and `--execution` one execution. Without a space, it selects as
`shoal resume` does.

It launches nothing and touches no files, branch or worktree. Normal idle
cleanup then applies to the space again. An agent whose wrapper waits to
restore it stays.

## Scoped processes

Within [scope](modes.md#permitted-actions), agents can manage other spaces
but cannot stop, restart or discard themselves. Immediate restores require
`skip_queue`. An agent can interrupt and continue turns only below itself.

## Unknown executions

A stopped agent's execution becomes unknown after a daemon restart, or after a
stop Shoal could not prove. The daemon forgets it once its wrapper has exited
and none of its processes remain. It keeps the agent's record for
`shoal resume`, which repeats the check for the execution it selects.

When processes survive, or Shoal cannot prove that none do, the execution
stays. A `recovery_blocked` alert names the problem. The daemon checks again
until they exit, or until `shoal stop` stops them.

An agent still running when its wrapper reattaches drops a protection stop that
never reached it. Unrelated executions may keep running.

If a wrapper vanished before launching a command, Shoal checks its PID
and birth time and verifies that no execution processes remain. Once the
record clears, retry a failed setup with `shoal setup`.

After a reboot, Shoal forgets the executions of the earlier boot. An agent
among them that saved nothing becomes a [last session](#last-sessions).

## Recovery records

Recovery records survive a daemon restart. They keep the workspace from idle
cleanup until the replacement process registers. Removal keeps them in its
[removal record](removal.md#removal-records).

A failed launch keeps its records. A later stop or overload creates a record
for the replacement execution.
