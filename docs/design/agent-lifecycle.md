# Agent stops and restores

Preserve the user's intent across three independent events. A turn can
end while its agent runs, an agent can stop while its wrapper waits, and
the daemon can restart while both survive. For commands see
[Sleep](../reference/sleep.md) and [protection stops](../reference/load.md).

## Asleep and stopped

An asleep agent has a pending restore. A stopped agent needs an explicit
resume. Stop descendants first for a manual stop. A sleeping parent can
leave children running because their reports can wake it.

### Why an agent stopped

Carry `EndCause` through the stop request, saved agent, restore and log.
Render it for people at the edge. Never parse the displayed reason.
A cancelled restore records the cancellation so the next reader knows
why automatic recovery ended.

Distinguish external loss from a deliberate exit or a repeatable crash.
SIGHUP, SIGTERM and SIGKILL can trigger recovery. Respect a host's
[confirmation of closure](terminals.md#closing-blocks-and-sessions),
terminal interrupts, exit statuses and crash signals. A killed compiler
alone says nothing about whether its agent should restart.

## Recovery records

Only the daemon writes saved work. Record the session ID with each hook
report and preserve the agent, mode, permission overrides and place while
it runs. That leaves enough information to reconcile an unreported exit
once the processes are proven gone. Leave ambiguous exits for manual
resume because the user may have quit.

Save `stopping` before sending the stop. Advance to `stopped` when the
wrapper confirms the pause, including on reattachment. If storage fails,
warn and keep protection active. Even a full disk must not prevent a
protective stop. A stop without a durable protection record can require
manual recovery.

### Where saved agents are recorded

Key saved agents, last sessions and stopped commands by execution in the
space. Keep transcripts in the tool's files. A restore [claims](daemon.md#claims)
its saved work and consumes it atomically with registration. A failed
attempt must leave work recoverable. Release abandoned claims on caller
exit or daemon startup and reject a second start for a consumed record.

### What restores a saved agent

Prefer the waiting wrapper when it can resume in place. If its terminal
disappears, the queue can restore elsewhere. A wrapper lost without
finishing leaves its restore to the queue as the daemon forgets its
execution, whether or not it had queued the restore yet. A restored
[Rex block](terminals.md#restored-blocks) handles its own restore.
The daemon decides which path owns recovery so two wrappers cannot resume
the same agent.

## Automatic restore

Derive the wait from the cause, turn state and current conditions.
A stop between turns normally waits for an update without occupying a
heavy slot. A mid-turn protection stop waits for load or disk recovery.
An update makes work due but does not guarantee [admission](queue.md).
Hold restores during [workspace updates](repositories.md#resetting-outputs).
If a reservation races admission, wait before verifying the worktree.

### OOM kills

Require memory recovery after an OOM kill. Repeated kills without a
completed turn add a delay starting at five minutes and doubling to two
hours. A completed turn resets it. This avoids a restart loop without
abandoning work. A newly woken agent must work a turn before sleeping
for idleness again.

### Done spaces

An explicit resume naming a done space
[withdraws completion](../reference/load.md#done-spaces). Commit the
withdrawal in the transaction that queues the restore, or that records the
agent a wrapper restored without the queue, so a crash cannot leave a restore
beside the completion it withdraws. A completion whose worktree cannot be
verified, or whose state refuses the withdrawal, stays, and the agent resumes
anyway. Automatic recovery and restarts preserve it. Distinguish a new idle
stop after completion from a pending restore cancelled by completion.

## What a restored agent is told

Prompt for continuation only after a mid-turn or unknown stop. Include
when and why it stopped and what background work ended. Report OOM even
between turns so the agent can adjust. Treat an interrupted turn as ended.
For a blocked space, explain remaining blockers alongside a waking alert
or tell the agent what cleared.

Never replay an arbitrary stopped command. Report its arguments once to
the restored agent or user. A resumed session already has the original
task, so deliver only the handoff and pending updates.

Record with the start of a queued restore whether it has something to start a
turn with, until the agent reports working. An idle stop that still finds the
record tells the coordinator that the restore started no turn. A restore that
had something to start one with alerts even in a space that waits, since a
later restore would fail the same way unseen. One without, such as after the
user only looked at the agent, stays quiet there.

### Which session restores

Use the session ID reported by that execution. A space's latest session
may belong to another agent. Carry the ID through a restore until a new
report replaces it so another early stop cannot lose it.

If a local transcript is known to be missing, launch afresh with the
mode and initial subject. Deliver pending alerts through the prompt hook
or [wake prompt](coordination.md#wake-prompts). If the tool's directory
cannot be located, try the saved session. ACP has its own
[resume protocol](agents.md#acp-agents).

## Waiting wrappers

Keep a waiting wrapper tracked across daemon restarts. A daemon
update waits for any outstanding stop to finish and for any admitted
restore to start its agent. It cannot wait for queue admission itself,
which may depend on a future message.

Reuse the pending restore for resume, attach and Enter on the sleep
screen. Accept Enter over the wrapper's own connection. The space's
daemon also handles failed launches and interrupted turns on resume.
Only terminal work such as focus belongs in the CLI.

## Idle sleep

Base the wait on the user's activity. A resumed session can reuse the
same cached history, so keeping the process alive saves no prompt cache.
Keep light agents running because restoring them saves little. Log each
idle stop but avoid waking a coordinator for one that pending work will
undo. See [idle sleep](../reference/sleep.md#idle-sleep) for thresholds.

### Interaction

Count user actions across machines. Exclude automation and keys Shoal
types, or an agent could keep itself engaged indefinitely. A visible
terminal alone gives no evidence of interaction.

### Updates due soon

A near-term build or CI result can make a stop and restore wasteful.
Use measured durations and admission estimates. Ignore expired estimates
so an overdue job cannot keep an agent awake forever.

### Making room

Treat [displacement](../reference/sleep.md#making-room) separately from
the idle timeout. Disabling idle sleep leaves capacity protection in
place. Check eligibility again before stopping an agent.

## Tools Shoal refuses

Shoal refuses the Claude Code tools that wait in, or keep state in, the
agent's own process, and names its own replacement. Shoal's stop ends what
such a tool keeps, and only someone attached to the agent's terminal sees what
it waits on. A hook refuses each before it runs, reading only the tool's name.
The tool stays in the model's list, so the refusal names the replacement just
when the model reaches for it.

- Claude Code's timer tools keep timers that end with the agent's stop. Their
  refusal names `shoal sleep`'s timer, which the model then uses, also in a
  `/loop` the user types.
- `AskUserQuestion` waits for an answer in a dialog inside its tool call. No
  turn ends while it waits, so alerts, idle stops and wakes wait too, and Quay
  cannot show it. Its refusal names a thread to the coordinator and
  `shoal ready`, and has the agent end its turn. The question then reaches the
  coordinator, the inbox and Quay as a thread.

Claude Code's own plan mode is separate from Shoal's plan space. Keep both of
Claude Code's plan tools available so a user who enters that mode can still
leave it through `ExitPlanMode`.

## Timers and `shoal sleep`

`shoal sleep` is the agent saying it has nothing to do until something arrives,
so it ends the agent's idle wakes. It also takes the agent's timer, since a
timer says the same until a time.

The space keeps one sleep mode. A new turn clears one-turn sleep.
Recurring sleep survives turns and restores. Manual sleep holds delivery
as soon as the daemon commits the mode, before any requested interrupt.
The recipient keeps the same unread messages and item cursors through
restarts. A hook checks the mode before returning updates. A wake or
restore that raced with sleep checks again when recording the turn or
starting the restore. If sleep begins while a daemon worker opens a terminal,
registration returns the restore to the queue.

Undo of manual sleep signals the existing delivery waits and agent queue.
They apply the usual wake rules to the whole backlog, so passive messages
alone wait for the next turn. The wake hook includes queued item activity
alongside waking messages within the normal response limit.

A space has one timer, and a new one replaces it. The daemon keeps it as state
through stops, restores and restarts. It lasts until it fires as an alert,
`--undo` cancels it, or the space is done or removed. A loop sets its next
timer each turn, so Shoal parses no recurring schedule.

## Turn state and stop races

Choose an idle stop against a specific turn number. Recheck that turn
and idleness in the transaction recording the stop. If a new turn won,
abandon the stop. If the stop won, leave the update for the restore.
Deliver the stop only after commit. Unknown turn state counts as working.

## Execution phases

| Phase | What recovery can rely on |
|---|---|
| `running` | A wrapper reports for the execution. |
| `stopping` | The recorded request can be sent again. |
| `finished`, `stopping_survivors`, `verifying` | The wrapper reported exit. Cleanup and proof of process death precede completion. |
| `unknown` | No wrapper currently reports. The record alone authorizes no signal. |

Start a new daemon with executions unknown. Reattachment restores the
connection. Resend an outstanding stop. A wrapper already exiting ignores
it and repeats its exit report. A saved pause proves a stop arrived.
A wrapper detached for an upgrade can keep running without a stop request.

### One decision per event

Keep connected transitions in [`decide`](../../crates/shoal-agents/src/executions/decide.rs).
Read records in one transaction. Combine them with connection state and
the event to return the next state and ordered steps. Feed each result
back as an event, including waits for process death and admission.
Reconstruct transient state from the wrapper's report and durable stop
request after reconnect.

### The exit

Record cleanup phases before stopping survivors and scanning. Commit the
outcome, completion and alert together before acknowledging the wrapper,
starting a replacement or running exit hooks. A crash before commit can
repeat cleanup. A crash after commit must leave the alert intact. A
restart launching its own replacement must not also requeue a restore.

When the store refuses that commit, the daemon closes the connection
without an acknowledgement and leaves the execution to reconciliation.
Its next pass marks the execution `unknown`, and retries while the store
refuses that too. Until then a reattaching wrapper hears no answer, so it
reattaches to the recorded stop and reports its exit again.

## Unknown executions

A record an earlier daemon left authorizes no signal. A reattaching wrapper
restores it. When its restore no longer waits, the daemon forgets it.

At startup, and whenever an execution becomes unknown, the daemon forgets an
unknown execution with a saved record once both of these hold:

- Its wrapper has exited and no process it owns survives.
- Its launch identity is complete, or its record reached `stopped`. The daemon
  clears a stopped child's identity only after it verifies the stop.

It rechecks a live wrapper when that wrapper exits. A wrapper that reattaches
with its command running discards a `stopping` record, since that stop never
arrived.

Survivors and incomplete evidence keep the execution. The daemon rechecks them
periodically, so it clears once they exit. They are the only outcome that
notifies. `shoal stop` names them, and a resume still reconciles the
executions it restores. Agent metadata is transient, so a restart cannot
select disconnected survivors.

### Executions of an earlier boot

An unknown execution whose wrapper, and child when recorded, ran in an earlier
boot needs no evidence. Restarting the machine ended its processes, while its
recorded process group may now name another's. The daemon forgets it and saves
its agent as a shutdown's stop does: with a request for the agent queue to
restore it, so the agent comes back as after a system shutdown. A record a stop
left half done gets the request too, so a crash in the middle of a shutdown
also comes back. An agent without a session to resume waits for
`shoal resume`. The daemon records each execution's agent name for this.

### Executions that never started

An unknown execution without a record, a recorded child or a process group
never started its command, such as a setup whose wrapper left first. The daemon
forgets it once no process at its wrapper's PID has the recorded birth and none
of its processes survives. It rechecks a live wrapper when that wrapper exits.

## Manual stop

Cancel pending launches under the same gate as registration so a start
cannot slip past the stop. Save recovery data until the wrapper confirms
the stop, then keep a last session. Repository moves keep stopped work
instead because the move will restart it.

## Last sessions

A voluntary exit before completion leaves a last session. It reserves no
heavy slot and does not prevent cleanup. If exit races a stop, require
a saved pause to classify it as stopped work. A restore consumes its own
last session. Starting a replacement supersedes previous sessions.

## Restart

Default to a new wrapper so the agent gets a fresh process tree. Save the
agent, prove its processes stopped, then cancel the old wrapper's restore.
Transfer its slot to an admitted start through the queue. Keep recovery
data for `shoal resume` if registration fails or cancellation wins.
With `--in-place`, resume in the same wrapper after the same proof.

Wait for the turn to end unless the request says `--now`, since a turn cut
short loses work the agent cannot see it lost. Never turn a wait into an
interruption, however long the turn hangs. Refuse to wait for an integration
that reports no turn ends. Check the turn again in the transaction that begins
the restart, so a turn that starts first runs to its end.

### Fresh restarts and prompts

A fresh restart and its prompt are a brief of the saved agent. Write it as the
restart settles, in the same transaction, and drop the saved session with it.
Every later start reads the saved agent, whether the restart's own, the
queue's or `shoal resume`, so none of them can continue the cleared
conversation. A restart that fails after it stopped the agent also leaves its
brief, as does an agent that exits before the stop reaches it.

Carry the brief to the new execution until the agent reports a session of its
own. A start that fails before then gives the prompt again, and one that fails
later resumes the new session. An agent whose integration reports no session
counts as told once it starts.

Without a prompt, start the session with no first message. Keep the watches of
the space as they were, since their pending activity is still news to the new
session, unlike at a launch that shows the item. Record the cleared session
apart from the saved agents, where only its transcript is read.

### The daemon owns restarts

Persist the target, options, requester and step as a space
[operation](daemon.md#operations-recorded-in-the-store). Check an agent
filter on the owning machine to avoid acting on stale listings. Keep
only waiting requests in memory. Route failures to the requester or user
if no request remains to answer.

The [restart model](../../crates/shoal-agents/specs/restarts.qnt) covers
these boundaries.

- `waiting` can still be cancelled before work begins. A newer request
  replaces all its options but the permission changes, which merge by key.
- Record `begun` before sending the stop. Retry if a wrapper reattaches
  still running without having received it.
- At `settled` the wrapper has taken the restart options. Until then a
  newer request can replace timing and method and merge permissions by
  key. After settlement it must wait for the agent to run.
- `renewing` identifies the replacement launch so recovery can finish
  the handoff even if the old wrapper exited.
- `resumed` records the options applied in place or at registration.

Sequential restarts wait for the previous agent to run and respect the
machine's admission stagger.

## Wrapper upgrades

The restore command resolves the agent again, so an updated agent binary runs.

A wrapper whose binary an upgrade replaced execs the installed one when the
daemon resumes its agent in place. It keeps its process, terminal and daemon
connection. The daemon sends nothing until the restored child starts, so no
control is lost.

The resume names the binary the daemon runs. The wrapper continues only when
the installed file is that binary, whatever path either started from, since the
daemon holds back its own update until the agent starts. The installed release
bounds the commands the wrapper runs to prepare the agent.

The installed release registers the execution again on that connection. The
daemon records its place and returns a new plan, and the wrapper then restores
the agent. New wrapper code thus reaches running sessions without stopping
them.

A wrapper that reattached with another protocol than the daemon's cannot
[wake its agent](coordination.md#wake-prompts). A daemon sweep replaces it when
the idle agent is due a wake, not at the upgrade, which would restart every
sleeping agent at once. The sweep needs nothing of the old wrapper, which may
have stopped asking for wakes and may not report one it cannot make. It waits
while the user may be typing to the agent, until they leave it or message it.
It also waits while the agent runs a subagent or a process outside its group,
which a new wrapper would stop. Meanwhile the alert about failed wakes lets the
coordinator decide.

- An agent with a restore command restarts as `shoal restart` does, so a
  turn that starts first runs to its end. The daemon asks once per connection,
  so a restart that fails reaches the coordinator instead of repeating.
- An agent whose launch resumes its session, as over ACP, goes to sleep. Older
  wrappers know that stop but cannot restore the agent, so the agent queue does,
  and the update that was due wakes it.
- Any other agent keeps its wrapper, and the alert about failed wakes tells of
  it.

## Interrupt

End the turn while keeping the agent, shells and subagents alive. The
owning daemon uses the integration's interrupt key through the terminal
host or sends an [ACP control](agents.md#acp-agents).

Remember a Shoal interrupt until the next turn starts or ends so resume
can continue it. A hook can report a user's own interrupt without setting
that flag. Injecting a wake prompt then could collide with what the user
is typing.
