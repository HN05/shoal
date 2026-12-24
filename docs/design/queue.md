# Agent queue

**Policies rank snapshots. Each machine's daemon measures resources and
decides what can start.** Keep those decisions separate. The same policy
can then order live work and recorded workloads, and changing the order
cannot bypass a safety check.

The daemon builds a [snapshot](../../crates/shoal-schedule/src/snapshot.rs)
of work and dependencies. `shoal-schedule` returns ranks and their reasons,
space order and stop order without reading the store or probing the host.
Use the same dependencies for [queue order](../reference/queue.md#queue-order)
and [protection](protection.md#rank). Otherwise making room for urgent
work could stop its prerequisite.

## Limits

Serialize admission and changes to queue entries under one machine-wide
[claim](daemon.md#claims). Count tracked work, including starts in flight,
so concurrent requests cannot spend the same slot. Hold admission for sleep
without waiting for this claim. The platform can suspend before a slow
start releases it.

Write another subsystem's cancellation of restores, such as `shoal done`'s,
only while no one holds the claim. Retry without waiting for the claim on the
store's thread.

Take a space's item claim before this claim, as recording a completion does.
A resume of a done space's agent therefore takes the item claim first. A
resume of unfinished work takes no item claim, and its restore's transaction
withdraws a completion recorded meanwhile.

### What wakes the dispatcher

Subscribe before the first pass. Changes to work, dependencies, capacity
or hub offers can make an entry eligible. Coalesce changes during a pass
and run again afterwards. Time alone can also open admission, for example
when a recovery interval ends. An empty pass can skip the claim because a
new arrival wakes the dispatcher.

## Memory admission

Count limits cap concurrency but say little about how much memory a build
needs. Apply measured limits even under a fixed count. Distinguish missing
readings from disabled protection. See [admission rules](../reference/queue.md#memory-admission).

Reserve nothing for agents. An agent uses little memory itself, and the
builds that use much of it queue on their own. Holding agents for an estimate
left them waiting for hours behind builds while memory was free. The
machine's reading counts what an agent holds. Critical memory still holds
every start, since any process would make it worse.

For running builds reserve only growth beyond current use. Leave room for prediction errors and growth
outside Shoal. Count disk-backed swap against the error reserve only where
it can actually absorb pages.

## The target set

Walk running work and waiting builds together. The budget includes room below the
warning threshold and memory recoverable from eligible running work. Winning
a place in this set does **not** make those bytes free. Wait for measured
room before starting. Work held by another limit cannot displace anything.

Running work wins ties within a priority and tier. This prevents two builds
from repeatedly displacing each other. A higher band may put an idle agent
to sleep or [pause or stop a command](../reference/run.md#paused-commands).
Respect the band even if a policy orders waiting entries differently.

### Memory over time

Two builds can fit together even when their peaks add up to more than
the budget, provided the peaks occur at different times. Add profiles
step by step from now, using the maximum within each step. Bound the
lookahead by carrying the highest later demand into the tail. Truncating
it to zero would let long builds overcommit the machine.

### Bookings

A large build could starve if smaller builds took every byte as it became
free. Book the first waiting build that needs more memory. Project when
running builds finish, excluding pauses. Do not credit their entire process
tree at exit. Shared pages, swapped pages and retained cache can make that
estimate dangerously optimistic.

Let lower builds pass if they finish with margin before the booking or fit
beside it then. With unknown duration only the latter is safe. If the head
already claimed its memory and awaits displacement, use the remaining
budget beside it. Subtracting its claim twice would leave usable memory idle.

An agent passes a booking. Its memory can delay the booked build, but waiting
work ranked by priority would otherwise starve agents that need no room. The
builds it starts wait their own turn.

## CI jobs

Jobs share memory admission with commands and seed builds but have a
separate count limit.
Rank them with the work they serve. A temporary task space would give the
job an unrelated priority. See [job admission](../reference/ci.md#job-admission).

### Expected memory

Use a median of recent complete peaks so one exceptional run cannot dominate
a stable job. Add a margin learned from past underestimates in bytes. A
variable build needs more slack than a steady one with the same median.
Compare each run only with earlier runs. A stopped run provides a lower
bound on its peak, never a complete sample.

## Commands and seed builds

### Who owns a command

A workspace runner lets an agent sleep without losing a build or its queue
position. Keep the follower separate so it can relay output and interrupt
the run. Preserve attached execution when input or caller lifetime matters.
[Run ownership](../reference/run.md#runs-apart-from-their-caller) describes
the cases. Verify the old process tree is gone before any retry.

On hand-over carry the command, relative directory, first arrival and
portable caller overrides. Omit machine paths and login state. Mark runs
as carried before stopping them to avoid delivering a spurious result.
Return results locally if the space stays.

### Concurrency

A command that follows a jobserver can start when one job fits. Increase
parallelism as measured room allows and withdraw tokens as jobs finish.
Tools that ignore tokens must eventually count at their full estimate.
Nested runs share admission so a script cannot wait for memory it holds
itself.

### Expected memory by jobs

Fit a fixed cost plus a cost per job from complete runs at observed job
counts. Dividing the entire peak by the job count would spread fixed
overhead across workers and underestimate a single job. Keep a margin for
errors and respect the lower bounds left by stopped runs.

### Concurrency at start

Some tools accept a job count only at launch. Keep detection, argument
handling and attribution of memory outside the process tree together in
`shoal-core`'s `build_tools`. Choose concurrency before spawning these tools
because a later token withdrawal cannot slow them down.

### Waiting commands

Keep the first arrival across retries. Otherwise repeatedly displaced work
could never reach the front.

### Paused commands

Measure the share of resident memory actually freed. When recent pauses
free less than half on average, stop instead. Expire that judgement so
the machine can try again after conditions change.

Pause only when the platform can reclaim
memory and the command tolerates suspension. Bound pauses because a frozen
build may hold a lock the higher-ranked one needs.

### Commands that run long

Exclude pauses from elapsed time. A delayed command may be hung, but
ending it automatically could destroy progress. Send the agent one
[alert](../reference/run.md#commands-that-run-long) identifying the run.

### Work that waits for its seed

Only wait for a [seed](repositories.md#seed-waits) matching both build
inputs and execution environment when no kept snapshot suffices. Leave
the consumer ranked but reserve no memory for it. Its seed needs that
room and inherits its place. An unused seed can use spare capacity only.

## Upstream limits

Hold matching accounts, upstreams and models so a rate limit does not
idle unrelated agents. Share limits for configured upstream credentials
through the hub. Keep the reason separate from local resource pressure.

### Probes

A restore could otherwise wait for a reset long after capacity returns.
For a configured key, replay a retained refused request sparingly, respecting
retry delays and other machines' probes. Read only enough to detect success
and discard the response. Never deliver it as an agent turn.
See [upstream waits](../reference/queue.md#upstream-limits).

## Restores

Wait for proof the previous processes ended. A surviving wrapper can carry
out the restore. Without one, the daemon arranges a new launch. Preserve
the stop reason because it determines [what must happen first](../reference/queue.md#what-a-restore-waits-for).
An unreachable hub is transient. Requeue the restore until the link returns.

## Blockers

Serialize edits with admission and recheck waits before claiming worktree
creation. Once preparation starts it can finish. Keep explicit blockers
separate from automatic groups by assigned issue. Clearing one group can
make work possible but cannot override an explicit wait.

Keep permanent IDs after unfinished work disappears. A reused space
number or missing hub entry cannot prove completion. Require confirmation
at the current HEAD. See [changing waits](../reference/queue.md#blockers).

## Starting entries

Hold the slot through registration, with a bounded grace period for terminal
handoff and daemon restart. Match registration and failure to the specific
start. A detached worker can outlive cancellation and report after a new
attempt already owns the space.

The [queue model](../../crates/shoal-agents/specs/queue.qnt) checks launch
ownership, cancellation, blockers and slots across restarts. Test ranking
independently over snapshots. The model deliberately leaves order open.

## Pooled starts

Rank hub offers alongside local entries in one pass. A separate bidder
could promise a slot or memory that local admission just spent. Reserve a
slot for a start and memory for a CI job while bidding, but displace nothing
until the hub grants the work. Release
a losing bid. If a dependency blocks assigned work, keep the assignment
and release capacity until it clears.

## Measuring scheduling changes

### Curves

Record how memory, CPU, concurrency and programs change over each run,
including interrupted ones. Keep peak memory and mean CPU per step.
Program names and concurrency help distinguish compilation from testing
without storing command lines in the curve.

### Prediction

A peak alone cannot tell whether a build has finished compiling. Match
its observed curve against earlier complete runs of the same key without
OOM kills. Compare memory and CPU per unit of concurrency so changes in
parallelism do not look like different phases. Predict remaining demand
from similar runs. Keep the estimate when history is insufficient.

A daemon restart loses the curves the daemon followed. A command's wrapper
records its own curve, so it sends that curve when it asks for admission
again, and the new daemon matches from it. A curve rebuilt from the
reconnect would place the run's start at the wrong point.

### Replay

Replay recorded arrivals against a simulated clock and machine using
recorded curves. Keep replay in `shoal-agents` so it calls the daemon's
admission code with the same snapshot policies. A separate implementation
in the policy crate would drift and measure a different decision.

### Pooled work across machines

[Network replay](../../scripts/replay_network.py) compares placement using
recorded waits and runs across machines. Treat results as estimates.
Reordering can change cache state, memory pressure and future arrivals,
which historical samples cannot predict.
