# Power

This file covers how the daemon keeps the machine awake and saves agents
before a shutdown, and what `shoal-power` reads from the platform.
[Machine power and pauses](../reference/machine.md) and
[Signals and shutdown](../reference/load.md#signals-and-shutdown) say what each
does; this file gives the reasons.

## Keeping the machine awake

### Only the user opts in

Keeping the machine awake is opt-in, and it holds the whole machine. A laptop
held awake with its lid closed drains its battery and heats up in a bag. So
only its user chooses it, with `[machine] keep_awake`.
[Keeping the machine awake](../reference/machine.md#keeping-the-machine-awake)
says when each value holds the machine.

### Handing over is the default

`keep_awake` defaults to `handover`. Work on a machine its user walks away
from then continues on another machine of the network, instead of stopping until
the machine wakes. The machine sleeps once its work has been handed over. On
a machine in no hub, the default only stops new work once the user walks
away.

### A watched PR holds the machine under `work`

Under `work`, a watched PR not yet seen merged or closed holds the machine
with no time limit, also with its lid closed. Its activity starts the next
turn of the agent that receives it, and an asleep machine would deliver it
only once something woke it. `always` holds the machine whatever the agents
do, for a user who wants it to stay reachable.

### A closed lid waits for the hand-over

Logind suspends a laptop as its lid closes, and gives a program only its
sleep delay, `InhibitDelayMaxSec`, which is 5 seconds by default. That is too
short to hand work over. So under `handover` the daemon holds a blocking lock
of the lid switch alone while a walk-away would hand work over: the machine
is in a hub and is not the hub's own, a space has something to do, and no
hand-over has finished since the user was last here. Logind honours that
lock whatever `LidSwitchIgnoreInhibited` says.

A closed lid then reads as the user walking away. The hand-over holds the
full inhibitor until the hub confirms its packages, for at most 10 minutes.
The lid lock ends only once logind granted the full inhibitor, and stays
when logind refuses it, so the closed lid never finds the machine unheld.
Once it ends, every lock drops, and logind's own lid action sleeps the
machine.

The lock ends once a hand-over finished, so a space no machine could take
never holds a laptop awake in a bag. It holds neither sleep nor idle.
Logind ignores a user's own locks when that user asks for a suspend, so a
sleep lock would change little. An idle lock would stop the desktop's idle
suspend of an open laptop, which never counts as walked away, so the machine
would never sleep.

A suspend the lock does not hold off still gives a hand-over only the sleep
delay. macOS has no lock of the lid alone: a closed lid sleeps a Mac that is
not in closed-display mode. [Handing work over](../reference/machine.md#handing-work-over)
says when each applies.

### The loop follows the spaces that change

The keep-awake loop keeps what each space contributes: an agent working on
a turn, an idle or asleep agent that receives an open PR's activity, and
work that a hand-over would take. An agent asleep between turns still
counts once its wrapper is gone, from the turn it saved. The machine-wide
answer is whether any space contributes what the level in effect asks for.
So a busy daemon never rescans every agent after each write.

The loop registers its [record watch](daemon.md#announced-changes) before
its first read. Each change it routes names a space. A space's agent
receives the activity of the spaces below it that have no agent of their
own. So the loop rereads the changed space and every space above it. A
move or a removal also names the spaces above it before the change. Turn
states, executions, queue entries and their blockers, saved agents, `shoal
run` commands, completions, conversions, PR links and their observed
states wake it. Other writes do not.

A pass applies the decision at once and combines the changes that arrived
during it. The loop reads every space again at its start, after lost
changes and after a failed read. A failed read keeps the lock it holds.
Under a level that reads no work, such as `off`, it drops what it kept.

The config, the user's presence, the machine's sleep, a caffeine and an
inhibitor that ends on its own also wake it, without a store write. Every 30
seconds it rechecks whether this machine hands work over and retries a
failed read.

### A caffeine ends on its own

`shoal caffeinate` puts a `keep_awake` level in effect for one stretch, such
as a night of work or a single sleep, without editing the config. It takes
the config's levels, so it means what they mean.

Every caffeine ends at its time, or once the machine next wakes from sleep.
One rule covers every level. Under `work`, the inhibitor drops once the
agents have no [work that holds the machine](#a-watched-pr-holds-the-machine-under-work),
the machine sleeps, and its wake ends the caffeine. So one the user forgets
never holds a laptop awake in a bag days later. Under `always`, the
inhibitor holds whatever the agents do, so a suspend the user asks for or
the caffeine's time ends it. Under `off`, the config's level returns
after the sleep it was for. The store keeps a caffeine, so a daemon update
in the night does not end it.

### A caffeine answers once it applies

The keep-awake loop applies a caffeine in its next pass, and a pass under
way may still act on the level before it. So the request answers once the
loop has applied that caffeine, and a release has waited for the inhibitor's
process to exit. `shoal caffeinate off && systemctl suspend` then finds no
lock.

### The inhibitor ends with the daemon

The daemon holds the platform's sleep inhibitor as a child process. That
process lasts only as long as a pipe that only the daemon holds open. So the
inhibitor never outlives a daemon that crashes or is killed.

### No lock starts during a sleep

Once logind announces a sleep, it refuses a new blocking lock, and its
refusal would only raise an alert. So from the announcement until the wake,
the daemon starts no inhibitor. One it already holds stays, as under `work`.
A hand-over before the sleep relies on the sleep delay lock alone.

### A failed inhibitor waits

A failed inhibitor raises an alert and waits instead of retrying in a loop.
What failed, such as a lock polkit refuses, fails again until something
changes, such as the config. [Sleep inhibitor](../reference/machine.md#sleep-inhibitor)
says what ends the wait.

## Saving agents before a shutdown

### Signals save the agent

Closing a terminal, logging out and shutting down end an agent's session
without the agent choosing to quit. The daemon may already be gone by then.
So a hangup or terminate signal to an agent's wrapper or agent saves the agent,
as a manual stop does.

The wrapper stops the agent and reports the stop, which the daemon saves. A
shutdown may kill the wrapper before it reports. Reconciliation then saves the
agent once its processes are proven stopped, and the next boot saves one its
machine going down ended.

### The agent comes back on its own

Unlike after a manual stop, a signalled agent comes back on its own through the
[agent queue](queue.md). The daemon records the queue as what restores it, and
queues the restore once the execution has ended. So agents a reboot
interrupted return without a command.

### The save-first stop

Signals alone depend on each wrapper receiving one and reporting its stop
before the session ends. So on Linux the daemon holds logind's shutdown delay
lock. Once a shutdown starts, the daemon stops running work itself while it
and the wrappers still run. Each wrapper reports its agent's stop, which the
daemon saves, as for a signal. The daemon then releases the lock.

The lock delays a shutdown and never blocks it. So a shutdown never waits on
Shoal beyond logind's limit. An agent whose report a stop that outlasts that
limit cut off is saved at the next boot.

Without logind's announcement, the signal that ends the daemon starts the same
stop, as [Exits](daemon.md#exits) says. The service definition's
[stop timeout](../reference/daemon.md#signals) bounds it. After a logind stop,
that signal leaves work alone, since the work is already saved and stopped.

### What comes back

The save-first stop restores agents as a protection stop does. An agent
stopped between turns comes back only for an update, as
[Automatic restore](agent-lifecycle.md#automatic-restore) says. Processes it
left running outside its process group count as a turn in flight, as
[Overload protection](protection.md) explains.

## The crate's boundary

The crate reads the machine's power and the user's presence from the platform:

- logind's and IOKit's announcements of a sleep, and logind's of a shutdown,
- the delay locks that hold either off until the daemon is ready,
- the lid, dock and idle readings that say whether the user walked away.

What the daemon does on each stays with it, such as holding the agent queue
through a sleep or stopping agents for a shutdown.

### Test daemons ignore the host's power

A debug build that inherits `SHOAL_TEST_IGNORE_HOST_POWER` reads none of
these, nor the battery that the [hub](hub.md) reads. Such a daemon behaves as
though the machine stays awake on mains power with its user present. The
integration tests set it, so a runner with a closed lid, an idle user or a
low battery runs their work as any other runner does.

### Presence reads start no process

The daemon reads the user's presence every few seconds while it counts, as
[walking away](hub.md#walking-away) says, so a reading starts no process.
Linux asks logind over the system bus. macOS reads the lid, the dock and the
user's last input from IOKit's registry, and the idle sleep timer from the
root power domain, all in process. The system sets that timer from the power
settings for the current power source, so it changes only with them, and
macOS reads it again only every few minutes.
