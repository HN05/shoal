# Sleep

Use `shoal sleep` to wait for work. Use `shoal stop` to leave an agent
stopped until you resume it. To see why space 12 is waiting, run
`shoal view s12/sessions`.

## `shoal sleep`

```sh
shoal sleep
shoal sleep --after-each-turn
shoal sleep s12 --manual
shoal sleep s12 --manual --interrupt
shoal sleep s12 --undo
```

| Option | When work resumes |
|---|---|
| No option | After this turn, the next message, update or timer can start a turn. A permission prompt during this turn doesn't count. |
| `--after-each-turn` | Same wake rules after every turn, even across restores and restarts, until `--undo`. |
| `--manual` | Hold all messages and updates immediately, including yours and timer alerts. Only `--undo` releases them. |

All three suppress periodic [idle wakes](#idle-wakes). A heavy agent can
stop to save capacity. A light one can remain running.

Manual sleep lets the current turn finish. Add `--interrupt` to end it.
A scoped caller can interrupt only agents below its space. You can read
and compose messages during manual sleep. Attaching or restarting cannot
release the hold.

Anyone controlling the space can undo sleep. After manual sleep, one
waking update wakes the agent for the whole batch. Passive updates alone
wait for its next activity. For other sleep modes, undo requests a wake
through the queue.

### Sleep timer

```sh
shoal sleep --for 20m -- "Check whether CI finished"
shoal sleep --until 14:30
```

Choose a duration such as `1h30m` or the next occurrence of a local
24-hour time. Each space has one timer. Setting another replaces it.
When due, it sends the text after `--` as an [alert](alerts.md), or a
notice that the timer fired.

An earlier message can wake the agent without cancelling the timer.
It survives stops and restarts. It ends on firing, `--undo`, completion
or removal. Undo keeps alerts already sent. For a loop, set a new timer
each turn.

## Asleep and stopped

An **asleep** agent keeps its [leases](resources.md#leases-while-asleep)
and has a queued restore. Causes include [protection](load.md), idle
sleep, blockers, making room, machine failure and unexpected SIGHUP,
SIGTERM or SIGKILL, including an OOM kill.

A **stopped** agent needs `shoal resume`. This includes manual stops,
voluntary exits, terminal SIGINT or SIGQUIT and crashes such as SIGSEGV.

Restores use launch arguments. Session-only approvals, permission mode
changes and `/model` switches can be lost.

## Asleep in lists and sessions

Check `shoal list` or the [inbox](workspaces.md#inbox), then inspect the
space's session.

- `asleep` explains the cause and wake condition. After an update it
  shows any remaining [queue hold](queue.md#restores-that-wait-for-an-update).
  Check `oom_kills` in JSON for repeated kills and backoff.
- `keeps` lists leases and any expiry times.
- `sleep` shows an explicit sleep request. JSON uses `turn`, `permanent`
  or `manual` and gives a timer deadline as `wake_at`.

For ordinary sleep, use `shoal attach s12` or `shoal queue start s12`
to request a wake. For manual sleep, use `shoal sleep s12 --undo`.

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

After a Shoal upgrade, an idle [ACP agent](agents.md#acp-agents) without a
restore command also sleeps once an update is due that its older wrapper cannot
read. The agent queue restores it for that update.

The idle stop saves the agent as [overload protection](load.md#protection-stops) does and
records an `agent_stopped` entry in the space's [log](log.md). It alerts the
coordinator, or you, only when nothing the space waits on will restore the
agent or its last restore started no turn, as [Agent stops and exits](alerts.md#agent-stops-and-exits) says. An
update for the agent restores it, even when its assignment is done and
whatever `[machine.overload.recovery]` says.

### Updates due soon

Shoal can defer idle sleep for a result expected within five minutes.
It estimates the end of a space's `shoal run` or a linked PR's CI run
from measured durations and actual or booked starts on this machine.
The last job determines the CI estimate.

Reviews, comments, paused work, unmeasured durations and expired
predictions give no estimate. The exception doesn't prevent explicit
sleep, [making room](#making-room) or [protection](load.md#protection-stops).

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

- for memory, when a build of a higher priority or tier takes its memory, as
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

A mode's [idle wake interval](modes.md#modes) sends a reminder after
each period of inactivity since the last turn ended. A worker defaults
to 60 minutes. Pending approvals and threads do not pause the clock.
Explicit sleep suppresses reminders and done spaces receive none.
