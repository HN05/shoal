# Sleep

This file says when Shoal puts an agent to sleep, what wakes it, and what
`shoal sleep` does. [Agent stops and restores](../design/agent-lifecycle.md)
gives the reasons.

## Asleep and stopped

An agent is asleep when Shoal stopped it on its own and will bring it back on
its own. It comes back through the [agent queue](queue.md#restores) once what it waits
for arrives. These stops put an agent to sleep:

- [overload and disk protection](load.md),
- an [idle stop](#idle-sleep),
- a blocked space,
- a SIGHUP, SIGTERM or SIGKILL Shoal did not send that ended the agent's
  session or killed the agent, the OOM killer's included,
- its machine crashing, losing power or never waking from a suspend,
- [making room](#making-room) for queued work.

An agent that `shoal stop` stopped, or that quit on its own, exiting with a
status of its own, is stopped instead. So is one that crashed, such as with
SIGSEGV, or that the keys of its terminal ended with SIGINT or SIGQUIT. It stays down until `shoal resume`.

An asleep agent [keeps its leases](resources.md#leases-while-asleep).

A restore resumes the session from the agent's launch arguments. What you
changed inside the session does not carry over, such as a permission mode
switched with Shift-Tab, approvals given for the session or a `/model` switch.

## Asleep in lists and sessions

`shoal list` shows an asleep agent's space as `asleep`, and the
[inbox](workspaces.md#inbox) lists it. The space's `session` section adds
two lines:

- `asleep` says why the agent sleeps and what wakes it. It names
  `shoal attach` and `shoal queue start`, which wake it now.
  Once an update arrives, `asleep` names what still holds back the
  [restore](queue.md#restores-that-wait-for-an-update), for example
  `An update arrived; held back: machine.max_heavy_agents`. For other
  wakes it says `due to wake` and names the hold.
- `keeps` lists the leases the agent keeps. Each simulator or containers lease
  shows when Shoal stops it, such as
  `simulator default (until 14:30), resource signing`.

With `--json`, the section gives `asleep` with its `cause`, a value with its `kind`
such as `idle_sleep`, `between_turns` when the agent stopped idle,
`oom_kills` with the kills and the end of their backoff once the OOM killer
ended it, `keeps` and, once its restore is due and held back, `held` with
the same reason as the queue entry's `wait.held_by`. Each entry of `keeps` has its `kind`, `name` and
`until`.

## The sleep screen

An asleep agent's wrapper may wait in a terminal for its restore. That
terminal keeps what the agent last showed. Below it, a block says what wakes
the agent and why it sleeps. The wrapper ignores every key but these:

- Enter wakes the agent there, as `shoal queue start` does, once its processes
  have stopped.
- Ctrl-C stops the wait and leaves the agent stopped for `shoal resume`.

Closing the terminal, or ending its session, leaves the restore to the agent
queue, which restores the agent elsewhere.

## Idle sleep

An [idle](agents.md#agent-state) heavy agent, a workspace's or a chat's,
sleeps once it has waited for you:

- When you are not [engaged](#engagement) with it, it waits a few seconds
  after its turn ends.
- When you are engaged with it, it waits twice your
  [reply time](#reply-time). The wait counts from the later of the turn's end
  and your last interaction. It lasts at least those few seconds and at most
  [`[sleep] max_wait_minutes`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#sleep).
  Before you have come back to any agent, you have no reply time, and it
  waits `max_wait_minutes`.

An agent sleeps only when it is idle, has a restore command, and runs no
subagent and no process outside its process group. A
[light](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
agent keeps running. `[sleep] enabled = false` keeps every idle agent running.
The prompt cache does not change when an agent sleeps.

The idle stop saves the agent as [overload protection](load.md#protection-stops) does and
records an `agent_stopped` entry in the space's [log](log.md). It alerts the
coordinator, or you, only when nothing the space waits on will restore the
agent, as [Agent stops and exits](alerts.md#agent-stops-and-exits) says. An
update for the agent restores it, even when its assignment is done and
whatever `[machine.overload.recovery]` says.

### Updates due soon

An idle agent keeps running while an update its space waits for is predicted
within 5 minutes, and sleeps once that prediction passes. Shoal predicts when:

- a `shoal run` command of the space ends. A running command takes its
  expected duration less the time it has run. A queued one takes its expected
  duration from the start admission booked for it, or from now when nothing
  holds it.
- a CI run of a PR the space links ends, from the run's jobs that this
  machine's runner queued or runs. Each job takes its expected duration from
  its start. A waiting job starts when admission booked it, and one that
  admission let start, now. The run ends with its last job.

Shoal predicts no arrival for reviews, comments and other activity. Nor does
it for a paused command, a queued command or CI job without a booking, a
command or job whose duration Shoal never measured, or one that ran past its
expected duration. Such a wait keeps no agent running. An agent that ran
`shoal sleep` sleeps as it asked. [Making room](#making-room) and
[protection](load.md#protection-stops) still stop an agent an update keeps
running.

### Interaction

You interact with an agent when you:

- press a key it reads in its terminal. Its wrapper tells this by the
  terminal's access time and leaves out the keys Shoal types itself.
- submit a prompt to it or send it a message.
- run `shoal attach` to its space, `shoal resume`, `shoal restart` or
  `shoal start --in` for it.
- follow its session in an app.
- start its queued restore, or press Enter on its sleep screen.

Each counts from any machine or device of the network. The same commands from an
agent, such as a coordinator, are not your interaction. Nor are updates,
Shoal's alerts and idle wakes. A terminal that shows the agent plays no part.

### Engagement

You are engaged with an agent once you have interacted with it since its turn
before the last ended. A turn whose wait passes without you ends your
engagement.

### Reply time

Your reply time for a space is the average time from a turn's end to your
first interaction after it. It covers the space's last turns you were engaged
with, each counted at most as long as the longest wait. A space without such a
turn takes your average over every space.

## Making room

Shoal puts an idle agent to sleep to make room for queued work:

- for memory, when work of a higher priority or tier takes its memory, as
  [Memory and rank](queue.md#memory-and-rank) says, and
- for a heavy slot.

While an entry waits for a heavy slot, Shoal takes the waiting entries in
queue order. For each, it puts to sleep the first idle agent in the
[stop order](load.md#stop-order) that:

- has no running agent below it,
- has a priority no higher than the entry's,
- belongs to the entry's repository, when that repository's
  `agents.max_heavy_running` holds the entry back,
- holds a heavy slot. A done space's agent holds none.

This reaches an agent still waiting for you, once it has idled those first
seconds, and one that `[sleep]` keeps running. An agent you are engaged with
keeps running, and so does a light agent. An agent woken from sleep works its
turn before it can sleep again.

## Agent timers

An agent's own timers end when Shoal stops it. Shoal refuses the timer tools
of the Claude Code agents it launches, `ScheduleWakeup`, `CronCreate` and
`CronDelete`, also in a `/loop`. The refusal names
[the timer Shoal keeps](#sleep-timer).

## Idle wakes

Updates wake an agent, and idle wakes back them up. Shoal sends an
[alert](alerts.md) to an agent that has stayed [idle](agents.md#agent-state)
as long as its mode's
[`idle_wake_minutes`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules).
[Modes](modes.md#modes) gives the value each built-in mode sets. A
`worker` agent idle for 60 minutes gets this alert:

> You have been idle for 60 minutes. Continue your work if any remains;
> otherwise run `shoal sleep`.

The period counts from the end of the agent's last turn. An agent that stays
idle gets another wake after each further period. Waiting threads and pending
approvals do not pause the count. Shoal never wakes the agent of a
[done](completion.md#assignment-completion) space.

## `shoal sleep`

```sh
shoal sleep                 # Asleep from the end of the turn until the next
shoal sleep --after-each-turn  # Back to sleep after every turn until --undo
shoal sleep s12 --manual      # Queue updates until explicit undo
shoal sleep s12 --manual --interrupt  # Also interrupt the current turn
shoal sleep --for 20m -- "Check whether CI finished"   # Also a timer; or --until 14:30
shoal sleep --undo [space]  # End sleep and cancel any outstanding timer
```

An agent with nothing to do until something arrives runs `shoal sleep`. From
the end of its turn, it sleeps and gets no idle wakes. Shoal stops a heavy one
as it stops any [idle agent](#idle-sleep).

A plain `shoal sleep` lasts until the agent's next turn starts, by an update,
a message or you. A permission prompt in the turn that slept does not end it.

`--after-each-turn` puts the agent back to sleep after every turn, through restarts
and restores, until `shoal sleep --undo`.

For either of these modes, `--undo` wakes an asleep agent. Its restore
then waits only for its turn in the agent queue.

`--manual` lets the current turn finish. Add `--interrupt` to interrupt
that turn. A scoped caller can interrupt only agents below its own space.
Shoal immediately queues messages and updates from every source,
including the user and timers. You can still read the chat and compose
messages. Neither a wake request nor a restart ends manual sleep.

Only `--undo` ends manual sleep. Anyone who controls the space can run it,
including the agent itself. Shoal cancels any outstanding timer and keeps
messages from timers that already fired. If any pending update would wake
the agent, Shoal wakes it once for the batch. Otherwise the agent stays
idle and receives passive updates on its next activity.

You or a coordinator can run each of these for a space below. `shoal list`
shows a sleeping idle agent as `asleep`, and the space's `session` section adds
a `sleep` line. With `--json`, `sleep` is `turn`, `permanent` for
`--after-each-turn`, or `manual`. `shoal sleep --json` gives the target name
in `space` and its selector number in `number`.

### Sleep timer

`--for` takes a length, such as `20m` or `1h30m`. `--until` takes a time,
`HH:MM`, and means the next time the local clock shows it. Either sets the
space's timer and replaces the one it had.

When the timer is due, Shoal sends the agent the text after `--` as an
[alert](alerts.md). Without text, the alert says only that the timer fired.
Outside manual sleep, the alert reaches an awake agent through its hooks and restores an asleep one.
An update or message that comes first wakes the agent and leaves the timer
set.

The timer lasts through agent stops, restores and daemon restarts. It ends when
it fires, when `shoal sleep --undo` cancels it, or when the space is
[done](completion.md#assignment-completion) or removed. A timer never repeats:
a loop sets its next timer at the end of each turn.

The `sleep` line of the `session` section says when the timer fires, and `--json`
gives it as `wake_at`.
