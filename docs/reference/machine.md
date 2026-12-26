# Machine power and pauses

Choose when Shoal should prevent sleep with
[`machine.keep_awake`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine).
Use [caffeinate](#caffeinating-a-machine) for a temporary change or
[pause](#pausing-a-machine) to stop work until you explicitly resume it.

## Walking away

Shoal treats a closed lid as your departure. On a docked machine with
the lid closed, or one without a lid, it uses idle time instead. Opening
the lid or returning to the keyboard ends your absence.

On Linux, logind's `LidClosed` says the lid is closed and its `Docked` that
the machine is docked. Logind's idle hint for the user's sessions says the
user is idle. A user without a session that takes input, such as one with
only its service manager's, counts as present.

On macOS, IOKit's `AppleClamshellState` says the lid is closed. A Mac is
docked when a closed lid does not sleep it, as with an external display. The
user is idle after as long as the system's idle sleep timer.

When Shoal cannot read the platform, the user counts as present.

## Keeping the machine awake

| Level | What keeps the machine awake |
| --- | --- |
| `always` | The daemon, even when idle |
| `work` | Working turns and watched PRs |
| `finish` | The same as `work` until you leave, then only [running turns](#finishing-turns) |
| `handover` | A [transfer to other machines](#handing-work-over) |
| `off` | Nothing in Shoal |

An explicit suspend can still put the machine to sleep. See
[A closed lid](#a-closed-lid) for platform limits.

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

Run `shoal caffeinate` from your own terminal to see the configured and
active levels and choose one. Use `shoal status` outside a space to see
which setting controls sleep. A remote machine must be online.

Each override replaces the previous one and survives daemon restarts.
It expires at `--until`, after `--for`, or by default when the machine next
wakes. Shoal then uses the configured level again.

The command waits up to 30 seconds for the change to apply. A timeout
leaves the override recorded.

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

With `handover`, leaving or an impending sleep blocks new work. A joined
machine other than the hub saves sessions and sends working turns and
queued starts and restores to the hub. Idle spaces stay behind. See
[Hand-over](network.md#hand-over) for exceptions and recovery alerts.

Shoal waits up to ten minutes for confirmation. During suspend it reserves
part of the platform deadline for the [sleep announcement](network.md#sleep-announcement).
A [shutdown](network.md#shutdown) reports any spaces still here.
When you return or the machine wakes, it accepts work again and
[retires transferred copies](network.md#retire-a-copy).

### A closed lid

On Linux the [inhibitor](#sleep-inhibitor) also holds the lid switch.
Under `handover`, Shoal can hold just that switch in advance so closing
the lid starts the transfer. This requires a joined machine other than
the hub with work to send. Once the transfer finishes or times out,
the lid can put the machine to sleep even if some work stayed behind.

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

Run these commands from your own terminal. A remote target must be
online. A pause survives daemon restarts and reboots. Check `shoal status`
outside a space or `shoal network ls` for the start time.

Pausing blocks new work, stops agents and saves their sessions. Even
the hub can [hand work over](network.md#hand-over). Check the
`handed_over` alert for each outcome. Spaces that stay remain stopped.

[CI jobs](ci.md#cut-off-by-sleep-or-shutdown) can run again elsewhere.
Reviews return to the queue and demos stop. A paused hub still routes
requests, syncs default branches and follows the forge.

## Unpausing a machine

`shoal unpause` admits work again. The queue restores the agents the pause
stopped here. The machine retires its copies of the spaces that went, as after
any takeover.

An unpause is refused while the pause still stops work and hands spaces over,
until its `handed_over` alert arrives, since a space it sends would then run on
two machines. A daemon restart during that stop leaves it unfinished: the next
daemon runs it again once the agents' wrappers reattach, and the refusal lasts
until it ends.
