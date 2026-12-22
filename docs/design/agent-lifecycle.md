# Agent stops and restores

This file covers how agents stop, sleep, restore, restart and are interrupted,
and the recovery records that carry them. [Overload protection and
stops](../reference/load.md) and [Sleep](../reference/sleep.md) say what each
command does; this file gives the reasons.

## Asleep and stopped

An agent Shoal stopped on its own, and will bring back on its own, is asleep.
An agent that waits for `shoal resume` is stopped. The two states let the user
tell an agent that comes back from one that needs them.

Only the user's choice leaves an agent stopped: `shoal stop`, or the agent
exiting with a status of its own. The agent of a removed or converted space is
stopped too. Every other end puts it to sleep, since the agent did not choose
it: protection, idle and blocked stops, making room, a signal Shoal did not
send, including the OOM killer's SIGKILL, and its machine crashing, losing
power or never waking from a suspend.

The signals from outside are SIGHUP, SIGTERM and SIGKILL. SIGINT and SIGQUIT,
which the keys of the agent's terminal send, are the user's choice, and a
crash signal such as SIGSEGV is the agent's own end, as an exit status is:
restoring an agent that crashes would only crash it again.

A SIGKILL counts only when it kills the agent itself. The OOM killer may kill
one of its children, such as a compiler, and the agent keeps running; if it
then exits, that exit is its own.

Each stop records its cause on the agent's `agent_stopped` event and in the
daemon's log, so a missed wake can be traced to the stop before it.

A stop that lasts until `shoal resume` stops the spaces below first. A parent
may sleep before its children, since their reports wake it.

The asleep state belongs to the restore. The restore keeps why the agent
sleeps, so lists, status and the inbox read it without the recovery records.
An agent that nothing will wake sleeps too, since the user wakes it with
`shoal attach` or Enter on its sleep screen.

### Why an agent stopped

Every stop names its cause, one value of a closed set, `EndCause`. A cause
carries the details its text shows, such as the threshold and free space of
a disk space stop, and no code decides on them. Lists, status, `shoal log`
and the wrapper show a cause as text, and nothing records that text.

The cause is recorded wherever the stop is: on a protection stop's row, on a
restore Shoal queued on its own, in the recovery record or last session the
stop saves, and with it on the space's saved-agent record, and on the
`agent_stopped` event. The daemon sends it to the wrapper in the stop, and the
wrapper saves it with the agent. A signal or the OOM killer's end is the
wrapper's own cause, which it saves the same way.

When a stop, `shoal done` or a hand-over to another machine cancels a restore
the agent queue holds, the agent's recovery record names that cancellation as
its cause from then on, since the agent stays stopped for it.

What wakes an asleep agent is never recorded. It follows from the cause,
from whether the agent stopped between turns and from whether recovery's
healthy readings hold its restore back: a load stop mid-turn waits for
healthy readings, a disk space stop for its threshold, and any stop between
turns for an update. Its OOM kills add their backoff.

## Recovery records

Before it delivers a stop, the daemon saves a minimal recovery record with the
stop's cause. A wrapper lost after that still leaves the handoff. A record
that fails to save warns, and protection stays on.

A load or disk stop that the store cannot record, as on a full disk, still
stops the agent. It stops it as `shoal stop` does and leaves it for
`shoal resume`.

A record names the stop's stage. The daemon saves `stopping` before it
delivers a stop, and `stopped` once the wrapper reports that the agent
stopped. A wrapper that reattaches holding its agent paused reports that
too, since the previous daemon may have gone before it heard the pause.

A saved record stands for unfinished work until a restore uses it or the user
discards it. Records persist across daemon restarts, so manual recovery does
too.

Stop and exit alerts carry the stop's cause and the way back. They tell an
automatic restore from manual recovery, and both from a missing record.

### Where saved agents are recorded

