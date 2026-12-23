# Power

`shoal-power` reports presence, sleep and shutdown and supplies platform
delay locks. The daemon decides when to hold the machine awake, hand work
over or save agents. See [machine settings](../reference/machine.md) and
[shutdown recovery](../reference/load.md#signals-and-shutdown).

## Keeping the machine awake

Keeping a closed laptop awake can drain its battery and heat it in a bag.
Only the user can opt in. The default, `handover`, lets work continue
elsewhere when the user leaves. Without a hub it only holds back new work.
Under `work`, even a watched PR can keep the machine awake indefinitely.
Its next update may start a turn.

### Closing the lid

Logind's normal sleep delay can be too short to transfer work. While a
joined machine other than the hub has work to hand over, block the lid
switch alone. Blocking idle sleep too would keep an open laptop awake even
when nobody returned.

A closed lid starts hand-over. Keep the lid lock until the full inhibitor
takes effect, including if logind refuses the switch. Release the locks
when the hub confirms receipt or after ten minutes. Allow only one such
hand-over per absence so work that cannot move never holds the lid lock
indefinitely.

Other suspends may give only the sleep delay. Once logind announces sleep
it refuses new blocking locks, so wait until wake to start another. macOS
has no lid-only lock and normally sleeps on lid close.

### Keeping the decision current

Watch changes before reading the initial snapshot. Track each space's
contribution, including saved turns after the wrapper exits. PR activity
can go to an ancestor, so refresh both old and new ancestors on a move.
Rebuild after missed changes or a failed read. Keep the existing lock
during a read failure.

A temporary override from `shoal caffeinate` survives daemon updates and
ends at its deadline or the next wake. Acknowledge it only after applying
the change and waiting for any released inhibitor to exit. The user may
request suspend immediately afterwards.

Tie the inhibitor child to a pipe only the daemon keeps open so a crash
releases the lock. Alert on failure and [wait for a change](../reference/machine.md#sleep-inhibitor)
before retrying a refused lock.

## Saving agents before a shutdown

### The save-first stop

A wrapper can save an agent on hangup or termination, but shutdown may
kill the wrapper before it reports. On Linux use logind's shutdown delay
to stop work while wrappers can still report, then release it. Logind
bounds the delay. Without that announcement the daemon's termination
signal starts the same stop under the [service timeout](../reference/daemon.md#signals).
Skip the second stop if logind already initiated one.

Reconcile missing reports only after proving the processes ended, including
on the next boot. Queue interrupted work for [automatic restore](agent-lifecycle.md#automatic-restore).
An agent between turns waits for an update unless surviving work outside
its process group indicates an unfinished turn.
