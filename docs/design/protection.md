# Overload protection

[Admission](queue.md) predicts what fits. Protection responds to actual
pressure, including work outside Shoal. The daemon samples the machine,
asks the scheduling policy to order candidates and verifies what it can
stop safely. See [operator guidance](../reference/load.md) for thresholds,
alerts and recovery.

## Hard and soft resources

Running out of memory can kill processes. A full disk can prevent the very
writes needed to recover. Hold new work before either reaches its stop
threshold. CPU time, I/O bandwidth and GPU compute can be shared. Contention
can slow progress without requiring a destructive stop.

A missing sample gives no authority to stop work or assume recovery.
Reset that signal's timer. Keep warning, stop and recovery levels distinct
so one quiet sample cannot immediately restart everything.

## Overruns

On Linux, high usage can precede a stall. Sustained full stall means the
machine is already losing progress. On macOS use native pressure.
For an estimate overrun, disk-backed swap can buy time for builds to end.
Zram consumes RAM itself, so it provides no such allowance.

The [overrun policy](../../crates/shoal-schedule/src/overrun.rs) can wait
within both a byte and a time budget while work sheds memory or predicted
completions cover the shortfall. Where only work the kernel throttles at its
limit overruns, and no zram takes swapped pages into RAM first, the excess
goes to swap rather than RAM. The machine is then safe without a prediction,
and time adds no risk: wait while swap fills less than the byte budget and
stall stays low. Keep the stop level's share of the limit free in swap, so
the slice and the rest of the machine never meet a full swap. A long build near its limit would otherwise be stopped and
rerun into the same usage. Hold admission meanwhile. Once waiting
is unsafe, compare eligible runs at the same point in stop order. Prefer
the least lost work that frees enough. If none suffices, free the most.
Resample after acting because predicted savings can be wrong.

## Stop order

### Rank

Use the same snapshot as admission so a prerequisite keeps the rank it
inherited. Stop descendants before their coordinator. Exclude ancestors
whose children cannot be reached. The daemon filters this order for the
resource it needs. Sleeping an idle agent to free a slot must never stop
a working child. Disk exhaustion can require stopping every agent.

Treat unknown turn state, active subagents and work outside the agent's
process group as ongoing work. A workspace-owned [command](queue.md#who-owns-a-command)
can survive the agent sleeping, so it has its own place in the order.

### Stopping an agent

Persist identity and reason before signalling. The wrapper ends the process
group. The daemon verifies and stops escaped processes by execution identity.
A lost wrapper report proves nothing about those processes. Require proof
of exit before manual or automatic restore, and keep recovery state until
the replacement registers. See [unknown executions](../reference/load.md#unknown-executions).

## OOM scores

On Linux use stop order to bias the kernel's victim selection. A larger
process can still lose first. Keep the daemon, wrappers and terminal
servers able to report and recover kills. Refresh scores as rank changes
and include descendants so a build cannot escape scoring by spawning tools.

## Tiers

Keep the daemon responsive enough to stop work and agents responsive
enough to control builds. Linux places agents and tasks in separate slices
under the work slice. Their weights matter under contention. Nice and I/O
priority provide a fallback on systems without delegated controllers.
[Execution](execution.md#work-commands) defines scope ownership.

## Memory limit

The Linux work slice keeps the daemon and desktop outside a work limit.
Throttle at `MemoryHigh` before resorting to a kill at `MemoryMax`. The
default leaves room for compressed pages held outside the slice. Reapply
runtime settings on reload and reconcile drift. Development builds leave
the installed daemon's slice alone.

Check both host and work pressure. A healthy host can hide a saturated
slice and a healthy slice can hide pressure elsewhere. A configured limit
on macOS informs Shoal's decisions without a kernel cap.

## Work usage

Use the Linux working set, including swapped memory and active cache but
excluding inactive cache. Account separately for work outside scopes and
containers reported by the runtime. Separate admitted commands from their
agent when learning baseline memory. Summing process resident sizes can
count shared pages repeatedly, so avoid promising that much room at exit.

A missed container reading is a gap, not zero use. When the runtime does
not answer, or cannot read one project, each space keeps its latest read
until the usage sample's stale age. Until then its job holds what its
containers last held and the work's memory stays known. Past it, or before
any read, the space counts its processes alone with its CPU use unknown, so
protection still ranks its agent, and the work's memory is unknown. A
project counts as empty only when the runtime lists no containers for it.
A container that ends between the listing and its reading, or that has no
reading, leaves its project unread for that sample, since a replacement
may be missing from the listing. A space the runtime no longer lists has
no containers. Learning, and the rise of an agent's memory, take only
samples that measured a space's containers. A space that a sample could not
measure keeps its agent's baseline, peak and last notice. An agent's call
that ends on such a sample leaves its next call no baseline, since what the
agent held then is unknown. A project that starts while the runtime does not
answer stays missing until it answers, for at most the stale age.

On macOS a space's usage also counts what its processes started with a
cleared environment, which stopping the space does not reach (see
[process identity](execution.md#process-identity)). Stopping a run can then
free less than its usage showed, and resampling shows it. #6446 plans stops by
the memory they really free.

## Warnings

A warning gives agents a chance to reduce load. Target memory warnings at
large consumers when samples allow it. Never depend on a warning being
delivered before a stop. The daemon must still act if agents cannot reply.

## Disk protection

### Disk cleanup

Work per filesystem. Reclaim replaceable data before removing eligible
workspaces or retained results. Recheck actual free space after deletion.
Shared blocks mean estimated savings can exceed what the filesystem
returns. Keep the [cleanup sequence](../reference/load.md#disk-cleanup)
and normal removal safeguards together.

### Disk stops

Check state space independently of workspace enumeration. Hold admission
and notify wrappers in memory so a full database cannot block the stop.
A wrapper then restores after the stop its wait holds, since the store may
lack its record: a full disk refuses the write, and an idle stop that loses
to the signal forgets its own. A disk pass whose record the store refuses
leaves the agent to the signal rather than ask it to stop, so only a stop
request cancels that restore.
Refuse agent starts that bypass the queue until admission reopens, since
the signal would stop them at once.
Release the preallocated reserve beside the database before writing stop
records. Verify allocation after syncing, since sparse or compressed files
may reserve too little and some filesystems report blocks late.

Replace the reserve only when doing so leaves cleanup headroom. Require
a complete healthy disk sample before reopening admission. Stopping work
can itself make more outputs eligible for reset on the next pass.
