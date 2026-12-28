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
bound on its peak, never a complete sample. That bound raises only the
reruns of its own request. Other requests learn of it as one miss among
their key's misses, so one request cannot set a whole key's floor.

Count each request once in a margin, at its largest miss. A wrapper's
reruns after a stop repeat the same work, so one request that grew past
the machine would otherwise set the margins of its key's later runs as
though several had. Take a key's own misses only once there are enough
that the margin's quantile no longer reads the largest of them: 11 at the
estimate's 0.9 and 21 at the job model's 0.95. Fewer take their family's
or their repository's misses instead. A repository with too few misses in
all can still let one runaway request hold its later runs high until more
runs arrive.

Keep a CI job's runs by its repository, workflow, job name and the full set
of `runs-on` labels it asked for. One job may build in full on one set and
only acknowledge an attested result on another, and enough tiny runs would
otherwise pull the full build's median down. The set is spelled as the forge
matches labels, in lower case on GitHub, and ignores order and repetition.
Different sets stay apart even where one runner takes both, since the labels
are all that is known of a job before it runs. Estimates, job models, floors,
curves, recorded waits and replay all read this key.

A job that borrows its repository's misses, job cost or forecasts leaves out
the runs of its own workflow and name on other labels. Those are the runs
most likely to do other work under the same name. Every other job, command
and seed build still counts. Without any left, the job stays unknown.

The upgrade that added the labels discarded the CI runs kept before it. Their
keys may mix several sets, and guessing one would carry the mixture on. Each
set learns from its own runs, and the recorded waits of the discarded runs
stay without naming a run, so a replay leaves them out.

## Commands and seed builds

### Who owns a command

