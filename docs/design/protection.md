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

## Stall and shortage

Memory stall says that tasks wait, not why. They also wait while page cache
turns over, the kernel compacts memory, or a program outside Shoal meets a
cap of its own. Stopping or holding Shoal's work frees nothing those tasks
need. [`shoal_schedule::pressure`](../../crates/shoal-schedule/src/pressure.rs)
decides whether a stall counts, for protection, recovery and admission alike.

A stall counts on a side, the host or the work under its limit, while that
side is short of memory. The kernel must have evicted memory because that side
ran out, and one of these must hold:

- **Memory in use is past the recovery level**, `recovery.memory_used_percent`.
  The user's own setting says what is healthy.
- **What it evicts comes back.** Between two samples, at least half as much
  evicted memory was read back as was evicted, so tasks still use it. Page
  cache reads as available even while programs use it, so memory can thrash
  far below any level. This test does not depend on how much is in use or on
  the machine's size.

The work is also short wherever the host is. The host's reading never needs
the work to stall too. While another program thrashed the whole machine, idle
work read 0% stall, yet its memory could have relieved the host.

Judge both over ten seconds, the time the kernel's stall average covers. One
sample between two shortages then does not restart the stop timer, and a
one-minute average that outlasts its shortage holds nothing.

Unknown never counts as harmless. Without the kernel's counts, an earlier
sample or the work's reading, every stall counts and the levels alone decide.
Memory in use past its stop level stops work whatever the counts say.
Admission also ignores a judgement once the next sample is overdue. macOS
judges its own memory, compression included, so its native level stands.

`allocstall` and `kswapd`'s scans rise only when the machine itself runs out.
Since Linux 7.1, those of direct reclaim in `/proc/vmstat` also count groups
at their own caps, so they cannot tell the two apart. The bytes read back
count every group too, and what thrashes at its own cap reads nearly all of it
back. For the machine, suppose that everything `kswapd` did not evict came
back, and count only what came back beyond it against what `kswapd` evicted.
Where direct reclaim does nearly all of the machine's evicting, only memory in
use past the recovery level shows the shortage. In the recordings it was at
91% or more then.

### Measurements

`scripts/measure_pressure.py` records these cases in virtual machines with a
kernel and swap of their own. On Linux 7.3 with 944 MiB of RAM, swap at
150 MiB/s and work capped at 600 MiB:

| Case | Full stall, host / work | Available | Machine evicts | Counts |
| --- | --- | --- | --- | --- |
| Backup through the page cache, in or outside the work | 0% / 0% | 561–649 MiB | only outside | no |
| Program at its own cap of 120 MiB | 3% / 0% | 581 MiB | no | no |
| The same beside a program that fills the page cache | 4–8% / 0% | 534–543 MiB | yes | no |
| Work past its limit | 20–31% / 19–33% | 182 MiB | no | yes |
| The same with swap at 20 MiB/s | 32–74% / 37–76% | 192 MiB | no | yes |
| Work past RAM, without a limit | 26–53% / 29–56% | 0–32 MiB | yes | yes |
| Another program past RAM, work idle | 26–57% / 0% | 0–55 MiB | yes | yes |
| Work using a mapped file larger than its limit | 0% / 0% | 651–751 MiB | no | yes |

Thrashing read back 0.6 to 1.0 of what it evicted from 2 to 4 seconds after
it began to evict, and close to 1.0 once steady. Slow swap took longer, as
its queue still held evicted pages, but memory in use was past its level
throughout. A backup read back almost nothing until it read the same file
again. The mapped file thrashed without stalling: enough faults were served
that some task always ran, so neither the old rule nor this one stops work
for it.

In every recorded thrashing case, stall counts from the first sample that
passes the stop level, as it did before this rule. Protection therefore acts
no later. With `load = "balanced"`, stall passed its level 2 to 4 seconds
after the load began and stopped work 10 seconds later, before and after the
change. The recordings are the tests' fixtures.

