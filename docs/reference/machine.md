# Machine power and pauses

This file says how Shoal keeps the machine awake, what it does once the user
walks away, and what `shoal caffeinate`, `shoal pause` and `shoal unpause` do.

## Walking away

[`[machine] keep_awake`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
chooses what the machine does once the user walks away from it. The user walks
away by closing the machine's lid. On a machine without a lid, or one docked
with its lid closed, the user walks away by leaving it without input until the
platform reads it as idle. The user is back once the lid opens or input
returns.

On Linux, logind's `LidClosed` says the lid is closed and its `Docked` that
the machine is docked. Logind's idle hint for the user's sessions says the
user is idle. A user without a session that takes input, such as one with
only its service manager's, counts as present.

On macOS, IOKit's `AppleClamshellState` says the lid is closed. A Mac is
docked when a closed lid does not sleep it, as with an external display. The
user is idle after as long as the system's idle sleep timer.

When Shoal cannot read the platform, the user counts as present.

## Keeping the machine awake

Under `always`, the daemon keeps the machine from sleeping whatever the
agents do. A suspend the user asks for, such as `systemctl suspend`, still
sleeps it.

Under `work`, the daemon keeps the machine from sleeping while an agent has
work, with no time limit. Once no agent has work, the machine may sleep
again. Under `finish`, it does so while the user is there. Once they walk
away, only a working turn keeps the machine awake.

Under each of these, a closed lid still sleeps a Mac that is not in
closed-display mode, as [a closed lid](#a-closed-lid) says.

Under `handover`, only a [hand-over](#handing-work-over) keeps the machine
awake, and [a closed lid](#a-closed-lid) waits for one. Under `off`, nothing
does.

An agent has work while its [turn](agents.md#agent-state) is working. An idle
agent, or one Shoal put to sleep between turns, also has work while it
receives the activity of a [watched](links.md#watch-items) PR not yet seen
merged or closed, since that activity starts its next turn. The
PR may be its own space's or a [child](create.md)'s without an agent.

## Caffeinating a machine

```sh
shoal caffeinate                    # Choose a level, the one in effect marked
shoal caffeinate work                 # Awake while agents have work, until it next wakes
shoal caffeinate always --until 07:00 # Awake until 07:00 or a suspend you ask for
shoal caffeinate off --for 2h         # Sleeps as usual for two hours
shoal caffeinate work --machine desk  # Another machine of the network, by name or ID
```

`shoal caffeinate` puts a `keep_awake` level in effect for a while, whatever
the config says. It takes the config's levels, and the machine acts as under
that level. For example, `off` releases the [sleep inhibitor](#sleep-inhibitor),
so a closed lid, idleness or a suspend command sleeps the machine. The command
returns once the level applies. When the level has not applied within half a
minute, it fails, and the level stays recorded.

The level holds until the time `--for` or `--until` gives. Without either, it
holds until the machine next wakes from sleep. The config's `keep_awake` then
holds again. A later `shoal caffeinate` replaces the level. It lasts through
daemon restarts.

Without a level on a terminal, the command offers each level, and marks the
one in effect and the config's. `shoal status` outside a space names the level
in effect and what sets it.

Only the user's own terminal caffeinates a machine. `--machine` caffeinates
another machine of the network through the hub, and fails at once while that
machine is offline.

## Sleep inhibitor

On Linux, the daemon holds a `systemd-inhibit` lock on sleep, idle and the lid
switch. Logind obeys it, as do idle daemons that honour its inhibitors. Under
`handover`, until a hand-over starts, it holds a lock on the lid switch
alone, as [A closed lid](#a-closed-lid) says.

On macOS, the daemon runs `caffeinate -i -s`. It prevents idle sleep, and on
AC power system sleep too. A closed lid still sleeps a Mac that is not in
closed-display mode.

The inhibitor ends with the daemon. When it cannot start or ends on its own,
such as when polkit refuses the lock, the daemon records a `keep_awake_failed`
alert. It tries again only once it wants another lock or none, or the config
reloads.

Once the platform announces a sleep, the daemon starts no inhibitor until the
machine wakes. An inhibitor it already holds stays.

## Finishing turns

Once the user walks away under `finish`, the machine admits no new work. The
[agent queue](queue.md) starts no agent, restore, CI job or review, and the
hub's [placement](network.md#placement) skips the machine. Queued work waits for the user's
return.

Running turns go on. Once they end, the machine sleeps, and its sleep announcement hands what is left to
the [hub](network.md#sleep-announcement).

## Handing work over

Under `handover`, the machine hands its work over once the user walks away or
it is about to sleep, as when its lid closes. It then admits no new work, as
under `finish`.

On a machine joined to a hub, other than the hub's own, the spaces with
something to do go to other machines as a [hand-over](network.md#hand-over) sends
them. A space has something to do while its agent works on a turn, waits in the
queue to be restored, or waits there to start for the first time. Its agent stops as `shoal stop` stops it, saving its
session, and its final package goes to the hub, which continues it on another
machine. Spaces with nothing to do stay,
and the sleep announcement covers them. An alert says where each space went.

The machine stays awake until the hub confirms every package, for at most 10
minutes. Before a sleep, the hand-over takes most of the time the platform
allows and leaves the rest for the sleep's announcement. The machine may then
sleep. A shutdown meanwhile, even during the hand-over, [tells the hub](network.md#shutdown)
of the spaces still here.

Once the user is back, or the machine wakes from such a sleep, it admits work
again. It retires its copies of the spaces that went, as after any takeover.

### A closed lid

What closing the lid does depends on the level in effect:

- `off`: the machine sleeps as the system is set to.
- `handover`: on Linux, the daemon holds the lid switch while the machine
  would hand work over: it is in a hub and is not the hub's own, a space has
  something to do, and no hand-over has finished since the user was last
  here. Closing the lid then hands that work over, and the machine sleeps
  once the hub confirms every package, or after 10 minutes. Otherwise the
  machine sleeps at once.
- `finish`: the inhibitor holds the lid switch while agents have work. Once
  the lid closes, only working turns hold it, and the machine sleeps once
  they end.
- `work`: the inhibitor holds the lid switch while agents have work.
- `always`: the inhibitor holds the lid switch.

A suspend the daemon does not hold off gives a hand-over only logind's
`InhibitDelayMaxSec`, 5 seconds by default. Such a suspend comes from
`systemctl suspend`, from an idle suspend, or from a desktop that holds its
own lid-switch lock and suspends the machine itself. Raising
`InhibitDelayMaxSec` in `logind.conf` gives the hand-over more time.

On macOS, a closed lid sleeps a Mac that is not in closed-display mode,
whatever the level. The hand-over then gets the time IOKit's will-sleep
notification allows.

## Pausing a machine

```sh
shoal pause                    # Stop all work here, send it elsewhere, admit nothing new
shoal unpause                  # Admit work again and restore what stayed
shoal pause --machine desktop  # Another machine of the network, by number, name or ID
```

`shoal pause` frees a machine, such as a gaming PC, for its user at once. The
pause lasts through daemon restarts and reboots until `shoal unpause`. Only the
user's own terminal pauses or unpauses a machine, since that acts on every space
there. `--machine` pauses or unpauses another machine of the network through the
hub, and fails at once while that machine is offline.

A paused machine admits no new work, as under `finish`. Every agent stops as
`shoal stop` stops it, saving its session. On a machine of a network, the hub's
own included, the spaces with something to do go to other connected machines, as
under [`handover`](#handing-work-over).

The CI jobs the machine runs end and run again elsewhere, as a
[sleep](ci.md#cut-off-by-sleep-or-shutdown) ends them.
Its running reviews wait in the queue again, and its demos stop.

A `handed_over` alert names where each space went, or why it stayed: the
machine is in no network, no other connected machine can take it, or its package
did not reach the hub in time. A space that stays is stopped with its session
saved.

The hub's own machine keeps routing requests, syncing default branches and
following the forge while paused. `shoal status` outside a space says since when
the machine is paused, and `shoal network ls` names each paused machine with
since when.

## Unpausing a machine

`shoal unpause` admits work again. The queue restores the agents the pause
stopped here. The machine retires its copies of the spaces that went, as after
any takeover.

An unpause is refused while the pause still stops work and hands spaces over,
until its `handed_over` alert arrives, since a space it sends would then run on
two machines.