The store keeps what each space saved for `shoal resume`: a record for each
stopped agent, [last session](#last-sessions) and stopped command, keyed by
its execution. A record's stage moves from `stopping` to `stopped`, or to a
last session, as its kind's lifecycle allows. A space's records go with it,
and the release of a restore's claim clears the claim from the record it
held. The agent tool's own transcripts stay in its files.

Only the daemon writes these records, so each decision about a saved agent
reads one transaction. The wrapper reports its pause, the end of the session
it waits in and a command a pause stopped over its connection. The daemon
saves what each report says, and answers a pause with what restores the
agent. `Control::Resume` carries the record the wrapper restores from.

The daemon records the agent, its mode, narrowing, place and session as the
agent runs. A wrapper that cannot reach the daemon therefore saves nothing:
once its processes are proven stopped, reconciliation saves an agent whose
wrapper ended unreported. It leaves that agent for `shoal resume`, since its
user may have quit it.

The session each running agent's hooks report is recorded in the transaction
that records the report. A restored agent carries the session of the record
it restores until its hooks report one.

A restore's start forgets the records it takes in the transaction that
records the start. `shoal resume` asks the daemon to claim the agent it
restores, which [claims](daemon.md#claims) record in the store. The claim
lasts until the restored agent starts, the restore releases it, the process
that took it ends, or the daemon starts. A wrapper that restores in place
holds its claim until its execution goes. A start whose caller may restore
the space also takes what no claim holds, as once a daemon restart or its
resume's end released the claim: the first start takes it, and another
naming it is refused.

### What restores a saved agent

What brings a stopped agent back besides `shoal resume` is a decision of the
daemon, over the stop's cause and whether the agent restores without the
user. Its waiting wrapper restores an agent protection stopped to restore.
The agent queue restores one a signal or a shutdown ended, which needs no
user but has no wrapper left. A hangup counts as such a signal unless the
host confirms that the user closed the place, as
[Closing blocks and sessions](terminals.md#closing-blocks-and-sessions)
describes. A Rex block that its server restored carries that restore out
itself, as [Restored blocks](terminals.md#restored-blocks) says. Otherwise
the user restores it. A wrapper whose session ends while it waits leaves
the restore to the agent queue.

## Automatic restore

The queue holds restores while an update reserves their workspace, including
a [build output reset](repositories.md#resetting-outputs). If the
update starts after admission, the wrapper waits for the reservation to
end before it verifies the worktree.

An agent restores on its own once load and disk space have recovered. This
holds for the built-in Codex and Claude Code resume commands, and for another
agent once its resume command is configured. Restores wait in the
[agent queue](queue.md), which decides what each waits for.

An agent stopped between turns has nothing to do until an update arrives for
it. That update restores it, and until then its restore holds no heavy slot.
Once the update has come, the restore still waits for a slot or room for its
load, as a launch does, and status names that hold instead of the update.

### OOM kills

An agent the OOM killer ended comes back without the user, but not into the
pressure that killed it. Its restore waits for memory to recover, as one
memory protection stopped does, besides the update one killed between turns
waits for. A kill again before the agent finishes a turn makes each further
restore also wait out a delay: 5, 10, 20 and 40 minutes, doubling up to 2
hours. A finished turn resets it. The values are built in: the backoff only
spaces the retries of an agent that keeps running out of memory, and nothing
gives up on it or asks the user to act. `shoal resume` restores it at once.

A woken agent reports no idle turn until it has worked one. It thus never
sleeps again before it acts on what woke it.

### Done spaces

A done assignment needs no agent, so only a resume that names a done space
restores its agent. Such a resume says the work is not finished, so it
[withdraws the completion](../reference/load.md#done-spaces), whichever wrapper
restores the agent. Shoal's own restores and restarts say nothing of the work,
so they keep it.

## What a restored agent is told

A restore of an agent stopped mid-turn, or whose turn is unknown, prompts it to
continue its unfinished assignment. The prompt says when and why it stopped,
and that its subagents and background commands ended. Every stop that saves an
agent records when and why, and a last session keeps it. An agent the OOM
killer ended is told so between turns too, so that it can use less memory.

An agent that stopped or exited on its own between turns is not told to
continue. Its session opens with only the handoff it needs, with the wake
prompt that carries the updates that wait for it, or with no prompt. It
then waits.

A turn that an interrupt ended counts as ended, since the user or a coordinator
chose to end it. Claude Code reports the user's own interrupt through its
`Interrupt` hook.

A blocked agent that an alert restores is told, with that alert, that its
space is still blocked and on what, so that it answers the alert and drops a
blocker that no longer applies rather than resume its own work. One restored
once nothing blocks it is told what cleared.

A restore that resumes a session never replays the original task prompt.
Commands the user ran with `shoal run` save their arguments. A restore reports
them once, as the restored agent's first prompt or else to the user, and never
reruns them: replaying an arbitrary command is not known to be safe.

### Which session restores

Built-in agents resume the session ID their hooks report. The workspace's
latest session may belong to another agent.

A restored agent carries the session of the record it restores until its hooks
report one, with how its space changed since, such as a conversion. A restore
that exits or stops before its first report thus leaves that session to
resume.

A session whose transcript this machine lacks cannot resume, as when its agent
stopped before its tool saved it. Its restore starts a new session instead, as
the agent's first launch did: in its mode, on the first issue its space was
assigned. A wrapper that waits to restore such an agent runs its first launch
again, first message included. Alerts that arrived since reach it as they
reach a first launch: through that message's prompt hook, or, at an empty
prompt, through the wrapper's [wake prompt](coordination.md#wake-prompts).
Where Shoal cannot find the tool's files, or finds no session directory of the
tool, it cannot tell, and the restore resumes the session it saved.

## Waiting wrappers

A wrapper that waits for its agent's restore stays tracked. It reattaches as a
running command does, so a daemon restart or crash hands the wait to the next
daemon instead of cancelling the restore.

A daemon update waits for a stop, and for a restore from its admission until
the agent starts. The daemon reads a stop from the records: the agent's
record, saved before the stop reached its wrapper, awaits the wrapper's pause. It does not wait while the restore waits in the agent queue,
which may last indefinitely, such as for an update or for a heavy slot the
machine never frees. That wrapper reattaches to the updated daemon.

### The user asks for the agent

Each of these is the user asking for the agent. Each uses the waiting wrapper's
queued restore instead of refusing the agent as running or starting a second
execution beside it.

- `shoal resume` of an agent whose wrapper waits. The restore then waits only
  for a heavy slot.
- Enter on the sleep screen, which the waiting wrapper's session shows under
  what the agent last showed. The wrapper asks over its own connection, which
  only that execution's wrapper holds, so a scope token it inherited does not
  decide it.
- `shoal attach`, which wakes the agent whatever the limits and rank. Its
  pickers offer the workspace and that session as stopped. With a session
  showing the agent, it starts the restore and attaches once the agent runs,
  under every place recorded for it. Without such a session, it starts the
  restore the asleep agent waits for. Without any session left, it restores a
  stopped agent as `shoal resume --now` does, through that restore. A restore
  the daemon starts before the attach asks it to is one the attach waits for.

## The daemon owns resumes

A resume request names a space. That space's daemon decides the resume, carries
it out and answers with one outcome once it acted or queued. It does one of
these:

- It continues a turn an interrupt ended with a message that wakes the agent.
  The agent's own wrapper types the prompt in its terminal, as for any message,
  so the daemon writes to no terminal.
- It queues a failed launch again.
- It queues the restores of what a stop saved, or starts them at once for
  `--now`.

The CLI keeps only what needs the caller's terminal, `--focus`. No queue entry
or execution of another space thus crosses a resume. A discard is one request
naming a space in the same way.

## Idle sleep

An idle heavy agent, a workspace's or a chat's, sleeps once it has waited for
the user. Shoal stops it as protection stops an agent between turns. An update
restores it even when its assignment is done, since Shoal rather than the agent
ended it. Load plays no part, so the recovery policy does not apply.

The user working with an agent keeps it running, not its prompt cache. A
session's second request misses the cache, whichever process sends it. Every
later one reads the whole history, the first after a resume included. Stopping
and restoring an agent thus costs no cache that keeping it would save.

A light agent uses too little of the machine to be worth a restore. It never
sleeps for being idle, and ordinary `shoal sleep` ends its idle wakes.

An idle stop alerts the coordinator, or the user, only when nothing its space
waits on will restore the agent. Shoal undoes the others on its own, so an
alert for each would wake the coordinator for nothing. Delivering them at its
next turn instead would fill its unread alerts, since each names its own
execution and none collapse. The space's log and `shoal list` show every
sleep. [Agent stops and exits](../reference/alerts.md#agent-stops-and-exits)
says which stops and exits alert.

### Updates due soon

An idle agent's sleep waits while an update its space waits for is predicted
within five minutes, as [Updates due soon](../reference/sleep.md#updates-due-soon)
lists. A restore costs a process start and a session resume, which a few
minutes of an idle agent's memory do not repay. The hold is fixed, since no
user setting would tune that trade better.

The predictions read what admission already predicts: each command's and CI
job key's expected duration, and the booking of the build that waits for
memory. Only the CI jobs this machine's runner knows count, since only those
carry a start and a key Shoal measures. A wait Shoal cannot predict holds
nothing, so an agent that waits for a review sleeps as before.

The hold covers only idle sleep. A blocked space's agent receives its updates
only once the space clears, so an update would not restore it. Making room and
protection still stop a held agent, since short memory outranks the cost of a
restore. `shoal sleep` says the agent has nothing to do, so it sleeps.
`shoal-agents`' `control::due_updates` makes the decision.

### Interaction

[Interaction](../reference/sleep.md#interaction) is what the user does with an
agent. The daemon tells it by the unscoped caller, from whatever machine or
device it came.

The wrapper finds a key the agent reads by its terminal's access time. Reading
a key moves it, and the agent's output does not. The keys Shoal types itself
do not count, and Shoal reports them before it types.

Updates, Shoal's and a coordinator's messages, idle wakes and what Shoal or a
coordinator starts are not interaction. Nor is a terminal that shows the
agent, since a user may attach and walk away.

### How long an idle agent waits

An agent the user is not [engaged](../reference/sleep.md#engagement) with
sleeps after a floor of seconds. The floor lets hooks settle and a follow-up
turn start. A turn whose wait passes without the user ends their engagement,
so later turns that updates start wait only the floor.

An agent the user is engaged with waits twice their
[reply time](../reference/sleep.md#reply-time). The reply time counts to the
user's first key after a turn, not their prompt, so that reading counts. Each
turn counts at most the longest wait, so one return after hours does not
decide the waits after it.

### Making room

Queued work may put an idle agent to sleep before its wait ends. It may do so
too where `[sleep]` keeps idle agents running. Work of a higher rank puts one
to sleep for its memory, as [the target set](queue.md#the-target-set) decides.
Work that needs a heavy slot takes the lowest rank and priority first, never
above the entry's priority.

It never takes an agent the user is engaged with, since nothing overrides an
engaged user. Nor does it take a light one, which frees too little.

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

Shoal refuses neither plan mode tool. It starts no agent in plan mode, and
`ExitPlanMode` is the only way out of a plan mode the user chose.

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

A space's reported turn state counts the turns its agent starts. The count
continues for a restored agent or another execution.

A protection stop is recorded by execution. The record lasts until the agent
runs again or its restore is cancelled.

A stop chosen between turns and a report that starts a turn can race. Each
decides in one transaction, so whichever commits first wins:

- The stop records itself only while the agent is still idle in the turn it
  was chosen in.
- A report that starts a turn records none once a stop is recorded. It leaves
  its update for the restore.

The stop reaches the wrapper only after its record commits.

A workspace with several agents keeps the turn of the one that reported last.
The others' turns are unknown, which counts as working.

## Execution phases

An execution's record names its phase, so a daemon restart reads how far its
stop and its exit got:

- `running`: a wrapper reports for it.
- `stopping`: the daemon asked its wrapper to stop. The stop's request, with
  its cause and what it saves, is recorded with this phase before the
  wrapper hears of it, and stays until the execution's record goes.
- `finished`, `stopping_survivors` and `verifying`: the wrapper reported its
  exit, and the daemon begins to record it, stops what the command left
  behind and scans for survivors, in turn. A stop that times out names the
  step it waited on.
- `unknown`: no wrapper reports for it.

A starting daemon marks every other phase unknown, since no wrapper reports
for it yet. A wrapper that reattaches returns to `stopping` when a stop
request is recorded, and the daemon asks it again to stop, since the
previous daemon may have gone before its stop arrived. A wrapper that
already reported its exit ignores that stop and reports the exit again.
Any other wrapper returns to `running`.

The daemon records a reattached wrapper's exit as a stop's when the wrapper
saved its agent as stopped, which shows a stop reached it, such as a
restart's, which records no request. Otherwise the exit is the agent's own,
which keeps its session for `shoal resume`.

A shutdown records no stop for a wrapper that detaches to reattach, so the
next daemon leaves it running. A wrapper that stops with the daemon, as
setup's and merge's do, is recorded as such when it registers, and an exit
waits while one is connected.

### One decision per event

One pure decision, in `crates/shoal-agents/src/executions/decide.rs`, makes
each move of a connected execution. Its events are the wrapper's reports,
the daemon's stops, a reload of the overload policy, the wrapper's
disconnect, and the result of each step it started. It decides from where
the connection stands, what the execution's records held as the event
arrived, read in one transaction, and the event. It returns where the
connection stands next and the steps to run: controls to send the wrapper,
operations, such as saving the paused agent, and a wait, such as the agent
queue's admission.

The connection only reads the next event, has the decision decide it and
runs its steps. A step's result arrives as the next event. The wait of a
[waiting wrapper](#waiting-wrappers) is the same loop: the proof that the
agent's processes stopped, its place in the queue, its admission, a wake
and a restart's settlement each arrive as an event.

The connection keeps where it stands in memory. A wrapper that reattaches
says whether it waits for its restore, and the record keeps the stop the
previous daemon asked, so the next daemon's connection starts where the
previous one stood.

### The exit

The end of a connected execution is one more decision, in
`crates/shoal-agents/src/executions/decide/exit.rs`. Before it, the
connection stops what the command left running, then scans for survivors,
recording `stopping_survivors` and `verifying` before each starts. The
scan's result and what one transaction reads decide the end: the
execution's records, the space's completion and whether the space takes a
queued restore. The decision says whether the agent stopped, exited or
failed its restore, and which event, last session, requeue or new wrapper
follows.

That transaction records the decision with the execution's completion and
its alert: a failed restore's that is queued again, or else the stop's or
exit's. Once it commits, the connection acknowledges the wrapper, starts a
restart's new wrapper and runs the exit hook. A restart that goes on in a new wrapper
restores the agent itself, so its failed restore is not queued again.

A daemon that stops in a completion step leaves the end unrecorded. The
next daemon marks the execution unknown. Its wrapper, which no daemon
acknowledged, reattaches and reports its exit again, and the new daemon
takes the steps again, each safe to repeat. A daemon that stops after the
commit leaves the alerts recorded.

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

`shoal stop` ends connected tracked executions through their wrappers. It keeps
work and leases. It means the user wants the agents down until they resume
them. Each stopped agent of the workspace whose execution ended thus becomes a
last session, including one a signal or protection stopped before. To take
agents down briefly, the user runs `shoal restart`.

The daemon saves the agent's recovery record as for any stop, and converts it
into a last session once the stop finishes. `shoal repo move` stops agents as
`shoal stop` does but leaves them stopped work, since it starts that work
again after the move.

A launch that waits or starts in the agent queue for the workspace has no
session to save. A manual stop cancels it before it stops anything, and reports
it. It cancels it under the queue gate, so admission cannot start it after. An
agent whose start the stop cancelled finds it gone when it registers, which
also takes the gate.

## Last sessions

An agent that exits on its own before its assignment is done leaves a last
session for `shoal resume` instead of stopped work. The user may have quit it
on purpose. A last session thus takes no heavy slot and keeps nothing from
cleanup. It comes back only when `shoal resume` names its space or `--all`
queues it.

An exit that crosses a stop keeps a last session too. A wrapper whose command
already exited ignores the stop and saves nothing for it. The daemon counts
an exit as the stop's only once the wrapper saved its agent as stopped.

A workspace keeps one last session per agent, so resuming several agents that
stopped together restores each. A new agent replaces them, since the user moved
on. A restored agent consumes only its own, which its wrapper names when it
registers.

## Restart

`shoal restart` starts each agent in a new wrapper. The new wrapper runs in a
new process tree, so a restart recovers an agent whose wrapper's tree broke,
such as one that lost access to an external volume.

The daemon restarts an agent in these steps:

1. It sends the stop protection sends, with the reason
   `restarted by shoal restart`, and keeps the agent for recovery whatever the
   overload policy.
2. Once the agent's processes are proven stopped, it cancels the wrapper's
   restore. Every release's wrapper finishes on that and keeps the agent's
   record. The record becomes no last session, and its end sends no exit
   alert.
3. It records the record's restore as admitted. It starts it through the queue
   start worker as `shoal resume --now` does, in the terminal host of the
   agent's recorded place.

The record keeps the agent's slot until the admitted restore takes it over. A
restart thus neither queues behind launches nor loses the slot to them.

A start that fails, or leaves the queue before the agent registers, fails the
restart. A stop or completion that cancels the workspace's restores cancels
the restart, under the queue gate the restart records its start under. Either
way, the record stays for `shoal resume`.

The restart follows the agent to the execution the new wrapper registers, with
the runs that asked for it. That execution answers them once the agent starts,
with the place it registered, so a run names where the agent runs now.

`--in-place` restarts through the same wrapper, which keeps the agent in its
terminal. The daemon resumes the agent once its processes are proven stopped,
outside the agent queue.

A chat's agent restarts through the same path.

### The daemon owns restarts

A restart request names a space, and the daemon picks its agent. The daemon
answers once it restarted the agent, recorded the restart for later, or
skipped it. A skip says why, such as a protection stop that
`shoal queue start` ends at once.

A request may also name the agent, as `shoal restart --agent` does. The
daemon of the space's machine applies that filter to the agent it picks. When
the space runs another agent, or none, the daemon answers that the agent is
absent and leaves the space's agent and its recorded restart alone. The
command reports an absent agent only for a space the user named. Without
names, it asks only the spaces whose listed agents, or whose machine's last
report, may run the named agent.

Every restart is an [operation](daemon.md#operations-recorded-in-the-store)
of the agents on its space, which records the agent it is for, how it
restarts, its permission change and who asked. It thus outlives the request
and the daemon. The watcher of turn ends that conversions use acts on a
restart that waits for the agent's turn to end or for its place in the
machine's line of sequential restarts. A failure with no request left to
answer reaches the coordinator that asked, or else the user.

The record names the step the restart stands at, written in the
transaction of that step:

- `waiting`: it waits for the agent's turn to end, for its place in the line
  or for the restart under way.
- `begun`: the daemon recorded it before it stopped the agent, at once or
  when the watcher acts on it.
- `settled`: the agent's wrapper took how, and with what permissions, it
  starts the agent.
- `renewing`: the wrapper finished, and a new wrapper starts the agent. The
  record names the agent, and the agent queue entry that starts the new
  wrapper once the daemon admits it.
- `resumed`: the wrapper resumed the agent in place, or the new wrapper
  registered it, applying the restart's options.

The restart ends once the agent runs, or when it fails or a stop cancels it.
While it waits for the stopped agent's processes, its record says what keeps
them from being proven ended, which a request that joins it hears at once.

The record outlives the daemon, which keeps in memory only the requests that
wait for a restart. A daemon that takes over carries the restart out from its
record. A wrapper that reattaches waiting to restore the agent continues the
restart at its step. One that reattaches still running the agent, without the
stop, lets the restart begin again. A restart whose wrapper finished before
the previous daemon started the new wrapper gets one from the next.

`crates/shoal-agents/specs/restarts.qnt` models these steps across daemon
restarts, with the execution they act on and what the agent's stops save.

Lists, status and `shoal restart --cancel` take only a restart not begun yet.

### A newer restart

A newer request supersedes the earlier one as if that ran to its end first.
Permission changes merge key by key, the newer winning. When and how come from
the newer.

A restart under way takes the newer request into its record until its wrapper
settles how, and with what permissions, it starts the agent. After that, the
daemon records the newer one, and it runs once the agent does.

An agent between its wrappers is listed as the execution it ran as. One a new
wrapper runs is listed with the executions it ran as.

### Restarts together or in sequence

The daemon restarts agents together by default. `--sequential` spreads the
load of starting them through the machine's line. The next starts once the
restarted agent runs, and at least the admission stagger after the previous
start.

### Agents a restart leaves

Agents without a restore command, and executions whose wrapper is gone, are
left to `shoal stop` and `shoal resume`.

A restart that cannot start the agent leaves its record for `shoal resume`. It
names the space whose process asked for it, which may then resume the agent as
after its own `shoal stop`.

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

## Interrupt

`shoal interrupt` redirects an agent without stopping it. The agent's
own interrupt key cancels its turn. The agent keeps its process, background
shells and subagents, which a stop and resume would end and start again.

The daemon of the machine the agent runs on types the key through the
terminal host of the place it recorded for the agent, a workspace's or a
chat's. A client driving Shoal thus need not know each agent's key or each
host, and the CLI interrupts a space on another machine through the hub. The
request names only the space, and that daemon picks its running turns. The
daemon records the turn's end. Claude Code's `Interrupt` hook reports the end
of any interrupted turn, the user's own included.

The daemon keeps the interruption with the turn state the agent reported until
a turn starts or ends again. Only Shoal's own interrupt records it. A hook's
report leaves it as it was, so a turn the user ended in the agent's terminal
gets no typed wake prompt while the user may be typing there. `shoal resume` continues the interrupted turn, as
it continues stopped work, so a client pairs one command with each.