This decides whether pressure is real, not whether a stop relieves it. The
[stop order](../reference/load.md#what-a-stop-must-free) leaves out work that
holds next to nothing, but not CI jobs. #6446 plans stops by what they free.

The guests compacted memory but did not stall on it. #6390 measured it on
laptop, with 31% of memory in use and 22 GiB available. Tests cover it with
made-up counts.

A program at its own cap can still count as a shortage while the host itself
evicts, as a backup makes it do. That takes memory in use past the recovery
level, or most of what is evicted coming back, as when the backup reads the
same data twice. Both err towards protection.

### Headroom

[Headroom](../../crates/shoal-schedule/src/headroom.rs) is what work may still
take before memory in use passes its stop level, for the machine and for
Shoal's work apart. macOS judges its own memory, so there the machine's ends
at the warning level, and nothing is left while macOS reports pressure. A side
that could not be read leaves the headroom unknown. It carries the time of
its reading, and work started since is not in it.

### What an action frees

Each pause and stop [measures](../../crates/shoal-schedule/src/relief.rs) what
it freed of the work's memory and how long that took. Swap speed, free swap
and the system decide it, so no figure is built in:

| Work holding 501 MiB, paused | Freed | Took |
| --- | --- | --- |
| Swap at 150 MiB/s | 491 MiB | 3.2 s |
| Swap at 20 MiB/s | 385 MiB | 19.1 s |
| No swap | nothing | |

A stop showed within 0.03 s in the same virtual machines. Shoal times a stop
until the command has exited, and takes it to free all that the command held
in RAM beyond its active page cache. On macOS nothing reads how much of a
command is in RAM, so stops there stay unmeasured.

Measurements with memory short are kept apart from those without, since macOS
frees little of a paused process before memory runs short. A prediction gives
the least of the latest eight. For a pause it scales the freed share and the
rate to the work at hand. A stop frees everything as its processes exit, so
before the longest exit measured it promises nothing.

A pause counts only what was in RAM as it began, without active page cache.
Whether it was enough for the command to stay paused still counts what was
already in swap on Linux. The daemon log gives both figures of each pause and
says where RAM alone would decide otherwise. #6446 replaces that rule with
what the waiting work needs.

A pause that a stop or a resume ends early counts too, by its rate until its
latest reading. Without those, only the pauses fast enough to finish would
predict, just where slow swap matters most. Such a pause only slows the
prediction: how much it would have freed in the end stays unknown.

It takes three from the last week that ran their course. With fewer, or while
nothing tells whether memory is short, it gives none.

None forbids planning on that memory, such as starting work because a pause
could make room. It never holds back an emergency stop, which then goes by
what the work holds.

The store keeps the measurements, since stops for memory pressure come days
apart and a daemon restarts more often. They stand only for the RAM and swap
they were taken with: once either changes in size, or swap moves between disk
and zram, the machine learns anew. A sixteenth more or less is no change, since
what the kernel reserves of RAM differs from boot to boot.

## Overruns

On Linux, high usage can precede a stall. Sustained full stall beside a
[shortage](#stall-and-shortage) means the machine is already losing progress.
On macOS use native pressure.
For an estimate overrun, disk-backed swap can buy time for builds to end.
Zram consumes RAM itself, so it provides no such allowance.

The [overrun policy](../../crates/shoal-schedule/src/overrun.rs) can wait
within both a byte and a time budget while work sheds memory or predicted
completions cover the shortfall. Where only work the kernel throttles at its
limit overruns, and no zram takes swapped pages into RAM first, the excess
goes to swap rather than RAM. The machine is then safe without a prediction,
and time adds no risk: wait while swap fills less than the byte budget and
stall stays low. Keep the stop level's share of the limit free in swap, so
the slice and the rest of the machine never meet a full swap. A long build near
its limit would otherwise be stopped and rerun into the same usage. Hold
admission meanwhile. Once waiting is unsafe, compare eligible runs at the same
point in stop order. Prefer the least lost work that frees enough. If none
suffices, free the most. Resample after acting because predicted savings can be
wrong.

### Overlap

Runs that share memory through swap may get more done together than in turn, or
less. While memory is short, the
[overlap judge](../../crates/shoal-schedule/src/overlap.rs) measures which,
over the last ten seconds:

| Pace | Evicted memory | Overlap |
| --- | --- | --- |
| kept | stays out | helps |
| lost | comes back | hurts |
| otherwise, or one is unread | | unknown |

Pace is the user CPU time the runs spend, against what they would spend with
memory to spare. System time is left out, since reclaim, page faults and zram's
compression raise it as work slows. With `n` runs, the pace is kept while
`pace × n > n − 1`: they then get more done than one run fewer at full pace,
which is what stopping one would leave. Paging uses the rule for
[shortage](#stall-and-shortage), and tells of the machine whatever runs come and
go, while pace starts anew with each.

Either alone misleads. A build that starts to link uses less CPU without being
slowed, and one that reads its input again pages without being harmed.

What the runs would spend comes from the forecasts of earlier runs, which
follow a run into its next phase. The share of it spent in user mode is what
each run showed while memory was to spare, and together the runs get no more
than the cores. A forecast that rests mostly on the run's own readings does not
count, since swap may have slowed those already. The runs' own speed while
memory was last to spare then serves, for as long as it was measured over and
while the same runs run.

With `full`, the allowance's ten minutes stand still while the overlap helps.
Its bytes stay as they are. `light` has no allowance, and `balanced` keeps its
two minutes whatever the answer.

Time under an unknown or harmful answer adds up over the whole overrun, so an
answer that flips never starts it anew. An overrun normally waits only while
runs are predicted to end in time. Once sharing memory has helped, an unknown
answer waits without that: it follows whenever a command starts or ends, or the
runs' own speed is too old to compare with. A full stall, a filled allowance and
the user's `overrun_*` settings end the wait whatever the answer. An overlap
that hurts is not stopped sooner for it: the answer is recorded and logged, and
#6446 decides what to stop. A run alone can wait the same way, but shares
memory with no other, so no answer is recorded for it.

Only `full` plans new work into swap. It does not while the running work reads
back what was evicted, nor where at least half of the latest three overlaps
measured on this machine hurt. Those are stored with
[what actions freed](#what-an-action-frees), and expire like them.

Known limits:

- An overrun without a predicted end is acted on at once, before there are ten
  seconds to measure over.
- Runs that go on long past their predicted end are still stopped, later than
  without this rule, and so lose more work. In replays under `full` of two
  builds with cold pages, those that ended up to twelve minutes late took about
  half the time, as none was stopped. Later ones lost 1,065 s of work against
  305 s, for the same total time.
- Work that thrashes on a mapped file without stalling is not stopped. New work
  is only kept from joining it.
- On macOS nothing reads user time or evictions per run, so every overlap is
  unknown.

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
slice and a healthy slice can hide pressure elsewhere. Judge each side's
[shortage](#stall-and-shortage) by its own readings. A configured limit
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

A warning gives agents a chance to reduce load, and tells every agent on the
machine why its builds wait. Send it as
[machine news](coordination.md#machine-news), once until the signal clears.
Never depend on a warning being delivered before a stop. The daemon must
still act if agents cannot reply.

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