A workspace runner lets an agent sleep without losing a build or its queue
position. Keep the follower separate so it can relay output and interrupt
the run. Preserve attached execution when input or caller lifetime matters.
[Run ownership](../reference/run.md#runs-apart-from-their-caller) describes
the cases. Verify the old process tree is gone before any retry.

A runner reports its end once, and the daemon may be away or refuse the
write. So the runner first writes the result beside the run's output. Once
the runner exits, the daemon reads that file. Without one, the run ends
lost: an exit code guessed for it would send the agent after a failure
that never happened. The daemon retries a refused end with backoff until
the store takes it, so a full disk only delays the agent.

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
errors and respect the lower bounds a rerun's own stopped runs left.

### Concurrency at start

Some tools accept a job count only at launch. Keep detection, argument
handling and attribution of memory outside the process tree together in
`shoal-core`'s `build_tools`. Choose concurrency before spawning these tools
because a later token withdrawal cannot slow them down.

### Waiting commands

Keep the first arrival across retries. Otherwise repeatedly displaced work
could never reach the front. The command's own process holds that time and
sends it with each request, since the daemon keeps waiting commands only in
memory and a restart would send them all to the back.

Give each request its own UUID alongside the local sequence number.
Two machines can issue the same number, and a daemon restarts its count.
Even a single match for a number can be the wrong command if the listed
request has since left the queue.

### Paused commands

Measure the share of resident memory actually freed. When recent pauses
free less than half on average, stop instead. Expire that judgement so
the machine can try again after conditions change.

Pause only when the platform can reclaim
memory and the command tolerates suspension. Bound pauses: a frozen build
may hold a lock that work no detector sees waits for.

### Waits between commands

A frozen holder can block the command admitted in its place, so neither
progresses ([#5534](https://git.henriknordvik.com/HN05/shoal/issues/5534)).
Keep detection apart from the decisions. Detectors report what each look
saw. [`dependencies`](../../crates/shoal-schedule/src/dependencies.rs)
keeps the waits and decides what they ask of ranking and admission.

Distinguish observations from inferences. The kernel's lock table names
the holder and every blocked process, so its waits are confirmed. A stall
beside a paused command of the same workspace only raises a suspicion.
Neither low CPU nor a shared workspace proves a dependency.

A confirmed wait propagates rank from waiter to holder through chains and
cycles, as other dependencies do, but leaves the holder's space as it is.
Only the blocked phase ranks higher. Count the waiter at what it holds and
defer the rest of its curve until its holders are predicted to end. Work
it can do meanwhile still counts as measured. A running waiter behind a
paused holder gives way first. Its memory serves nothing until the holder
resumes, and otherwise the holder's resume could not displace work of its
own band.

A suspicion may inform timing, but never holds anything indefinitely or
changes rank for good. A probe ranks the paused holder with the waiter so
admission can resume it, and lasts no longer than the suspicion. Only
looks that measured both commands' CPU time settle it. A waiter that moves
corroborates the guess, and the holder keeps the waiter's rank until the
suspicion lapses. A still waiter proves nothing while its holder works,
since the holder may release only at the end of that work, so the probe
goes on. A holder that runs idle beside a still waiter frees nothing, which
refutes the guess. A probe whose holder never ran settles nothing. Probe
each waiter's holders one at a time so progress names the holder, and give
each suspicion one probe. A suspicion lapses after a fixed time and its
pair rests as long, as it does after a refuted or outlasted probe, so a
wrong guess cannot keep resuming a command.

Waits live in memory. Every look replaces the waits of each source it
read, and a source missing from a look ends its waits. A restarted daemon
therefore sees again only what still holds. A wait ends with either
command, and a PID counts only while its process keeps the identity the
scan found, so a reused PID names no command. Commands that wait for each
other neither yield nor get probes, since resuming one frees none.
[`command_waits.qnt`](../../crates/shoal-agents/specs/command_waits.qnt)
checks that the pair always has a way forward across looks, releases,
cancellation and restarts.

Detection misses waits on locks whose holder exited and left its
descriptor with a child, waits on lock files a tool polls, and every
direct wait on macOS. The kernel's table attaches a blocked request to the
first lock it conflicts with, so an exclusive waiter on a file several
commands hold shared waits only for one of them until it releases. [Cases](../../crates/shoal-schedule/src/dependencies/cases.rs)
record the scenarios for the schedule's and the queue's tests.

### Commands that run long

Exclude pauses from elapsed time. A delayed command may be hung, but
ending it automatically could destroy progress. Send the agent one
[alert](../reference/run.md#commands-that-run-long) identifying the run.

### Work that waits for its caches

A launch, command or warming [names the caches it
needs](../reference/setup.md#cache-requirements). Only wait for a cache's
[seed](repositories.md#seed-waits) matching both build inputs and execution
environment when no kept snapshot suffices, and only as long as the
consumer's patience for that cache. Judge each cache on its own, so one
wait's end leaves the others standing. A warming instead waits for every
pending warming it needs, since it would warm again after each.

Leave the consumer ranked but reserve no memory for it. The seeds it waits
for need that room, and each inherits its place ahead of the first
consumer awaiting that cache. A warming passes its place on to the warmings
it awaits itself. Derive all of it from the consumers waiting now, so
an expiry or cancellation withdraws exactly its own demand with nothing to
undo, and a restart can lose none. An unused seed can use spare capacity
only.

Patience counts from when an entry queued. Wake the dispatcher at the next
deadline, since its periodic sweep is coarser than a short patience.
[`warming_waits.qnt`](../../crates/shoal-agents/specs/warming_waits.qnt)
models expiry, cancellation, nested warmings, manual starts and restarts.

Wait before admission only. Admitted work holds the memory its seed
build may need, so waiting then would block both. A build can become pending
after the admission, or the lookup before it can fail.

### Exclusive caches

An [exclusive cache](../reference/setup.md#exclusive-caches) has one directory,
which one consumer writes at a time. Claim all of a consumer's exclusive
caches in one transaction as the queue admits it, or none. Waiting work then
holds nothing, so two consumers that need each other's caches cannot block one
another, and work held for a cache reserves no memory.

A cache that waiting work needs goes to no work ranked below it, or a stream
of small consumers could keep one of its caches busy forever. Work held back
for another reason, such as a warming it awaits, claims no place, so that
warming can take the cache it fills. Queued work that awaits no warming
therefore goes ahead of a speculative one, while patient work lets its warming
go first.

Never stop a warming that holds a cache. Let it finish at the rank of the
first consumer it holds up, whatever that consumer's patience, since patience
says how long to wait for useful outputs and not whether to respect a writer.
A start that skips the queue's limits skips no holder either.

A command that holds a cache ranks at least as high as the work waiting for
it, as with [other waits between commands](#waits-between-commands). A command
paused for higher-ranked work keeps its cache, so at its own rank it would
hold up an urgent consumer behind all work ranked between them. A warming that
waits passes on the rank of the work that needs it, and a speculative one
passes on none.

Store claims, since writers outlive the daemon. A claim names its holder, and
goes only once that holder's processes are proven gone:

| Holder | Released |
|---|---|
| Admitted work that registered no execution | when its admission ends, and at the daemon's start; it runs nothing before it registers, and registering without its claim fails |
| An execution | with its record, which stays until its processes are proven gone |
| A warming | once its build ended and removed its container, and no process marked with the claim is left. The dispatcher kills any that is. A later daemon does both for an earlier one's warmings |

New worktrees may not name one. The agents and terminals of a workspace keep
their environment for as long as they run, so a claim would last as long as
the workspace or end under its writers.

A sweep deletes the empty directories that `access = "none"` gave to ended
claims. [`exclusive_caches.qnt`](../../crates/shoal-agents/specs/exclusive_caches.qnt)
models competing claims, awaited and speculative warmings, manual starts,
cancellation and restarts.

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

The agent takes over its entry in the transaction that records the agent
and continues a restart that the entry starts. A running agent then never
keeps a starting entry, which would take a second slot. When the store
refuses that transaction, the daemon forgets the execution and refuses the
wrapper. The entry stays starting until the worker reports the failure.

A host can accept a command that its place never runs. The daemon's worker
therefore holds the entry until the place reports that it runs the launch or
restore. Without a report, the worker fails the entry with what the place
shows. Once a restore runs, it reports its own failures.

The [queue model](../../crates/shoal-agents/specs/queue.qnt) checks launch
ownership, cancellation, blockers and slots across restarts. Test ranking
independently over snapshots. The model deliberately leaves order open.

## Pooled starts

Rank hub offers alongside local entries in one pass. A separate bidder
could promise a slot or memory that local admission just spent. Bid only
where the work fits now without displacing any, and reserve its slot, and a
CI job's memory, once. An offer refused for room takes no turn from local
work, since any machine may take it. The reservation ends with the bid,
[three seconds later](hub.md#bids) at the latest. List it, so held-back work
can name what holds the room. If a dependency blocks assigned work, keep the
assignment and release capacity until it clears.

Weigh a granted CI job at its rank, as any other build. One that no longer
fits waits behind an earlier booking or books its own start. Going first
would let it hold all the room left on a busy machine while higher-ranked
commands wait. Its claim counts it under the job limits already, so those do
not hold it back again.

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

A prediction only lowers what a run counts at. It never counts a run above
what the same run at the same concurrency counts without it, even where its
margin outgrows the run's estimate. Take that margin from what covers most
of the key's recent misses, not the largest: one run that grew without
bound would otherwise hold every later run of its key at its own size.

A daemon restart loses the curves the daemon followed. A command's wrapper
records its own curve, so it sends that curve when it asks for admission
again, and the new daemon matches from it. A curve rebuilt from the
reconnect would place the run's start at the wrong point.

### Forecasts

[`shoal_curves::Outlook`](../../crates/shoal-curves/src/outlook.rs) says what
a run will hold and use in each step ahead, and when it ends. The daemon and
the replay follow every command, CI job and seed build with it. Admission
still counts by the [estimate](#expected-memory) and the
[prediction](#prediction) above.
[#6443](https://git.henriknordvik.com/HN05/shoal/issues/6443) moves it over.

- **Matching.** Keep a probability for each step of each earlier run that
  the run has got there. Each new step moves it on and weighs it by how alike
  the two read in memory, CPU, jobs and programs. The run may pause at a
  step, pass several, jump elsewhere or turn into another run. Phases can so
  be skipped, repeated or reordered, and a wrong match is left again. No tool
  or phase has a name here. Programs count only where several runs ran them.
- **Less CPU.** A run that gets less CPU than an earlier one did may do the
  same work slower, so less CPU counts against a match less than more does.
  Pauses are taken out of the time, and an unread step says nothing.
- **Which runs.** The latest 20 of the same work, then similar runs up to 20
  in all and at least 10, then one of each of 10 other keys of the
  repository. The same work is a `shoal run -- …` command with the same
  arguments, or a configured command that had arguments both times or
  neither time. Similar runs are those of the command's family, or of the
  configured command otherwise. A record says whether a configured command had
  arguments, never which. One kept before that counts as similar. A CI job
  never reads its own workflow and name on [other labels](#ci-jobs). The store
  keeps the latest 20 of each kind, however many of the other came since.
- **Size and timing.** Each step ahead has a likely amount and a high one
  that nine in ten runs stay within, those that have ended by then included.
  The high one takes each earlier run's most over the time in which that step
  may come. Room for a peak lasts as long as the peak may still come, and goes
  once every likely match is past it, however uncertain the end.
- **Margins.** Room in time and room in size are learned apart. When a run
  ends, a forecast made from the runs before it is checked against it with
  several margins of each. Later runs take the pair that would have done
  best. Each run weighs the pairs against its own best, so a run that no
  margin foresaw sets none.
- **One request, one run.** Reruns after a stop repeat the same work, so only
  a request's latest run counts.
- **Interrupted runs.** They ran *at least* that long. One can leave the end
  unknown, but never sets it. The end is unknown rather than extrapolated
  where the runs that got as far were all cut short.
- **No evidence.** A run that no earlier run resembles goes by its own
  readings: what it holds, and at most as much growth in the time ahead as in
  the same time before. It is unfamiliar until what its first half said held
  for nine in ten steps of its second, over at least 11 steps. Fewer than 11
  would have to hold in every one to show a share of nine in ten. That takes
  22 steps, about two minutes at 5 seconds each. A step is 1/240 of the
  longest earlier run where that is longer, so beside runs of 40 minutes it
  takes about four. Once
  [#6443](https://git.henriknordvik.com/HN05/shoal/issues/6443) admits by
  outlooks, no other unfamiliar build starts in that time. A run yet to start
  is unfamiliar without a run of its command or its family, and goes by those
  alone. The repository's other runs count once it turns out to resemble one.
- **Jobs.** Runs at different jobs show how memory, CPU and time change with
  them. While all ran at the same jobs, more jobs are taken to need more
  memory and save no time, and fewer to save no memory.

`Expected::finish` gives the [chance of finishing](#chance-of-finishing)
within any time.

A demand is the run's whole use at that time, never what it adds to what it
holds. It never falls to nothing past the evidence.

`run_usage::outlooks` replays recorded runs of `test` and `test-affected`,
each from the runs before it alone and each run counted once. The tests check
ten points of each run. These figures check every step, and compare only
steps in which the run still ran:

| | `test` | `test-affected` |
|---|---|---|
| Forecasts and runs | 1,444 of 44 | 1,632 of 69 |
| Steps that stay within the high amount | 90% | 93% |
| Forecasts whose run stays within it to its end | 70% | 64% |
| Most memory above it otherwise, median and nine in ten | 0.5 and 3.1 GiB | 0.3 and 3.8 GiB |
| Ends by the late end, where one is known | 86% | 90% |

The forecasts have limits:

- The high amount covers each step on its own. Whoever books whole runs must
  allow for how far they pass it. The largest miss was 16 GiB for `test`. For
  `test-affected` it was 119 GiB, in the last run of a request that ran away,
  and about 9 GiB in any other run.
- The late end holds less often than nine in ten where the forecast rests on
  few runs: about 80% at 1.5 or fewer, by `Evidence::runs`, and about nine in
  ten above. The longest of *n* runs outlasts only about *n*/(*n*+1) of
  later ones. Trusting each reading less did not help: `test` gained about four points
  and `test-affected` lost three, with more ends unknown. Nothing is added to
  the late end to make up for it.
- One request that ran away among fewer than ten still sets the high amount
  of a run yet to start, since it is more than one in ten.
- A configured command's runs with arguments share one history, whatever the
  arguments. A filter of `test` that takes 6 seconds and one that takes 900
  are told apart only once they run.
- Commands report no programs while they run, so only CI jobs match by them
  live.
- A first run of an unusual kind is recognized only once it differs.

#### Chance of finishing

`Expected::finish` weighs the possible endings at the proposed jobs, from
where the run is now. `Finish::within` gives the chance that the run finishes
within a time, and `Finish::by` the least time that reaches a chance. Both read
the same estimate, so more time never lowers the chance and a higher chance
never takes less time.

- **Two bounds.** `at_least` counts the endings known to come within the time.
  `at_most` leaves out only the courses known to last longer. What lies
  between is unknown. A run known to last longer has 0 and 0, and one that
  nothing tells of 0 and 1. `by` reads `at_least`.
- **Interrupted runs.** They rule out an end until they were cut short. Then
  their chance goes to the runs that lasted longer, or becomes unknown where
  none did.
- **Overruns.** A run past the end of those it resembled moves to the ones that
  got as far. Where none did, its end is unknown, never ruled out.
- **Jobs.** Where no earlier runs show what jobs save, fewer jobs take between
  as long and as much longer as they are fewer. More jobs take between as long
  and as much less as they are more. The bounds lie apart by that.
- **The late end.** It is `by(0.9)` with the learned room in time added. That
  room is learned from when phases held their memory, and the chances leave it
  out. The likely end is `by(0.5)`, except that where nothing shows what fewer
  jobs cost, it takes them to cost no time.
- **Active time.** The time starts at the last step the forecast read, up to
  one step of the matching ago. Callers allow for waits, pauses and slower
  progress on a busy machine, and decide what an interruption costs.
- **Before the start.** The chances are those of a run like the earlier ones.
  `Evidence::unlike` says how likely it is not.

`run_usage::outlooks` forecasts each recorded run from those before it, before
it starts and after 1, 2, 5, 10 and 15 minutes, for 1, 2, 5, 10, 15 and 20
minutes ahead. A run counts at each age it reached. The share that finished is
a product-limit estimate too, which counts a run cut short until it was. For
`test-affected`, the mean bounds and the share that finished were:

| Active for | Runs | Within 5 minutes | Within 10 minutes | Within 20 minutes |
|---|---|---|---|---|
| Not started | 106 | 7%, finished 7% | 36%, finished 35% | 73%, finished 71% |
| 1 minute | 104 | 9–10%, finished 6% | 38–40%, finished 38% | 75–86%, finished 74% |
| 5 minutes | 94 | 27–30%, finished 30% | 44–50%, finished 46% | 81–90%, finished 83% |
| 10 minutes | 61 | 24–29%, finished 21% | 58–70%, finished 55% | 76–93%, finished 89% |
| 15 minutes | 39 | 51–53%, finished 44% | 67–72%, finished 67% | 77–86%, finished 86% |

Over every age and time:

| | `test` | `test-affected` |
|---|---|---|
| Forecasts of a time | 792 | 3,030 |
| Asked past where the run was cut short | 11% | 12% |
| Mean distance between the bounds | 5 points | 5 points |
| Bounds more than 50 points apart | 4% | 3% |
| Finished, outside the mean bounds by | 5 points | 1 point |
| Finished where `at_least` was 80% or more | 92% | 85% |
| Finished where `at_least` was 90% or more | 92% | 87% |
| Finished where `at_most` was 20% or less | 23% | 5% |

Four more forecasts, all of `test-affected` runs, found the run unfamiliar.
Adding the learned room in time, or spreading each end around its time, brought
the chances no closer.

Limits:

- A chance near 1 holds less often than it says, about nine times in ten. Few
  earlier runs tell of rare long ones.
- A run past its likely end finishes later than foreseen: within 10 minutes,
  44% of such `test-affected` runs finished against 54 to 69% foreseen. One
  that reads the same throughout looks as if it repeats the step it is in, so
  it seems about to end for as long as it goes on
  ([#6706](https://git.henriknordvik.com/HN05/shoal/issues/6706)).
- `test` has 58 runs, only six of which lasted 5 minutes, so its figures for
  running ones are rough. After 1 minute, 27 to 33% were foreseen to finish
  within the next and none did.
- Nearly all recorded runs that name their jobs ran at one, so nothing here
  measures the chances at other jobs.

#### Why a record leaves arguments out

Storing keyed digests of a configured command's arguments would tell its
filters apart. 1,856 whole runs of four `shoal run -- cargo …` families, whose
arguments are recorded, showed too little gain for a secret to keep. Each run
was forecast from those before it, and compared with one history for the whole
family. The ranges are 95% intervals that take the runs as independent:

| Change in error | Same arguments first | Then those sharing most words |
|---|---|---|
| Memory before the start | +1% (−1 to +2) | +18% (+13 to +22) |
| Memory while running | −1% (−2 to +1) | +4% (0 to +8) |
| Likely end before the start | +2% (−1 to +5) | +7% (+1 to +13) |
| Likely end while running | −2% (−4 to 0) | −22% (−29 to −15) |
| Late ends that held, 97% with one history | 97% | 88% |

The same arguments helped once they had run five times: the likely end missed
by 11 to 12% less. After one run, it missed by 25% more before the start.
Filling similar runs up to 20 matters too: with 10, memory before the start
missed by 5% more than one history. Configured commands may differ from
these runs. The replay prints how many of their runs passed the high memory
forecast for them, with and without arguments. Clearly more misses among those
with arguments would reopen the question.

#### Runs together

`Demand::together` says what several runs hold and use at once. The likely
amounts add up. The room above them adds up by its squares, as for misses that
have nothing to do with one another. Reserving every run's high amount would
keep room for all their peaks to come at once.

Misses were measured to be close to independent. Over 12 days of one machine's
runs, each run was forecast from those that ended before it started, and
compared every two minutes with the runs that really ran beside it. The
correlation of their misses, with 95% intervals over blocks of six hours:

| Pairs of runs | Memory | CPU |
|---|---|---|
| Similar commands | 0.07 (0.05 to 0.10) | 0.08 (0.00 to 0.15) |
| Different commands | −0.01 (−0.02 to 0.00) | 0.02 (0.00 to 0.05) |

Allowing for any correlation forecast worse, on the earlier and the later half
of the days alike. Of the 25,398 steps in which two or more runs still ran:

| | Every high amount | Room of the largest alone | Together |
|---|---|---|---|
| Memory that stays within it | 97% | 93% | 95% |
| CPU that stays within it | 92% | 90% | 91% |
| Memory room above the likely amounts | 5.0 GiB | 3.1 GiB | 3.6 GiB |
| Forecasts passed somewhere ahead, memory | 13% | 25% | 20% |
| Most memory above it then, median and nine in ten | 0.9 and 3.1 GiB | 1.1 and 3.3 GiB | 1.0 and 3.2 GiB |

Room for the largest alone takes less memory, but it doesn't grow with the
number of runs, and among similar commands CPU stays within it in only 89% of
steps.

Nothing is learned here, so a runaway request changes no other runs' room. Of
the recorded `test-affected` runs, five drawn at random keep a median of 4.5
GiB of room with the runaway among them and 4.4 GiB without. The most they
pass it by is 116 GiB with it and 9 GiB without.

Limits:

- The likely amount of runs together is above their median, more so the more
  there are. They held at most that much memory in 65% of steps for two runs,
  71% for three or four and 74% for five to eight, against 59% for one. For
  CPU it was 58%, 66% and 73%, against 53%.
- A record doesn't name the space a run was for, so runs of the same change
  were not measured apart. One commit's CI jobs may miss together.
- Few steps had five to eight runs at once, 1,755 of them, and hardly any
  had more.
- Admission had chosen the runs that ran together, and stopped some.

### Planned starts

[`shoal_schedule::plan`](../../crates/shoal-schedule/src/plan.rs) places
waiting builds by their forecasts. The daemon doesn't use it yet: admission
still follows [Bookings](#bookings) above.
[#6443](https://git.henriknordvik.com/HN05/shoal/issues/6443) moves it over.

- **In order.** Each entry takes the earliest start that fits beside the
  running work and every entry before it. A later entry fills a gap or runs
  beside an earlier one, and never moves it. Forecasts change, so each pass
  plans anew.
- **What fits.** In every step the likely demand of everything fits in RAM,
  and what may be needed above it in RAM and the swap allowed for it. Runs
  mostly miss independently of one another, so that room adds up by its
  squares. Runs of one commit may all miss together, so theirs adds up in
  full. So does the share by which the running builds together hold more than
  their starts foretold. CPU holds work back only where the caller gives a
  limit.
- **The room is not settled.** A high amount holds in nine of ten steps, not
  for nine of ten whole [runs](#forecasts), and builds pass each other in many
  steps.
  [#6443](https://git.henriknordvik.com/HN05/shoal/issues/6443) sets it from
  measured misses before the daemon uses it.
- **Beside agents.** Agents stay for as long as they like, so no entry waits
  for one. Above its likely demand, an entry asks for no more than agents and
  other programs leave. While they leave too little for its likely demand, it
  holds nothing back and other work runs around it. Each pass decides that
  anew, so an entry gives up its claim once agents grow into it.
- **Never idle.** While no build runs, a pass starts one if the likely demand
  of any fits in free memory. The replay counts the time in which that fails,
  up to the last build that runs.
- **Ends.** A run counts until its late end, and for good without one. One
  run in ten or more outlasts its late end, so a booking can still slip.
- **Work without a known end.** An entry that fits only once such work ends
  has no booking. It names the builds that have to end, and other work runs
  around it.
- **Overdue work.** Slips and work without a known end could hold an entry up
  forever. An entry is overdue once it was held up for longer than it is
  expected to take, or for ten minutes where nothing says. The first start it
  is booked for from then on is its due time, which stays as it is however
  later plans move the start. Until then, work passes only where it is
  forecast to end before the booked start, or could stay for good beside the
  entry. From the due time on, and while there is none, only the latter
  passes. Work that already passed counts as staying, so passing work never
  adds up to a delay.
- **The bound.** An overdue entry starts by the latest of these: the end of
  the builds that ran as it became overdue, its due time, and the end of the
  builds that ran at its due time. That needs forecasts of memory to hold for
  work that starts from the due time on, or while there is none, though none
  of ends. Builds that then hold more than forecast, one after another, can
  still hold the entry up. A due time may also lie hours ahead. Time spent
  waiting for a dependency or running doesn't count as held up, and a retry
  keeps the time from before.
- **Over a restart.** The daemon stores how long each build was held up, since
  when it is overdue and its due time. A pass begins only once the store has
  what the one before it found, so no crash gives a build a later due time than
  one that was acted on. Held-up time alone is stored at most once a minute.
  The time the daemon is down doesn't count. A build that doesn't ask again
  within ten minutes of a restart is forgotten.
  The records come a release before the daemon writes any, since a release
  that doesn't know them refuses the store.
- **No forecast.** One such build starts at a time. The next waits for its
  readings. One booked for later holds up no other.
- **All that agents leave.** An entry that may need all of it, or more, has the
  machine cleared for it once. After a stop it holds nothing back until it
  fits. One whose likely demand is larger than the machine starts once no
  other build runs. From its due time on, and while there is none, nothing
  passes it.
- **Forecasts ahead of the pass.** A pass reads what was foretold before it
  and waits for none. Forecasts are made for the waiting builds one after
  another: first those that have none, in the queue's order, then those whose
  own runs ended, then those of other runs in the repository. Runs that end
  within five seconds renew a forecast once. An old one counts until the new
  one is there, also where making that fails, which is tried again after a
  minute. Nothing stores them, since the recorded runs give them again after a
  restart. A new one has admission plan again only if an amount in some step
  or a time changed by more than a twentieth.
- **No forecast yet.** The entry counts at its estimate, without a known end,
  under the rule for builds without a forecast. A bid for a pooled CI job
  counts the same, and its forecast is kept until the bid is settled.
- **Bids.** An open bid holds its room as a running build does, and is never
  in the queue's order too. Once won, the job waits
  [at its rank](#pooled-starts) as any other, and holds no room before its
  start.
- **Renewals of overdue work.** They move no due time. A demand within a
  twentieth of the one planned before changes nothing. Once it rises further,
  what already passed the entry may hold it up. From then on, unless its due
  time is still to come, nothing more passes it. So renewals push it back once
  at most, by as long as the builds then running take.
- **Measured room.** A start needs room measured free as well as forecast.
  While that is short, the entry keeps its claim on what running builds free.
- **Long queues.** A pass books a limited number of entries, and the overdue
  ones behind them. The others there start only where they fit now. Behind a
  limited number of overdue entries, all others wait for those to start. The
  `plan_cost` example times a pass, which should take at most 50 ms at p99
  with 500 entries waiting.

### Replay

Replay recorded arrivals against a simulated clock and machine using
recorded curves. Keep replay in `shoal-agents` so it calls the daemon's
admission code with the same snapshot policies. A separate implementation
in the policy crate would drift and measure a different decision.

Use it to find faults, such as loops, work that never starts, broken bounds
and slow planning, and to check known cases. Do not use it to predict stops,
lost work or waits. Given a machine's recorded queue and rules, it stopped
61 to 69% less work for rank than that machine did on one day
([#6443](https://git.henriknordvik.com/HN05/shoal/issues/6443)).

What the simulated machine cannot show limits what a result means:

- A run holds the most of each step of its curve from the step's start.
  `--ramped` has it rise evenly instead. Peaks shorter than a reading show
  in neither.
- Runs share the cores by demand and slow evenly past RAM. The replay has
  no page cache, disk contention or memory stall.
- A pause lasts no longer than the daemon's limit, without the shorter limits
  it learns from commands that failed after a pause. Under feedback the first
  in the order goes on once it can instead of stopping.
- `--tokens` takes a run's memory above its least so far to be its jobs'
  in equal parts.
- `--follow` moves a space's next command with the one before it. CI jobs
  arrive as recorded, and no agent changes what it runs.
- By estimates, a run larger than the simulated critical memory stops each
  time it starts. `--fitting` leaves such runs out under either policy and
  prints how many, so both are compared on the same runs. Feedback could
  finish some of them in swap, which the comparison then does not show.
- A store records no locks, so the [model](#feedback) covers those.
- A store records no cache requirements, so recorded work awaits no warming,
  claims no exclusive cache, and every recorded warming goes last. The replay's tests give work some.

The replay counts how many later builds of its priority and tier started
before each build. Of those, it counts separately the ones that held the
measured memory the build could have started in. Only those held it up.

Planned starts treat the runs of one command as those of one commit, since a
store records no commits.

They ask for each forecast at the jobs admission counts: one before a build
starts, and those it has once it runs.

A job that the CPU holds back leaves its planned room to other builds.

`--forecasting-seconds` sets how long each forecast takes to make.

A stop counts as foreseen when the estimates of the running work, without
margins, already passed the machine's memory as the stopped run started.
Heeding the estimates would have avoided it. Avoiding the others takes a
better prediction.

### Feedback

`shoal_schedule::feedback` starts builds by what the machine is doing
rather than by estimated peaks. **Only the replay runs it.** The daemon
admits builds by their estimates.

One order, the queue's rank down to first arrival, decides which build
starts, gives way and goes on. A stop leaves a build's place as it was.
The first in the order never gives way, so it finishes and the next one is
first.

- **Starts.** Every build starts that has an idle core, or running work it
  outranks, and room for what it and the running builds can grow by before
  Shoal responds. Until the readings show a new build, it counts at the
  growth and cores its key's runs had from their start. Nothing starts until
  an earlier pause, stop or resume shows.
- **Reserve.** Growth comes from the key's recorded curves over the slowest
  recent response. New builds all grow, so theirs counts in full. The reserve
  pools that of the others, since seldom do all grow at once. It covers all
  recorded growth after work was lost. Each calm response that held a build
  back takes it halfway to the share that last lost work.
- **Giving way.** While growth may pass the limit, the last build gives its
  tokens back, then freezes. It gets them again once what its jobs held before
  fits as well. Past the limit, frozen builds move to swap
  where it takes the excess in time. Otherwise the last build stops. Swap
  counts only the share a pause frees. macOS takes a paused process's
  memory only once other work needs it, and may do so before it reports
  pressure. On a 16 GiB Mac, `scripts/measure_pause.py` saw 1 GiB of growth
  take none of it. Growth of up to 2 GiB took all of its resident memory and
  brought a pressure warning. The compressor, which stays in RAM, grew by
  4.8 GiB meanwhile and swap by 0.5 GiB. Both hold other programs' memory
  too, so how much RAM the pause freed is unknown.
- **Long freezes.** A frozen build behind the first stops after the time the
  daemon lets a pause last. It may time out, or hold a lock other work needs.
- **After a stop** a build waits for room for the most it held, or until it
  is alone. Once it runs again, other builds leave it that room until it
  holds as much.
- **Locks.** The first may wait for a lock a frozen build holds. Once it
  idles longer than its key's runs did, frozen builds go on or stop, one at
  a time.
- **Too large.** A build that alone passes the limit and swap fails and says
  so. The kernel may kill a build before Shoal responds. That build needs
  room for what it held. As the first, it takes the room by stopping the
  builds behind it, since frozen ones keep their swap. Where memory outside
  Shoal leaves too little even then, it waits and the builds behind it run.

Before the machine measured a response, or while it has no run of any key,
builds run one at a time. A build whose own key has no run counts at the most
that any recorded run grew by. Numbers other than safety limits, bounds
and units have to be measured. [A check](../ci.md#source-checks-and-exceptions)
enforces that.

The [feedback model](../../crates/shoal-schedule/specs/feedback.qnt) checks
that the first always goes on, whatever arrives, holds a lock or freezes.

`scripts/replay_compare.py --policies` compares it with admission by
estimates on one simulated machine, and `--vary` repeats that with slower
responses, other growth and less swap.

### Pooled work across machines

[Network replay](../../scripts/replay_network.py) compares placement using
recorded waits and runs across machines. Treat results as estimates.
Reordering can change cache state, memory pressure and future arrivals,
which historical samples cannot predict.
