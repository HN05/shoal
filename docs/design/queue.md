# Agent queue

This file covers the agent queue: admission under the machine's limits,
restores, blockers, the order `shoal-schedule` gives its entries and the spec
that models its launches. [Agent
queue](../reference/queue.md) says what the queue does and what `shoal queue`
shows. This file gives the reasons.

## The daemon admits

Each machine's daemon admits the agents, reviews and CI jobs that start there.
Concurrent starts and the dispatcher thus share one count.

Slots derive from what the daemon tracks: connected agents, executions that
await reattachment, resume records and starting entries. Done workspaces hold
none. An agent therefore counts however it started.

The queue holds agents, not workspaces. A new workspace is prepared once its
launch is recorded, before its agent is admitted. A waiting agent thus waits in
a workspace that exists.

### The queue's gate

An admission pass takes the queue's gate, one [claim](daemon.md#claims) for
the whole machine. So does each operation that changes the entries a pass
reads, such as a start, a cancel, queueing a restore or suspending admission
for a shutdown. Two passes thus never fill one slot, and an entry a pass
admits stays admitted while its agent starts.

A pass first reads whether it has anything to do: an entry in the queue, a
restore a stopped agent requested, a waiting one-shot run or a restart that
starts from the queue. A pass with nothing to do claims nothing and writes
nothing. Work added after that read wakes the queue again, as [What wakes
the dispatcher](#what-wakes-the-dispatcher) says, and the next pass takes the
gate.

A machine's sleep holds admission back without the gate, since a start may
hold it for longer than the platform waits for a sleep.

### What wakes the dispatcher

The dispatcher runs admission passes and checks the [preparations that
wait](spaces.md#preparations-that-wait). It registers its
[watches](daemon.md#announced-changes) before its first pass and starts the
next pass as soon as something it reads changes. Changes that arrive during
a pass wait together for the next one.

Admission weighs every waiting entry against limits the whole machine
shares, so any change to what it weighs reruns the whole policy:

- the queue's entries and their blockers;
- what holds a slot: executions, registrations that await reattachment
  and the stopped agents' records;
- what holds a restore back: stops, OOM kills, `shoal sleep`, the machine's
  pause and restarts;
- spaces, worktrees and repositories, and whether a space is done or
  blocked, or a move or conversion takes it;
- the hub's pool claims and the runner's claimed jobs.

What wakes an asleep agent, an alert, queued item updates, a `shoal sleep`
timer or a turn retry, reruns admission only where a restore waits in that
space or in a space above it, which receives its activity. A turn's state,
an edit or a thread post elsewhere wakes neither admission nor a
preparation.

Inputs outside the store wake the dispatcher themselves: the queue's own
wake, a config reload and published healthy readings. Each of these, and a
sweep at least every 15 seconds, reruns admission and checks every waiting
preparation. The sweep catches what nothing announces, such as a freed
memory reading, free disk space, a starting entry's expired grace period,
a workspace's new HEAD after its completion and a label change that only
reorders the queue.

A pass's own writes, such as an entry it marks starting, wake one more
pass. That pass finds nothing new and writes nothing, so the dispatcher then
sleeps. A pass that admits nothing writes nothing and wakes nothing.

## Weight

A mode's `weight` alone decides how its agent takes capacity, whatever the
kind of space it runs in. A heavy chat uses the machine as a heavy workspace
agent does, so it waits for a heavy slot and holds one in the same way.

A light agent counts toward no limit. It starts at once, holds no slot and is
never stopped for load or for being idle. A mode whose agents use little of the
machine, such as a plan run in a workspace, is thus not held up while heavy
work fills it. The built-in modes that start chats are light, and they stay
light in a workspace.

Some conditions hold every start, light ones too: critical memory, a missing
memory reading, low disk, and an upstream limit of the key the agent would
send.

A chat without a repository resolves its mode, and so its weight, in the global
config. Its slot counts toward `machine.max_heavy_agents` alone.

A heavy chat that finds no free slot starts as a new workspace does. The daemon
records the chat at once, below where it goes, so the caller can address it.
Its launch waits on it.

## One-shot runs

A one-shot run, such as the gate's, is short and holds no slot. No count
limits such runs. Its memory still counts toward memory admission, and it
waits for memory and disk as a start does. A reviewer is an agent, which the
queue admits as any light agent.

Its admission is a request the daemon keeps in memory. The request ends with
the run, or with the daemon when the run's processes could not be proven
stopped. None outlives a daemon restart.

## Limits

`machine.max_heavy_agents` limits the machine, and the repository option
`agents.max_heavy_running` limits each repository. The repository option takes
a global default like any other option, so one name never means both limits.
`dynamic` is machine-wide, so a repository's `dynamic` adds no limit.

The machine's limits take no `none`. A machine that should run no heavy agents
or no CI jobs, such as a hub box, sets 0. One that wants no count sets
`dynamic`.

A heavy launch on a machine whose limit is 0 would wait for good, and its
coordinator would hear nothing unless it polled the queue. So `shoal start`
refuses one that would wait there, and admission fails one that waits there
anyway, such as after the limit changed, as a failed start fails. A start that
skips the queue, or that waits in the hub's [pool](hub.md#the-pool) for
another machine, never waits there. A restore of a heavy agent there keeps
waiting, since only a launch has a failed state.

Every limit admits through [memory admission](#memory-admission). A number
caps the count on top of it, and `dynamic`, the default, sets no cap. A count
says nothing of what each start uses. A start a count allows on a machine
without the memory for it would only be stopped by protection soon after, and
one on a nearly full disk by disk protection. Only light agents and starts
that `--now` forces skip the measuring.

## Memory admission

Admission starts work from measured memory and disk. The machine thus runs as
much as it can without running out of either.

CPU reserves nothing. Builds and tests use every free core, so a run's peak CPU
is not its cost. More work on a busy CPU only runs slower. Memory and disk do
not stretch, and they are what break a machine.

### New agents

Heavy agents start one at a time. The ten-second stagger begins when an
entry starts or an agent registers. A pending bid or grant reserves capacity
without starting the clock. A granted launch waits out the stagger if another
agent started while the machine recorded the space or prepared its worktree.
A claimed chat goes through the same check as soon as it queues.

An agent reads files before it edits and compiles, so its memory grows
after it starts. A recent
start therefore reserves what a settled agent uses, outside the commands its
space runs, until its own memory is measured. Admission learns that as the settled agents' average, with
a floor.

With memory protection off, admission reads no memory, so no start waits for
its memory to show. A pass then starts every entry that the counts and disk
allow, each taking its reservation from what is left.

### The target

Admission aims at the warning thresholds that `load` sets. The user thus picks
how hard to push the machine, rather than the windows and intervals of the
mechanism. Memory protection stays the safety net when settled agents grow
later.

A memory warning holds heavy work, including launches with reserved slots.
Heavy work can start again once memory warnings clear and every reading
falls below its recovery level. The ten-second stall average can rise before
the one-minute average does. When stall hovers near the warning level, one
quiet sample could admit a burst of starts while the machine still thrashes.
Recovery uses the one-minute average to wait for sustained improvement.

An idle machine admits one agent, and the first job, command or seed build
where none of them runs starts whatever its estimate, only while memory is
healthy and its central prediction fits beside [memory outside
Shoal](#memory-outside-shoal). Critical readings admit none.

A light agent starts past a warning too: its memory is small, and the user
usually starts one to decide something. Critical readings hold it as they
hold every start.

### The reserve

Each estimate's margin is a reserve for mispredictions, which admission keeps
free below the warning threshold. Under `balanced` and `full`, free swap on
disk holds the running work's margins instead, up to what is free, so RAM
below the threshold fills with what the work is predicted to use. Under
`light`, a machine the user sits at, Shoal's work never goes to swap by plan,
so the reserve stays in RAM. So it does beside zram, which holds its pages in
RAM, and without swap.

The running builds' margins pool into one reserve: the root of the sum of
their squares, as independent misses add. Each margin covers nine in ten of
its own key's misses, so their sum reserves for every build missing at once,
which happens far less often. One build keeps its whole margin, and three of
6 GiB reserve 10 GiB rather than 18 GiB. A waiting build counts at its
central prediction plus what its margin adds to the pool, and each build a
pass starts joins it. A build keeps the margin it has yet to use, which it
uses last: one past its central prediction has used part of it. Its own
estimate keeps its whole margin, so its runs calibrate it as before.

Whatever counts memory a running build frees counts its margin as only what
it releases of the pool: its end in [Bookings](#bookings), and its pause or
stop in [Work that gives memory back](#work-that-gives-memory-back). Several
commands that give their memory back together release what the pool loses
without all of them, more than each would alone. The target set's budget
keeps the pool itself: each claim reserves its central prediction and what
its margin adds to what the pool holds then, after the givers it displaces
left it, so a claim never leans on a margin its own start gives back, and
the claims of one pass pool their margins too. Swap on disk covers the pool
rather than the sum of the margins. A build the pass leaves out, as a stopped
run before healthy readings recover, does not join the pool. A booking counts
the booked build, and a build passing it, at its whole margin, since the
builds that end by the booking leave a smaller pool, beside which a margin
adds more. Its pool holds the margins of the builds the pass started before
it too, as running builds whose ends nothing predicts yet, so a running
build's end releases only what it frees beside them.

A running CI job takes no rank in the stop order, since it stops last. Its
claim keeps the band admission let it start in, so its jobs' grants weigh
it against a booking after a daemon restart as before.

Pooling lets a machine partly busy with long builds start more beside them,
and grants their jobservers more tokens. Builds of one repository that
change together miss together, which pooling does not see. Protection stays the backstop for
that, and a stop past a build's estimate raises it.

### Idle cores

A `full` machine runs nothing but Shoal's work, so an idle core is capacity
wasted. Yet a running build reserves all it has yet to use of its central
prediction, which it reaches only at its peak. A machine whose builds hold a
little and reserve much thus leaves RAM free and cores idle while work waits
for memory. The jobservers grant tokens from the same room, so those builds
also run at one job.

So under `full`, free swap on disk also holds what the running jobs, commands
and seed builds have yet to use of their central predictions, up to what the
[overrun margin](protection.md#the-margin) leaves once swap holds their
margins. The running builds keep those bytes. While the CPU stays below its
warning level over its window, new builds may take them too: their starts,
the target set's budget and the jobservers' tokens. Where the running builds
do reach their predictions together, memory runs past the plan into swap,
which protection rides out as it rides out any overrun, and past the margin
it pauses or stops the lowest-ranked commands first. The overrun admission
plans shrinks by the lent bytes, so the two never count the same swap.

At or above the CPU warning level, more work only slows what runs, so no new
build takes the lent bytes. The running builds keep them still, so a CPU
that turns busy leaves the work it let start no deficit, which would cut
its jobservers' tokens or have it give memory back. The CPU reading is the
one [busy CPU](#busy-cpu) reads, so a machine whose overload monitor samples
no CPU lends no new build anything.

Agents never take the lent bytes. The target set keeps those that new
builds may take apart from the rest of its budget. Builds' claims draw on
them before the rest, and no agent's claim sees them. An agent
holds its memory without end and never gives it back by a pause, so an agent started on a build's
unused reservation would stay when that build reaches its peak, and
protection would stop an agent or a review to make room.

Lending raises only the room in the machine's RAM. The work's limit counts
the swap that holds the lent bytes, so where that limit leaves less than
RAM, lending adds only what lies between the two. Under `light` and
`balanced`, swap holds no planned overrun, and so none of the reservations
either.

### Memory outside Shoal

Memory outside Shoal's work, such as the desktop, a browser or other tools,
grows and shrinks on its own. Counted at its current reading, it lets a build
start that fits only while it stays flat, and protection stops the build once
it grows. Admission therefore predicts it: what it reads now, plus a margin for
its growth.

The overload monitor reads it each sample, as the machine's RAM in use less
what the work slice holds, which exists only under a memory limit on Linux.
Both count RAM as the kernel's `MemAvailable` does. The slice's own reading
counts what its processes swapped out, its page cache and its reclaimable
kernel caches. Swap holds no RAM and `MemAvailable` counts the caches free, so
none of them counts here: otherwise a build's cache, freed after it ends,
would read as outside growth. Shoal's work outside the
slice counts as outside memory, since its samples count a shared page once per
process and would read the work as larger than it is. Without the slice, as on
macOS, outside memory counts at what it reads.

Every five minutes a reading starts an origin. Once a build's typical length,
fifteen minutes, has passed, the origin records how far the readings since grew
past it. A gap in the readings drops the origins it spans, since their growth
is unknown. The store keeps a day of origins, so the hours the user works
count, and a restart loses none.

The margin is the growth that nine origins in ten stayed within, the target
overrun rate of [calibrated estimates](#expected-memory). A machine the user
works at learns a wide margin, and one that only runs Shoal a narrow one. One
rise of outside memory, such as a single build outside Shoal, reaches only the
origins that start in the fifteen minutes before it ends. The margin waits for
enough origins that those few stay within the tenth it leaves uncovered, for a
rise that lasts up to a build's typical length. A one-off spike that peaks
within fifteen minutes thus never sets it alone; a slower climb, or a spike
that recurs in more than a tenth of the day, can.
Until then, or without a reading of the work, the margin is nothing and
outside memory counts at what it reads. A spike counts in full while it lasts,
since admission reads outside memory now as well.

Admission keeps the margin free in the machine's RAM below the warning
threshold, at every point of [the timeline](#bookings): the room for new work,
the target set's budget and each booking count without it. Where the margin
passes what RAM leaves, the budget counts the difference as a deficit, which
the memory of displaced work covers before any waiting work gets it. Swap
never holds it, since outside memory grows into RAM and protection reads RAM.
The work's own limit leaves it out, since outside memory never counts toward
it.

The first job, command or seed build where none of them runs starts whatever
Shoal's own work holds, but only where its central prediction fits what
outside memory leaves at its reading plus its margin. Shoal's agents free
nothing by its waiting, but outside memory may, and a build that does not fit
beside it would be stopped once it grows. No running build's end frees outside
memory, so such a build books no start, and a smaller build behind it that
fits starts. The build retries on each pass. A CI job the hub granted this
machine is checked before its claim, so one that does not fit displaces no
running work.

The build's own margin gives way to outside memory's, so a build whose
central prediction fits starts with what is left, whatever its margin. A
margin covers how far a noisy key's runs miss, and passes the machine's room
once that is several gigabytes, as a CI job's whose runs range from nothing to
the whole machine. A build capped at the machine's memory needs all of it, so
it fits beside no outside memory at all. Such builds would wait on an idle
machine for good: nothing they wait for frees, and only a run of theirs
corrects their estimate. Outside memory keeps its margin, since its growth is
what stops a build that fits only while it stays flat. A build whose central
prediction passes what is left waits, since even a typical run of it would
not fit, and its hold names that prediction. Its margin gives way only on an
idle machine. Beside running builds, it books its start as any build does.

A build that starts this way is admitted at what was left, rather than its
estimate, as [Expected memory](#expected-memory) reads a stop. A protection
stop past that raises its central prediction, so it waits where it was
stopped rather than start there again.

## The target set

The rank decides what holds the machine's memory, not only what starts next.
Running work keeps its memory until it ends, so a rule that only orders starts
trades starvation for idling. Memory frees in small pieces. Handing each piece
to whatever fits starves a job that needs most of the machine, and keeping the
pieces for that job leaves the machine idle until lower-ranked work ends.

Each admission pass therefore walks running and waiting work together, in rank
order, and fills a budget: the memory left free below the warning threshold,
plus what the running work that can give memory back holds. Running work
counts what it holds and has yet to use, and waiting work its estimate, each
over the steps ahead, as [Memory over time](#memory-over-time) says. The
work that fits is the target set. Waiting work in it starts once it fits the
memory actually free. Running work outside it gives its memory back.

Only a higher priority or tier takes memory from running work. Running work
of a band goes before waiting work of the same band, so work of equal rank
never takes memory from each other, and displacement cannot repeat back and
forth. Admission does not rely on the policy ordering waiting work by band.
Where waiting work of a lower band goes first, a claim that does not fit takes
back memory that running work below its own band kept for an earlier claim,
where that lets it fit.

A seed build takes memory from running work only where the waiting work that
needs it would, as [Waiting commands](#waiting-commands) says. One that no
waiting work needs takes none.

The budget holds whatever lets a start through an idle machine or the stagger,
so idle agents give memory back while no command runs too. Reservations that
pass what is free count against what the givers hold. The first job, command
or seed build where none of them runs, or the first agent on an idle machine,
takes all that is left when it does not fit, and starts even where reservations leave nothing, as it
starts whatever its estimate. Every giver below its band then gives its memory
back, those an earlier claim kept included.

Displacement waits for memory to read healthy, as starts do. Past a warning,
higher-ranked work could not start in the memory it took.

Waiting work that does not fit the budget takes none of it. Lower-ranked work
fills the memory it cannot use yet only where that work gives the memory back
in time, as [Bookings](#bookings) says. An entry that a count, the CPU or a
reading holds claims no memory either.

The rule holds machine-wide, since memory is the machine's, and for every
entry, launches a coordinator queues included, since it decides who takes the
machine's resources, not what work would conflict. It applies under every
limit, since every start but a light agent's measures memory.

### Memory over time

A build needs much while it compiles and little while its tests run, so two
builds whose peaks never meet fit where their peaks alone do not. The budget
is therefore a curve over the steps ahead, ten seconds each and two hours in
all, rather than one number, and each claim takes a curve from it.

A running command or seed build whose curve matches earlier runs of its key
counts, in each step ahead, at what [Prediction](#prediction) predicts of
that step: the median of its neighbours' widened costs per job then, from
the step each reached, times its jobs, plus the margin
[Shortfalls](#shortfalls) gives. No step passes what it counts at as one
number. Its first step holds at least what it holds
now, and every step until it ends its margin and the page cache and swap its
end leaves, since it may run longer than its neighbours. Once every
neighbour ended, it counts only those. Running work without a prediction
counts at one number throughout.

A waiting command or seed build whose key has three whole runs with curves
counts, in each step from its start, at the 95th percentile of what those
runs held then. Each run is widened in time as a neighbour is, and one that
ended by then holds nothing. No step passes its estimate beside its margin.
A full seed build
after a dependency change thus raises only the steps where more than one run
in twenty held as much, and its run counts at its own size once its curve
matches the incremental runs. Agents, CI jobs and a paused command's resume
count at one number. Each margin stays one number in
[the reserve's pool](#the-reserve): only what work counts beside its margin
follows a curve.

A claim fits only where more than its curve is left in every step. A build
thus starts while another runs its test tail, or before another's heavy
part ends where its own heavy part comes later. Waiting work then starts
once its curve fits the memory free beside the running work's curves. That
measured room counts reservations that pass free memory as less than
nothing, so their curves free only what lies beyond them. A
curve that holds one number counts as that number does, and more running or
waiting work never lets other work fit.

Under `load = "full"`, the planned memory may run past the room by the
[overrun margin](protection.md#the-margin), less the swap that holds the
running work's margins, for no more than the margin's time in a row, and
never past the curves' end. Under `light` and `balanced`, and on a machine
without swap on disk, it never does. The room is RAM below the warning
level, less [the reserve](#the-reserve).

Bookings, the jobs a build is granted and the hold of a build beside memory
outside Shoal read the curves' one-number counts. A running CI job's curve
stays in its runner, so it counts at one number too.

### Work that gives memory back

| Running work | How it gives memory back |
|---|---|
| Idle agent | Sleeps, as [making room](agent-lifecycle.md#making-room) puts it to sleep |
| Working agent | Keeps running; its commands give the memory back |
| `shoal run` command | Pauses, which pushes its memory to swap on Linux and lets macOS compress and swap it. Stops where a pause frees no memory |
| Seed build | Never; the work that needs it waits for it |
| CI job | Never. Once started, it runs to the end |

An idle agent gives what its sleep frees: what its own processes hold, those
that carry its identity, which its stop ends, and, while it warms up, the
memory its start is counted at. A space's usage also counts what its sleep
leaves running, such as its containers or a server a hook started, so a
giver never reads it. A command gives what it holds and has yet to
use, its margin only what it releases of the [pooled reserve](#the-reserve);
whether a pause can take it is judged by what it holds.

A command that stops to give memory back names the work it gave it to: the
first claimant above its band in rank order, else the first claimant. Its run's
log entry records that work's kind and space, so a reader tells a stop for
higher-ranked work from a protection stop.

An agent the user is engaged with never gives memory back, since nothing
overrides an engaged user. Neither does a light agent, which frees too little,
nor an agent with a running agent below it. A demo and a review keep their
memory too.

A command started by hand, with `shoal queue start` or `shoal run --now`, never
gives memory back either. The user chose to run it whatever the limits, and
the next admission pass would otherwise take back that choice. Protection still
stops it under memory pressure, and the run after that stop waits as any
other. A daemon restart forgets how a running command started, so the
wrappers that reconnect count as admitted by the queue.

A working agent's memory is its base, outside its commands, which it needs to
work. Its builds and tests are commands, which give their memory back. A CI
job is the work closest to its end, and the forge gives up on a job that stops
reporting.

Of the work of one band that gives memory back, the work whose stop loses
least goes first, as the [stop order](protection.md#rank) orders it.

A command gives its memory back only where that pays for the work that takes
it. One that started less than a minute ago has yet to show its size. One
predicted to end before the work that would take its memory frees its memory
sooner than a pause would, at no loss. Work that holds its memory without end,
as an agent does, thus never pauses a command whose end is predicted. A
command whose end is unknown, or that ran past it, gives way as before.

Each claim weighs these for itself. A claim that takes memory keeps the
commands it spared for the rest of its pass, since it fit beside them. A claim
that does not fit leaves them to the claims after it.

An admission pass hands each idle agent it displaces to the idle sweep, and
wakes it. Later passes never take that back: work admitted on the agent's
memory claims it no more, so they would keep the agent. The sweep puts the
agent to sleep for one pass's displacement where admission has granted any
of the work it was for, which never claims again. Otherwise the agent
sleeps only while all of that work lives. Where some of it was cancelled,
the rest may fit without the agent's memory, so the agent waits for a pass
to displace it again.
A displacement stays until a sweep has asked for the sleeps it calls for,
so a sweep that fails leaves it to the next.

### Bookings

Memory frees in pieces as builds end, and an agent holds its memory without
end. A rule that hands each freed piece to whatever fits starves a build that
needs most of the machine, and each agent it lets start soon queues a build of
its own. So admission plans memory over time, as EASY backfilling plans a
cluster's nodes.

Each pass predicts when each running build ends: its start plus its expected
duration, its pauses left out. Its end frees what it holds in RAM and has yet
to use, its margin only what it releases of [the reserve](#the-reserve)'s
pool, less the part of that pool that swap on disk held, since the reserve
then needs that swap no more. Its active page cache
stays in RAM once it ends, so its end frees none of it. The work slice's
reading leaves that cache out once the build ends, as [Protection under a
limit](protection.md#protection-under-a-limit) says, so under a limit the
booking errs late by it. A container job's
containers run outside its scopes, so what they swapped out and their active
cache, from the latest usage sample, count with its scopes'. Only a scope's or the
work slice's reading shows what a build holds in RAM. A process tree's sum
counts a shared page once per process, and on macOS pages out of RAM too, so
the end of a build read that way, or of a job outside the work slice, counts
only what it has yet to use, and its booking errs late. An agent holds its memory
without end, and memory outside Shoal holds what it reads now plus [its
margin](#memory-outside-shoal).

The highest-ranked build that waits for memory, the head, books the earliest
predicted end that frees what it needs. Where none does, it books the last
end, since once no build runs the first starts whatever it needs. A build
that runs past its expected duration is booked to end after as long again as
it has overrun, so its booked end moves later the longer it overruns, and
work that ends sooner still passes it. A running build without an expected
duration leaves a booking past it unknown. A head that took
its memory from running work that has yet to give it back books now, beside
what the target set leaves after its claim. The target set already holds that
memory for the head, so work ranked below it passes only by fitting in what
the target set leaves.

A build ranked below the head starts only where it gives the head its memory
back in time:

- it is predicted, with its margin, to end before the booking, or
- it fits in the memory left beside the head at the booking, which it may
  then hold for as long as it runs.

A build that fits beside the head leaves it more than its estimate, as its
start needs. Below a CI job under a number or `dynamic` for
`machine.max_jobs`, a CI job passes only by ending first. One beside it would
still hold a job slot at the booking, or, under `dynamic`, make the booked
job a further one, which waits for the CPU where the first would not. Only
the head books, so the head's wait is bounded by its booking and the builds
below it never push it back. A build without an expected duration never
passes by its end, and a booking that is unknown leaves nothing beside it, so
no build passes it.

A booking plans memory and the jobs' count, not the CPU. Agents, commands
and processes outside Shoal all load the CPU, and nothing predicts by how
much. Under `dynamic`, a booked CI job that is not the only job may still
wait for a busy CPU, whatever passed beside it.

A build waiting for memory holds back heavy agents of its rank or lower.
An agent could hold the memory the build needs without end. A launch that
starts at once, a review, a light agent and a restore the user asks for
directly still pass the waiting build.

An agent asleep after an idle stop also passes that wait for a pending
merge of a watched PR or the result of a [merge run](links.md#merge-runs).
This includes updates the agent receives from spaces below it that have
no agent of their own. When an earlier delivery holds the watch cursor
back, the background poll can already see the result. The agent wakes
to take the earlier delivery first.

A space can lose its `finishing` tier at merge just when the agent needs
to check the default branch and finish its work. A backlog of builds could
then delay every space that waits on it. The queue admits the restore for
an update once the agent has a slot and enough memory.

A command that passed the booking by its predicted end and runs past it
gives way to any claim, the head's among them, as a displaced command does.
A CI job never gives way, so one that runs past its end only pushes the head
back. Every pass plans again from the running work's predictions, so a wrong
prediction corrects at the next pass.

### Paused commands

Higher-ranked work pauses a command, and so does protection where an
[overrun](protection.md#pause-or-stop) loses less by a pause than by a stop.
A paused command resumes once it is back in the target set: admission weighs
it as waiting work, at what it has yet to use beyond what stays in RAM, and
at least what it holds out of RAM, which its resume brings back.

On Linux, pausing a command freezes its scope. Shoal then writes to the
scope's `memory.reclaim`, which moves its memory to swap. A pause there frees
memory only with room on a disk swap. Zram holds its pages in RAM, and the
kernel fills it ahead of a disk, while a scope's swap reading does not tell
the two apart. A command that runs in no scope of its own stops, since only a
scope's reclaim pushes a frozen command's pages out.

On macOS, no command runs in a scope. Pausing a command sends `SIGSTOP` to
its process group, and `SIGCONT` resumes it. macOS compresses a stopped
process's idle pages and swaps them out as other work needs the memory, up to
the free space of the volume that holds its swap files. The wrapper reads the
group's resident size, which leaves those pages out, unlike the physical
footprint the usage samples read. The pause stands once half of what the
group held left RAM, within ten seconds. Protection on macOS answers only
critical pressure, and an overrun pauses only for memory in use past its stop
level, so only higher-ranked work pauses commands there.

A compressed page still takes the RAM it compresses to until macOS swaps it
out, and the resident size counts none of it. A process's compressed bytes
take its task port to read, which the wrapper does not hold. So a pause on
macOS overstates what it freed by what the compressor keeps, and the paused
command counts at less than it holds until its pages reach swap. What a run
holds outside its group, such as the simulators an `xcodebuild` run boots,
takes no `SIGSTOP` and counts as held in RAM all through the pause.

A pause stops the command instead where it frees too little:

- the machine has no room for what the command holds, as beside a zram
  device or without swap on disk;
- the reclaim, or on macOS the wait, frees less than half of what the command
  held, which thaws it first;
- the command runs in a terminal's foreground, since a frozen foreground job
  takes no interrupt the terminal sends;
- the machine's pauses free too little, as follows.

Each pause the wrapper measures reports what it freed of what the command
held in RAM. The daemon keeps a running share of these, each new pause
weighing a quarter. Once three pauses have counted and the share falls below
half, displacement and protection stop commands rather than pause them. The
share lasts a day past its latest pause, so a machine that stopped pausing
tries pauses again then. A daemon restart forgets it.

Until its wrapper reports that the reclaim ended, a paused command neither
resumes nor gives more back, so no pass undoes or stops a pause before it has
freed anything. Once the reclaim ends, it gives what stays in RAM back by a
stop, should higher-ranked work still need it.

A pause lasts at most its [pause limit](#which-commands-pause). A paused
command may hold what the work it gave way to waits for, such as a file lock,
and only its stop frees that. It then stops, and runs again once it fits.

A paused command's resume ranks with what it still holds in RAM, so it never
displaces that, nor the running command it gave way to.

A daemon restart forgets which commands it paused. Each wrapper that
reconnects thaws its command, which admission pauses again should
higher-ranked work still need the memory.

A paused command counts only what stays in RAM, and as no running command, so
the first command, its own resume among them, may start beside it. The swap it
holds leaves the work slice's working set, since those pages wait for its
resume. The machine's reading needs no such step: it reads RAM, which those
pages have left.

A command that exits with a failure after a pause runs again, as a stopped
command does. A stop already assumes that every `shoal run` command runs
again safely. A frozen run may wake with its wall-clock guards expired, which
is such a failure, and then loses both its pause and the time it ran.

#### Which commands pause

Shoal pauses a run only where its key's runs survive a pause, as the key's
[record of runs](#runs) shows. Each run there keeps its pauses and whether it
ended whole and failed. Of the runs that ended whole and without an OOM kill:

- A key whose paused runs failed more often than its other runs' failure
  rate and chance explain never pauses. Its runs stop instead, wherever a
  pause would have taken their memory. Chance explains two standard
  deviations of the predicted count of failures, so the margin grows with the
  paused runs, and at least one failure: a key that never pauses adds no
  paused run that could show a failure was chance.
- A key's pause limit is ten minutes, a fixed value. Where a paused run
  failed after a longer pause than any paused run of the key survived, the
  limit is the longest pause a run survived instead. A key whose paused runs
  all failed never pauses.

Each holds once the key has three paused runs. Until then a pause risks
nothing known, and lasts ten minutes. A key that stops pausing pauses again
once its record of runs no longer keeps the paused runs that failed.

A command whose
[`[commands]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#commands)
entry sets `pause = false` never pauses, whatever its runs show.

`crates/shoal-agents/specs/pauses.qnt` models one command's pause across the
daemon and its wrapper: the reclaim, resume, cancel, stop and a daemon
restart, and the place the run after a stop asks for. Its invariants say that
the daemon offers a command for resume only once its reclaim reported, that a
frozen command is one whose pause stands, that a cancelled command runs no
more, and that the run after a stop keeps its first request's place unless a
restart or the keep's limit lost it.

CI jobs never pause: the forge gives up on a job that stops reporting.

## Upstream limits

A proxied agent may find its upstream rate-limited or out of quota. The queue
then holds the queued agents that would meet the same limit, which would only
fail, and starts the others.

A limit belongs to a key: where the refused request went and the model it
named. For a proxy with its own `upstream` and `key`, where is that upstream
and the account its key names. The account is a SHA-256 fingerprint of the
key, which tells accounts apart without naming the key, and which every
machine with the same key computes alike. Models behind one gateway URL and key
may go to different providers, so each model's limit stands and lifts apart. A
proxy without an upstream and a key forwards each agent's own login, which the
daemon cannot tell apart, so its limits are keyed by the tool and the model, on
their own machine. A launch profile that bypasses the proxy meets no limit.

The proxy reads the model from the request's body, which it keeps for its
retries, and reports it with each limit and each answer. A limit also records
the API the request spoke, such as Anthropic Messages or OpenAI Responses.

A queued agent waits on the limits of the key it would send:

1. a restore whose agent last met a limit of a named model, on that key alone;
2. otherwise, its model through its tool's proxy: for a restore, the one its
   agent ran with, and for a launch, its `--model`; else the tool's configured
   `model`. For a keyed proxy the account is the one its reports last
   named. Before any report, it is the one the proxy's key names, which the
   daemon reads in its probe pass, outside admission, while a limit stands.
   Until then, and while the key does not resolve, it is any account of the
   upstream;
3. otherwise none. It starts, and once its proxy meets a limit it is held by it.

A launch model may be an alias of the model its requests name, such as `opus`
for `claude-opus-4-5`. It matches a limit's model that it names exactly, or
whose hyphen-separated parts hold its own as a run followed only by versions
and dates, parts that start with a digit. So `gpt-5.5` never matches its
sibling `gpt-5.5-mini`. A bracketed suffix, such as Claude Code's `[1m]`,
names no other model.

A limit lasts as long as the refusal names. Anthropic's responses all name a
usage window's reset, so that reset counts only when the response says the
usage limit refused the request.

A limit without a named end lifts after 15 minutes, a fixed value. A new agent
then finds out whether the limit still stands. A limit also lifts once a
request of its key succeeds through any proxy, since the agent that met it may
never send another. An answer for one model never lifts another model's
limit.

### Probes

Once every agent of a key is held, no request goes out, so usage that returns
before the named reset would go unnoticed. The daemon therefore probes a held
key. It sends again, unchanged, a request a limit of the key refused, which the
agent's proxy kept. A request the tool itself sent stands out no more than the
agent's own traffic does, and a probe adds nothing to any conversation. A
hand-made request could stand out to a provider. A headless turn or a restored
agent would add errors to a conversation or cost a restore.

The probe sends the request of the held restore the queue would start first,
so an answer leaves that agent's prompt cache warm. It reads the status and the
first streamed event, then drops the connection. An answer lifts the limit as a
running agent's answer does. A limit's refusal keeps it standing until the end
the refusal names. Any other failure, such as a server error, changes nothing.

A key is probed once its last attempt, its last refusal or probe, is 10 minutes
old, or at the later time a refusal's `Retry-After` names. No probe comes
within 10 minutes of the limit's end, which lifts it anyway. The interval is a
fixed value, like the unnamed limit's 15 minutes.

Only a proxy with its own `upstream` and `key` is probed, since the daemon
holds no agent's own login. A machine probes only a key one of its restores'
proxies kept a request of. A gateway that refuses on the provider's behalf
until the same reset, such as CLIProxyAPI's own quota cooldown, answers the
probe itself, which then finds nothing early.

The daemon log and `held_by` name a limit's model and upstream, never its
account.

### Across a hub

The machines of a hub share the limits, lifts and probes of the keys of
proxies with their own `upstream` and `key`, as
[Upstream limits](hub.md#upstream-limits) says. Another machine's limit holds
the queued agents of its key here, and its lift lifts them. That section
also says how the machines take turns to probe a key.

## CI jobs

CI jobs go through the same admission and order as agents. A waiting job's
entry names its [task space](spaces.md#task-spaces), whose priority it never
takes. On a machine joined to a hub, a job waits in the hub's
[pool](runner.md#the-hub-pools-the-jobs) until a machine's admission wins
it, as [Pooled starts](#pooled-starts) says, which queues it there.
`machine.max_jobs` caps their count apart from agents'. No count caps jobs by
default, since the memory reservation already admits a job only where its whole
expected memory fits. A job takes the pass's one start, as an agent does, and
its start staggers the next agent's.
[Job admission](../reference/ci.md#job-admission) gives the rules.

### Expected memory

A job's expected memory is a central prediction plus a margin learned from how
far the job's own predictions missed. A job repeats far more closely than an
agent, but not always. A run that builds nothing peaks far below one that
builds everything, and one run can peak far above the rest. A fixed high
percentile is too cautious for a steady job and too loose for a noisy one: one
CI job's peaks range from nothing to 26 GB, while another stays within a few
hundred megabytes.

The central prediction is the median peak of the job's latest 20 whole runs. A
median stays put when one run peaks far above the rest, or when a few build
nothing.

Each run that has whole runs before it gives a prediction error: how far its
peak missed the median of those runs, in bytes. The margin is the error that
nine in ten of the job's errors reach no higher than, and never below nothing.
A steady job thus gets a small margin and a noisy one a large one, and about
one run in ten overruns its estimate. The errors come from the kept runs, each
against the runs before it, so a change to the rule needs no recorded history.
A job with fewer than 10 errors of its own borrows its repository's: those of
every key of the repository, each against its own earlier runs.

The margin is a number of bytes rather than a share of the prediction, since
misses measure a few gigabytes whatever the prediction. A share learned from
work that predicted little and used much multiplies onto work that already
predicts its peak, and reserves several times what the work needs. It leaves
small work, whose misses are large beside its prediction, overrunning often.

A key without errors of its own or borrowed counts as unknown, as does one
that has not run. It counts at what an agent's start counts at, the size of
work nobody has measured. As the first build, it starts whatever it needs.
Until it ends, it reserves that start less what it holds.

It never starts ahead of a build that waits for memory ranked above it, whose
estimate says what it needs where its own cannot. A build that a limit of its
kind holds, such as a job at `machine.max_jobs`, holds back no other kind.
While it waits for memory, the builds ranked below it wait too, so a steady
stream of builds with estimates cannot keep it waiting for good. Waiting for
every running build to end instead would never end beside a long-lived build,
such as a server run through `shoal run`. `shoal queue` names each waiting
build's estimate, its margin, and whose runs and errors set them.

A stop past the estimate is a misprediction. A run whose peak passed the
estimate it was admitted at needed more than it reached, whatever ended it:
protection, higher-ranked work, a pause past its limit, the kernel's OOM
killer, `shoal stop` or the machine's sleep. Its peak is a lower bound on what
the job needs. So is the peak of one admitted without an estimate, the only
evidence it leaves. A run stopped within its estimate tells nothing: Shoal
stops by rank, not by who overran, so it may have been stopped for work beside
it. Until a later whole run says what it needs, the central prediction is at
least the highest such peak. A build an idle machine started as its margin
gave way to memory outside Shoal was admitted at what that memory left it, as
[Memory outside Shoal](#memory-outside-shoal) says. The margin comes from the job's errors as for any
run, and the stop's miss joins them, so it stays higher after a whole run
follows. The next admission then waits for the stopped peak plus the margin,
rather than admitting the job where it was stopped again. On a machine of a
hub, a protection stop's lower bound reaches the other machines' estimates of
the job's rerun, as
[A stopped job's lower bound](hub.md#a-stopped-jobs-lower-bound) says.

A peak counts what the job swapped out at full size. Without the pressure that
swapped it out, it would have stayed in memory.

A peak counts the job's active page cache and leaves out its inactive cache,
as the slice's memory does under
[Protection under a limit](protection.md#protection-under-a-limit). The kernel
throttles a job without room for the files it keeps re-reading, so an estimate
without them admits more than the slice holds. Inactive cache frees cheaply,
and counting it would size a job by every file it read once.

A runner that ended without taking its job keeps no run, since it measured
nothing of the job.

One record kind keeps the runs of every kind Shoal measures, a record for each
repository, kind and key, with that key's runs. A CI job's key is its workflow
and job name. The store keeps a key's latest 40 runs that its estimate reads,
so the oldest errors still have runs before them, and forgets a key that has
not run for 30 days. It also keeps a key's whole runs of the last 7 days
beyond those, for the medians the hub compares machines'
[speeds](hub.md#capacity-reports) by. It keeps every other run of the last
week too, which [placement](hub.md#policies) reads as each repository's
demand.

### Expected duration

A run's expected duration follows the rule of its expected memory: the median
of its key's latest whole runs, plus the error that nine in ten of its
prediction errors reach no higher than, borrowed from its family or its
repository while it has fewer than 10. Its errors and margin are shares of the
prediction rather than seconds, since a duration scales with the work. A run's
duration leaves out its pauses,
and only a whole run that the OOM killer did not hit says how long its key
takes. A key without errors has no expected duration.

[Bookings](#bookings) and [Commands that run long](#commands-that-run-long)
read it. A run that admission counts at an agent's start
has no expected duration either.

### Reservation

A job reaches its peak late, while it builds and runs tests. Until it ends, it
therefore reserves what it has yet to use: its expected memory less what its
workspace uses now. Counting it only while it is young would let each pass
admit another job against memory the running ones will soon need. Once its
curve matches earlier runs of its job, its expected memory is what they
predict it still needs, as [Prediction](#prediction) says.

What the workspace uses is read as its peaks are, from its scopes' working
set. A usage sample counts no page cache, so a job at its peak would still
reserve its active cache, which the slice's reading already holds. A
container job's containers run in the runtime's own scopes, so their memory
from the latest usage sample adds to that working set.

### Jobs start as commands do

A job meets the rules of a [command](#reservation-of-a-command). It reserves
its whole expected memory from its start, or the jobs it runs under a
jobserver, as [Concurrency](#concurrency) says, so it waits for no stagger. With no
job, command or seed build running and memory healthy, one starts whatever its
estimate, where it fits beside [memory outside
Shoal](#memory-outside-shoal). The agents beside it free no memory by its
waiting, so on a machine that always runs agents a job larger than its free
memory would wait for good.

### Busy CPU

A job beside running ones waits while the CPU has stayed at or above the CPU
warning level over its window. Further jobs on a saturated CPU only slow every
job down. The reading includes niced time, since jobs run niced.

The first job never waits for the CPU, so agents' load cannot starve jobs.
Agents never wait for it.

Only `dynamic` reads the CPU; a number caps the count instead. The reading
comes from the overload monitor's samples, taken while `machine.max_jobs` is
`dynamic`. No second sampler runs.

## Commands and seed builds

An agent's memory comes from the builds and tests it runs later, which range
from nothing to a whole test suite. Agents build at once often enough that a
machine running N agents has about N builds at its worst moments. A memory
profile per agent would over-reserve for most agents, or under-reserve for the
heaviest quarter. So the commands that do the heavy work wait for memory,
measured per command, while agents read and think beside them.

Every `shoal run` command, a `[commands]` entry or `shoal run -- …`, and every
seed build takes admission as a one-shot run of its own kind. No flag opts a
command in: a light command, such as `edit`, measures small and fits at once.

### Who owns a command

A `shoal run` command can wait an hour for memory, and an agent that waits
for it is idle. Shoal stops idle agents first. A command in its agent's
process tree would die with each such stop, and its rerun would start at the
back of the queue. An agent's run in its own workspace therefore belongs to
that workspace. The client hands it to a runner the daemon starts in a
session of its own, outside the agent's process tree and without its
execution's identity, so an agent's stop leaves it alone. The runner acts with a scope token its space issued for the run,
since the agent's own token ends with the agent, and runs the command as an
attached `shoal run` would: admission, pauses, stops and reruns are the same.

The client follows the run over a connection of its own. It execs itself
again marked as a process that only waits, so it keeps no agent
[working](protection.md#idle-and-working). Its connection ending before the
run cancels the run: the daemon stops the runner as an interrupt would. A
protection stop of the agent, such as an idle sleep or making room, first
marks the space's runs as kept, so the end of the clients the agent ran
cancels nothing. A stop that cannot be delivered releases the runs it kept.
A kept run's result goes to the agent as an update, which restores it. So
does a run's result that no client follows as it ends.

A client that received a result its agent never read leaves the result lost
when Shoal stops the idle agent before the agent's tool passed it on. A stop
of an idle agent, once delivered, therefore sends as updates the results that
clients received after the agent's turn ended. A run that ended during the turn reached the
agent through the tool that ran it.

The daemon keeps each run in the store, so a client follows it, and its
runner reports its end, across a daemon restart. The daemon that started
a runner ends its run as failed when the runner exits without reporting.
Only a runner's parent can wait on it, so a daemon that starts checks every
few seconds whether each runner of a run it finds unended still runs. A run
whose runner is gone, or was never recorded because the daemon stopped as it
started the runner, ends as failed. When the space hands over another
run, the daemon removes the runs that ended an hour or more before, with
their output files. The workspace's removal takes the rest.
[`handed_runs.qnt`](../../crates/shoal-agents/specs/handed_runs.qnt) models
the orders in which these events arrive.

A run that waits or runs goes with its space when a
[package](hub.md#hand-over) carries the space to another machine. The package
keeps the run's command, its directory within the worktree, when it first
arrived, and the variables its caller set beyond those every process of its
machine and its space get. It leaves out the variables that name what only
that machine has: its tools' `PATH`, the directories such as `PWD`, `HOME` and
`TMPDIR`, the login session such as `SSH_AUTH_SOCK`, and any value naming a
path in the worktree there.

Before a hand-over's stop, the daemon marks the space's runs as carried, so
the ends the stop causes tell no agent. A space that stays gets its runs back,
and the results of those the stop ended go to its agent as updates. A daemon
that starts gives back the runs an earlier daemon marked: a run lasts only as
long as its space here, so a hand-over that went ahead took them with the
space.

The destination records each run it received. Once the space's worktree is
ready, it starts the run's runner with that machine's variables beneath the
caller's and the space's above them. A worktree still preparing, or whose
preparation failed until `shoal setup` retries it, keeps the runs waiting. A
run whose runner does not start, or whose variables there cannot be read,
ends as failed, and its result goes to the agent as an update. The runner's admission keeps the run's first arrival: the
queue places it after the entries that arrived before it, as a
[kept place](#arrival) does. A recorded run that waits for its runner is not
one a restart ends as failed.

Only an agent's run in the agent's own workspace goes to a runner, as the
daemon tells from the caller's execution: no stop of Shoal's ends another
process, such as the user's shell, and the result of a run in another
workspace would reach that workspace's agent, which did not ask for it.
`shoal run --attached`, standard input that may carry input, such as a
terminal or a pipe, and a run inside an admitted command keep the command in
the caller's process tree. A command may read its caller's input, which a
runner has no access to.

### Expected memory of a command

A command is expected to use what its earlier runs estimate, as a job is. Its
key is a configured command's name, so an entry run with narrower arguments
errs high, or the exact arguments of `shoal run -- …`. A seed build's key is
its repository.

Arguments of `shoal run -- …` with no runs of their own take their family's
central prediction: the median peak of the latest whole runs of the same
program and words before the first option, such as `cargo nextest run`. Agents
change a test filter on almost every run, and a narrow filter uses about what
the whole package does, since the filter applies after the build. A median
rather than a high percentile lets the narrow runs that agents mostly make set
the price, so one run of the whole workspace does not hold back every new
filter. A run that turns out bigger and is stopped past its estimate raises
the estimate and runs again.

A configured command without runs, and arguments whose family has no whole
runs, take the median of the central predictions of the repository's commands
instead.

A command's margin reads its own errors once it has 10, else its family's,
else its repository's. A family's arguments share a program and so err alike,
which a new filter's own few runs cannot yet show. A command or seed build
without errors of its own or borrowed is unknown, and waits as an unknown job
does. `shoal log` and a waiting
command's message name its estimate, its margin, and whose runs and errors set
them.

### Reservation of a command

A command reserves what it has yet to use until it ends, as a job does, from
its own reports of what it holds. Its reservation counts its whole estimate
from its start, or the jobs it runs under a jobserver or took as it started,
as [Concurrency](#concurrency) and
[Concurrency at start](#concurrency-at-start) say, so it needs no stagger.
Once its curve matches earlier runs of its key, it counts at what they
predict it still needs, as [Prediction](#prediction) says. It holds no slot, since no count of
builds fits every machine.

With no job, command or seed build running, one starts whatever its estimate,
where it fits beside [memory outside Shoal](#memory-outside-shoal). The agents
beside it free no memory by its waiting, so it would wait for good. A pooled
CI job the hub granted this machine runs nothing until it starts, so it keeps
that exception, which its bid took.

Admission counts a job, command or seed build, waiting or running, at no more
than the machine's work may use: the memory below the warning threshold, of
the machine or of the work's limit, whichever holds less. Its margin gives
way first. A build whose estimate passes the machine would otherwise never
fit beside other work, and while it runs it would hold back every other start.
Capped, it waits until the machine's work is free, books its start where that
happens, and while it runs leaves what the machine holds beyond it to other
work. Its estimate stays whole, so its runs keep calibrating it, and its wait
names the whole machine beside the estimate.

Low disk holds back every job, command and seed build, the first too. A build
writes much of what it uses to disk.

Admission reads the free space of each filesystem that holds daemon state, a
workspace or a repository's directory of workspaces. The fullest one decides,
and the machine's hold names it, with its free space. A path whose read fails,
such as a removed workspace's, holds nothing, so a failed read never holds
every start on a machine with room.

A missing reading holds work only for memory, and for the CPU a job beside
running ones, and the hold names which. Critical memory holds as pressure,
not as a missing reading.

### Concurrency

Build tools size their parallelism by the cores, never by memory, so a
build's memory is mostly how many jobs it runs at once, times what one job
costs. Shoal therefore sets how many jobs a build runs, rather than guessing
what it will use. Each admitted command runs under a make jobserver of its
own, which its wrapper holds. A seed build's steps on the host share one,
which the daemon holds, since it runs them. A seed build [in an
image](repositories.md#seeds-in-an-image) runs without one, since no process
the runtime starts inherits its descriptor, so admission counts it at its
whole estimate. A CI job's steps share one that its
wrapper holds, which only `CARGO_MAKEFLAGS` names, as
[A job's steps reach its jobserver](runner.md#a-jobs-steps-reach-its-jobserver)
says.

For scripts in commands and seed builds, `CARGO_MAKEFLAGS` names the fifo by path.
Cargo and rustc can reopen it even when a script closes inherited
descriptors. They follow the jobserver over their own `-j`.
`MAKEFLAGS` names the inherited descriptor with `--jobserver-fds` and
numeric `--jobserver-auth`. GCC 12 reads the first `--jobserver-auth`
and expects descriptors.
GNU make expands a conditional in those flags before parsing them. When
`.FEATURES` includes `jobserver-fifo` (make 4.4 and later), make checks
whether the descriptor still names the fifo. On Linux, make resolves
`/dev/fd/N`. On macOS, opening that path duplicates the descriptor, so
make compares the device and inode that `stat` reads on standard input
with those of the fifo. If they match, make keeps numeric
authentication for recursive recipes such as GCC 12 LTO links. Otherwise
make uses `--jobserver-auth=fifo:PATH` to reopen the fifo. Older make
versions keep the descriptor. Ninja 1.13 reads the path directly from
the unexpanded flags. GNU make and GCC's LTO follow the jobserver unless
`-j` gives them a number of jobs.

Cargo regenerates `CARGO_MAKEFLAGS` for build scripts. The cmake crate
copies those flags to `MAKEFLAGS`. Older make versions reject fifo
options, so Shoal gives Cargo numeric authentication for direct launches,
including `env cargo build` and simple shell commands such as
`sh -c 'cargo build'`. For compound commands and scripts, Shoal keeps
the fifo path because an intermediate process may close descriptors.

When make keeps the descriptor, it stops exporting `CARGO_MAKEFLAGS`.
Cargo in a recursive recipe then reads the descriptors from make's own
`MAKEFLAGS`. This keeps numeric authentication through Cargo and CMake
even when the inner make is older than the outer one.

When a script starts Cargo and a build script forwards the fifo options,
GNU make 4.0 through 4.3 can replace them with the inherited descriptor
through `GNUMAKEFLAGS`. Make clears that variable after parsing it.
Make 3.81 ignores it. Those older versions still need the descriptor
to reach the jobserver.

The build keeps the flags it inherits, such as make's `n`, except for
job options, which Shoal replaces. The jobserver counts idle tokens
by taking them all and putting back those the grant keeps, since macOS counts no bytes
waiting in a fifo.

Each token in the fifo lets the build run one more job beside the one each
client runs without a token. Tokens added mid-run take effect at once, and a
job that ends gives its token back. Memory protection must read memory for
Shoal to control jobs, and a build whose estimate is unknown runs as many as
its tools choose.

The daemon decides and the wrapper acts. A command or CI job starts without
tokens, so it runs one job. Each admission pass grants each command a number of tokens,
and the wrapper puts in those it lacks, or takes back those beyond the grant
as jobs give them back, since a job runs on until it ends. The wrapper reads
the fifo with each reading of the command's memory and reports its tokens,
those in circulation and those idle in the fifo, whenever they change. A CI
job's memory comes from its workspace's usage samples, not its wrapper, so
its wrapper reads the fifo every second, and the grants and reports travel
over its execution's connection. A build whose clients hold every token
would run more jobs, so its report wakes the queue.

A command or CI job counts at what its jobs are expected to use, as
[Expected memory by jobs](#expected-memory-by-jobs) says, or at what it holds
now with the cost of each job younger than a minute, whichever is more. A
job's cost past the jobs its key's runs say anything of is the most memory a
job of its key's recorded runs held, a step's memory shared among the jobs
it ran, else the most of its repository's runs. Without either, its estimate
covers a job on each core, which its tools ran without a jobserver, so its
tokens need no room until they pass the cores. No source raises a job's cost
above its key's central estimate, since one job holds no more than its whole
run. So one run that held much memory at one job keeps no other command of
its repository waiting past its own estimate. A key without a fit whose
runs show it never reads the fifo counts at no less than its whole estimate.
A key with a fit counts by it either way: its runs at the jobs they recorded
show what its tools ran, and tokens it never takes let it grow no further. A
run shows that it never reads the fifo only where a token waited in its fifo
throughout a step and no client took it, and no step of the key's runs saw a
client take one. A run can show nothing while no token waits, so a key whose
steps show neither counts as reading the fifo. Each step records this apart
from its concurrency, which counts the jobs Shoal set, so a run whose
concurrency Shoal set otherwise, as [at its start](#concurrency-at-start),
never makes its key look like one that reads the fifo. So a command or CI job
waits only until one job fits, and grows from there.
A CI job runs under a jobserver only where its steps reach Shoal and its
fifo's path, its estimate is known and memory protection reads memory, so a
waiting job counts at one job only then. Admitted, it counts at one job until its
runner starts, and by its jobs once its wrapper registers the jobserver.
Between the two, for the moment the wrapper takes to start, it counts at
its whole estimate, as after a daemon restart.
A running build whose curve matches earlier runs costs each job what
[Prediction](#prediction) predicts from then on instead.

Each pass, after it weighs the waiting entries, grants tokens in rank order,
from the stop order's running commands, seed builds and CI jobs, so the
highest-ranked build fills first. CI jobs stop last, so they fill before
any command:

- A command gets one more token only where its clients hold every token,
  and the job it lets start fits what the pass leaves free beside the
  running work without displacing any. Below a booking, it fits beside the
  booked build or its command is predicted to end first, as a build that
  passes a booking does. A build of the booked build's band or above passes
  the booking whatever its end: running work goes before waiting work of its
  band, so its jobs take memory the booked build waits for, as its own
  memory does. Unless it is predicted to end before the booking, its job
  leaves the booked build that much less beside it, so a lower-ranked build
  cannot take the same spare. The booked build then waits at most until
  those builds end, since no build starts past its booking. Behind a build
  without an estimate, none grows.
- A command gets at most a token for each core beside its own job.
- Where the running work's reservations pass what is free, the
  lowest-ranked commands lose tokens until they no longer do.
- A memory warning halves every command's tokens at once, as it begins. No
  command grows until memory reads healthy again.

A command at its single job that still does not fit gives its memory back as
any command does, or protection stops it. A paused command counts at the jobs
its clients still hold.

A token a client held as it died never comes back: a job the OOM killer
ends takes its token with it. Shoal puts none back. Nothing shows which
dead process held a token, since rustc holds tokens in threads and every
descendant inherits the descriptor, so a refill would guess and could hand
the build more jobs than its grant. A job killed mid-build almost always
fails the build anyway, and a lost token only makes the build run fewer jobs
than granted, while admission counts it until the build ends.

A `shoal run` inside an admitted command inherits its jobserver, as its
admission does. A daemon that restarts while a command or CI job runs counts
it at its whole estimate until its wrapper reports a jobserver, and then
takes up the grant the wrapper follows. A command or seed build whose
jobserver cannot be made fails rather than run as many jobs as its tools
choose, since admission counted it at one job. So does a CI job's wrapper.

### Expected memory by jobs

A build's peak is mostly what it holds whatever its jobs, plus what each job
it runs at once adds. A key's runs at different jobs thus peak far apart: one
CI job's runs at sixteen jobs reached 26 GiB, and its runs at one job about
6 GiB. A median and margin over all of them would count a build admitted at
one job at what sixteen used.

So a key whose runs recorded the jobs Shoal let them run is fitted as a fixed
overhead plus a cost per job. The fit reads the latest 20 whole runs that
recorded their jobs, at least 3. The cost per job is the median of the slopes
between each two runs at different jobs, never below nothing, and the
overhead the median of what each run held beyond its jobs' cost. A median of
slopes moves little for one run far from the rest, such as a cold build
among warm ones. Runs at one number of jobs alone fit a cost of nothing per
job up to it, and the median of their peaks as the overhead.

The fit says what the build holds up to the most jobs a run it read ran.
Each job past that costs the job cost [Concurrency](#concurrency) gives, the
most a job of the key's runs held, so a build grows past what its runs have
shown only as that cautious cost fits.

The margin covers how far the fit misses per job. Each run that recorded its
jobs misses the fit of the runs before it by its peak less that fit's
prediction at its jobs, shared among its jobs. A run past the most jobs that
fit read tells nothing, since its job cost prices it. The margin is the miss
per job that 95 in 100 of these reach no higher than, times the jobs. A
build at one job then carries the miss of one job rather than that of
sixteen. A key with fewer than 10 misses of its own takes its repository's:
those of every key, each against its own runs.

A run stopped past what it was counted at needed more than it reached at
its jobs. From those jobs on, the build counts at no less than that peak,
and the run's miss joins the margin where it passed the fit. A stop says
nothing of fewer jobs, so it holds back no smaller grant, and two stops at
different jobs each hold from their own. A whole run at as many jobs or more
ends a stop's floor; one at fewer jobs leaves it. A floor outlasts the runs
the fit reads, and the store keeps a stop until a whole run clears it. A stop whose jobs Shoal did
not record, such as the lower bound a CI job carries from another machine,
holds from one job, whatever floors its own runs set at more jobs. A model
keeps two floors. Past that, the two of the most jobs merge into one floor at
the higher peak. It holds from the fewer jobs, and only a whole run at the
more jobs clears it.

A build counted by its jobs counts everywhere at the same figures: its count
at its jobs, and the margin per job at those jobs as its margin. A waiting
build counts at one job, in admission, its booking and the room an idle
machine checks beside memory outside Shoal; a running one at the jobs it
runs, in bookings, the cap at the machine's memory and the margins running
builds still hold. Its run records its count at the most jobs it ran as what
admission counted it at, so a stop past that count raises its next estimate
however far below its whole estimate it fell.

The fit and margin count only builds under a jobserver, whose jobs Shoal
sets. A key with fewer than 3 whole runs at known jobs, or whose repository
has no misses at known jobs, counts as [Concurrency](#concurrency) says
without them. The key's whole estimate still reads every run, and a build
Shoal sets no jobs for counts at it.

The runs a fit reads are the latest by count, not by time, so a quiet day or
two loses nothing. Newer runs carry no more weight: a replay found that
weighting by recency added stops while workloads stayed alike, and did
little once they changed.

### Concurrency at start

Some build tools read no jobserver: nextest runs its tests on threads of its
own, and `xcodebuild` reads neither a jobserver nor a CPU quota. Such a tool
takes a number of jobs as its run starts, which stays until the run ends.
Each tool implements one interface in its own module of `shoal-core`'s
`build_tools`, and nothing else names a tool. The interface says whether a
command reaches the tool, what makes the tool run a number of jobs, and
what reads the memory a run causes outside its process tree.

A command's tools are those whose own check of its words, a configured
command's definition or the arguments of `shoal run -- …`, finds them, or
whose preset its space's settings set up where the tool reaches every
command there:

- `cargo` reaches a command that runs nextest. It sets
  `NEXTEST_TEST_THREADS`, and its build follows the jobserver. A count fixed
  for the whole run would hold a build's memory for jobs the jobserver gives
  it only as memory frees, so a command without nextest takes none. A
  script that runs nextest goes unseen.
- `xcode` reaches a command that runs `xcodebuild`, and every command of a
  repository with the `xcode` preset, whose `xcodebuild` wrapper reads the
  jobs from `SHOAL_XCODEBUILD_JOBS`. It adds `-jobs N`,
  `-parallel-testing-worker-count N` and
  `-maximum-concurrent-test-simulator-destinations 1`, since each
  destination runs workers of its own.

A command that no tool reaches takes a CPU quota instead, where its key's
runs show it never reads the fifo, as [Concurrency](#concurrency) says. Its
N is granted as a tool's is, and its scope takes a CPU quota of N cores.
Rust's `available_parallelism`, Go and the JVM size their threads by that
quota, so their memory follows N. A quota also caps CPU time, so it never
takes a command whose runs read the fifo, or one whose runs show neither.
A command without a scope of its own, as on macOS, runs without the quota
but still counts at N jobs.

The command still runs under a jobserver, as [Concurrency](#concurrency)
says, beside its tools' jobs. A tool that ignores the jobserver costs it
nothing, and a command that the `xcode` preset reaches may run other
builds, such as Cargo's, that read it. A token below N needs no room, so
the jobserver grows to N at once and stops there while no client takes
its tokens.

Admission counts a waiting command with tools at one job, as a command
under a jobserver. The pass that admits it then grants N, the most jobs
that fit, by the rule that grants tokens: each job more takes the room of
one more token, counted young. Commands start in the order the pass admits
them, with the room the running commands' tokens leave. Under a memory
warning, or while the running work's reservations pass what is free, N is
one. N is at most the cores. A command admitted with `--now`, or whose
estimate is unknown, takes no N, and its tools run as many jobs as they
choose. Its tools still count what they cause outside its tree.

A running command counts at N jobs or at its jobserver's jobs, whichever
is more, until it ends. A token below N needs no room, and taking one back
frees none. N never changes, so memory pressure goes straight to the
command's [ride-out, pause or stop](protection.md#overruns).

The wrapper adds each tool's variables where the command's environment
lacks them, and its arguments after the command's own, each flag only where
the command passes none. The agent's own `--test-threads` or `-jobs` thus
wins. Its reads record as the run's concurrency N, or its jobserver's jobs
where more, so its key's job cost follows from the jobs Shoal granted, and
calibration absorbs what the agent's own flags change. A daemon that
restarts while the command runs learns N from the wrapper's renewed
request, and counts each of its jobs as young, since it knows none of
their ages.

On macOS, parallel testing boots simulator clones of a GB or more each,
which run under CoreSimulatorService and launchd outside the run's tree.
The `xcode` tool reads `ps` with each read of the tree, and the run holds
the physical footprint of each simulator's `launchd_sim` and the processes
below it, for each simulator booted after the run began. The footprint
counts compressed and swapped pages, which `ps`'s resident size leaves
out. One that another run boots
meanwhile counts for both, which errs high. Linux runs commands in scopes
and boots no simulators, so it reads nothing outside them.

### Waiting commands

A waiting command is a queue entry ranked with its workspace. One that does
not fit books its start, and the builds and agents ranked below it wait for
it, as [Bookings](#bookings) says.

A seed build prepares the work that starts from its seed: the waiting CI
jobs of its repository, and the waiting launches of its workspaces whose
worktree is yet to be made, such as a launch a blocker holds before
preparation. Each would otherwise rebuild what the seed builds once, so a
seed that falls behind the default branch costs every such job. A launch
whose workspace is prepared already took the seed, and needs none. Nor does
a copy of a live workspace, which takes that workspace's files instead, or a
[pooled start](#pooled-starts), which may open a chat. Nor does a pooled
CI job the hub offers other machines too, until this machine wins it, so no
bidder builds a seed for a job another machine may win.

Such work waits for the build only where the build brings its build inputs,
as [Work that waits for its seed](#work-that-waits-for-its-seed) says. The
build therefore goes just ahead of the first waiting entry that waits for it,
at that entry's priority and tier, as [Rank taken from other
work](#rank-taken-from-other-work) says. It takes memory from running work
only where that entry would. A merge that moves the default branch thus
pauses or stops no running work, unless the work that needs the seed
outranks it.

A seed build that no waiting work needs goes after every entry. It takes
memory from no running work, and starts once memory that nothing ranked
above it takes fits it. Once no job, command or seed build runs, it starts
whatever its estimate, as any first one does. On a small machine its estimate
fills memory, so agents' commands wait while it builds.

Several seed builds, of different repositories, go in arrival order. Its
entry names its [task space](spaces.md#task-spaces), whose priority it never
takes.

#### Work that waits for its seed

Work that starts from its seed waits for a seed build that waits or runs
when the build's commit has the build inputs of the work's commit and no
kept snapshot does. Its commit is a job's run commit, or the revision a
waiting launch's new worktree checks out. The
[seed waits](repositories.md#seed-waits) decide this from the diffs of the
commits. Other work starts from the best snapshot it has at once.

Work waits only for a build where it would start from the snapshot. A seed
that [builds in an image](repositories.md#seeds-in-an-image) suits only a
job whose labels ask for `[shoal, docker]`, and a seed built on the host
suits only other work. So a launch never waits for a build in an image.

Admission leaves the waiting work out, held by `SeedBuild`, which
`shoal queue` shows. It books no memory, so other work fills the machine
while the seed builds. A pooled CI job the hub granted this machine keeps
its claim but holds no room either, which the build may need. Ranking keeps its place and the seed build goes
ahead of it, so it starts first once the seed publishes its snapshot,
before work ranked below it.

`shoal queue start` of such work starts its seed build at once, unless the
build runs already, and leaves the work queued. The work then starts as
admission allows, under the limits, once the build publishes its
snapshot.

A new workspace prepares its worktree before its launch reaches admission.
So its preparation waits instead, once the worktree is made and before it
takes a snapshot. Removing the workspace ends the wait, and its worktree
starts without the seed. Ranking counts its launch as waiting for the
build, which goes ahead of it. `--now` skips the queue's limits, not this
wait, as it skips no setup.

The wrapper holds the admission over a connection of its own, separate from
its execution's, so a long wait holds back no daemon update. After a daemon
restart it asks again as its running execution's, which only that execution's
wrapper may. After a restart between admission and the run's registration,
the wrapper waits for that registration, which comes before the command
starts, so it never asks again as a new command.

The wrapper sends the run's end until the daemon says it recorded it, as
[Reports sent again](daemon.md#reports-sent-again) describes.

A `shoal run` inside an admitted command or a CI job takes no admission of its
own. The enclosing run's reads count what it holds, and waiting for memory the
enclosing run holds would never end.

### Commands that run long

A hung command holds its memory while the work behind it waits. A command
that has run three times its [expected duration](#expected-duration), and at
least 5 minutes beyond it, therefore sends its space's agent one alert. The
alert names the command, its expected duration and how long it has run, and
wakes an asleep agent. Both thresholds are fixed. The time counts the
command's own time, its pauses left out, as its expected duration does.

Shoal stops nothing for it: only the agent knows whether its command can
hang. A command without an expected duration sends no alert, nor does a seed
build. A daemon restart counts the time again from the run's new admission.

### Agents count at their base

An agent counts at its base, what it uses outside its space's commands. No
agent thus reserves memory for a build it may never run.

An agent that builds directly takes no admission. Its instructions name the
configured commands and say to build through `shoal run`. Its hook says so
again when its own memory rises by a build's worth during a tool call.
Protection stays the backstop.

### Rejected alternatives

A shim for build tools on `PATH`, or a rewrite of the agent's tool calls, would
change those tools invisibly, miss calls by full path or from scripts, and
need matching per language. Named commands are explicit and keep a stable
estimate per name.

Protection pauses a command only for memory in use, where a pause loses less
work than a stop, as [Pause or stop](protection.md#pause-or-stop) says. Under
stall it stops commands rather than pausing them: pushing a frozen build's
memory to swap writes to a disk the thrashing machine already waits on.

## Restores

An automatic restore is a typed queue entry, ordered with launches. It is
queued once the stopped agent's processes are proven stopped.
[Agent stops and restores](agent-lifecycle.md) says when an agent stops.

### What a restore waits for

One daemon operation decides what a queued restore waits for, from the agent's
recovery record, whoever carries the restore out. The two thus cannot drift
apart. [What a restore waits for](../reference/queue.md#what-a-restore-waits-for)
lists each stop's wait. A restore the user asked for waits for a free slot.

The daemon marks a load or disk stop mid-turn in the recovery record before the
stop. Its restore waits for the recovery interval's healthy readings, and one
such restore starts per interval.

The daemon counts an agent's OOM kills until it finishes a turn, in a record
of its space rather than the recovery record: each restore forgets its
record, while the count must last across the restores that the OOM killer
ends again. A kill
the daemon did not hear of, such as one while it was down, counts once from the
stop's recovery record. While the count stands, the restore also waits for the
count's backoff and then for healthy readings, which bind its admission, after
any update it waits for.

### Restores that wait for an update

An agent stopped between turns has nothing to do until an update arrives. Its
restore therefore holds no slot and holds back nothing until then. It keeps its
workspace from no cleanup, unless a `shoal sleep` timer or a turn retry will
wake it with work. Cleanup's removal cancels the restore and leaves the agent
stopped for `shoal restore`.

Woken, the restore is admitted as a launch is, once free disk space has
recovered. Later stops do not take back an update's admission.

Queue listings leave out a restore while it waits for an update. It takes no
slot and holds back no work, so listing it, numbering it or counting it in
the waiting total would make the work behind it seem to wait longer. The
daemon numbers the waiting entries after it resolves what each waits for, and
skips these restores. `shoal list` and `shoal status` show the agent as
asleep instead. The full set of entries still drives scheduling, wakeups and
explicit actions. `ListQueue` answers with every entry, since the wrapper,
`shoal attach` and the selector lookup of another machine's entries read it.
The listing requests for one machine or every machine filter the entries
after they gather them.

The pass distinguishes an update that Shoal recorded from one it can
deliver. If a wrapper has yet to wait, disk space has yet to recover or
an item claim prevents delivery, the pass checks for recorded updates
without taking the claim. This check only explains the wait. The queue
keeps the result with the entry's hold so status and the daemon log
report the same pass. The daemon logs the space and reason when a hold
starts or changes. A new memory reading alone does not repeat the line.

### Restores that wait for healthy readings

A restore of an agent stopped mid-turn that waits in its wrapper for healthy
readings keeps the agent's slot. A count thus lets it take that slot back
rather than counting it twice, which would deadlock a full machine of stopped
agents. Admission measures its memory as it does a new start's. Disabling recovery leaves the
agent for `shoal resume`.

Admission binds the recovery epoch. A stop, an OOM kill, a reload or a reading
that turns unsafe advances the epoch. Any of them before the agent restarts
returns the restore to its place. So does a daemon restart, for every restore
admitted on healthy readings, an OOM-killed agent's among them.

### Waits that hold back nothing

An entry that waits for anything besides a slot, such as healthy readings, an
update or a blocker, keeps its place. It holds back no work queued behind it.
The stopped agent's slot still counts, and admission measures memory.
The limits, not the order, thus keep new starts from undoing the protection.

### Who carries a restore out

Admission decides first, and the carrier second. The agent's waiting wrapper
carries the restore out while it holds its link. It takes the link once the
agent's processes are proven stopped, and admission hands it the restore
through that link. Otherwise the daemon starts the agent in a new place.

A wrapper whose execution has ended can no longer reattach. The daemon then
takes its restore over rather than dropping it. A block that a terminal
restored where the agent ran takes it over in turn while it holds its link,
as [Restored blocks](terminals.md#restored-blocks) says. Its agent holds
no slot meanwhile, as one the daemon starts does. A wrapper whose session
ends while it waits leaves its restore to the queue, as a running agent's
wrapper does.

The entry is keyed by its execution. A reattached wrapper thus keeps its place,
and a daemon restart cannot restore the agent twice. The slot passes to the
agent when its restored process registers. The wrapper watches queue changes
for its execution. Admission records the grant before the entry starts, so
the wrapper can take the grant as soon as it sees the starting entry.

### Restores `shoal resume` queues

`shoal resume` queues restores, since starting every stopped agent at once
would overload the machine. `--now` starts them at once, as `start --now` does.

No wrapper waits for such a restore. The daemon starts it through the queue
start worker, as it starts a launch in an existing workspace. Its stopped agent
holds no slot while it waits, so stopped agents past a limit cannot keep each
other from restoring.

The entry names the execution without referring to its record, which ended
with the agent. It leaves the queue once the recovery record or last session
is gone. A last session's admitted restore counts as a launch, since it has no
slot to take over.

## Starting entries

A starting entry keeps its slot until its agent registers. A short grace period
covers handoffs to the place a host opens, and daemon restarts. A dead start
thus cannot hold a slot. While a client holds an entry, the daemon watches
that entry and the connection. It releases the hold when the entry disappears
or the client disconnects.

An agent that registers while admission is held returns to the queue. When
disk protection holds admission, the refusal names disk protection and directs
the user to run `shoal status` outside a space on the launch machine for the
current disk problem.

The daemon starts admitted entries through a detached CLI worker that carries
the queuing terminal's origin, since terminal launch logic stays in the CLI.
[Where an admitted agent runs](../reference/queue.md#where-an-admitted-agent-runs)
says where it opens.

A start that fails ends its entry, and a launch stays on its space as failed.
A restore that failed because this machine could not reach the hub returns
to the queue instead, and waits until the machine reaches the hub. Its agent
thus comes back once the link opens, without the user. The daemon tells the
two apart by the code of its refusal that failed the start, which the worker
passes on. It keeps the wait in memory: after a restart, the restore's start
waits for the link first, as [the space tree](hub.md#the-space-tree-across-machines)
says.

The worker outlives the start it serves, and the daemon too, so it may report
its failure, or its agent may register, after that start ended. A launch that
waits again, once its start failed or admission returned it, therefore waits
under a new entry ID. Nothing an earlier start's worker sends reaches it.

## Blockers

Admission passes over a launch until its
[blockers](../reference/queue.md#blockers) clear. An implementing agent
groups automatic blockers by assigned issue. Until a workspace has a
worktree, the registered checkout supplies its mode settings.
The blocker poll updates the groups from the watched dependencies while
a launch waits in the queue.
Until the first successful dependency read, the launch keeps its initial
groups. When one group clears, the worker can start once its explicit
blockers clear.
A target the caller also named stays explicit. A move, removal or failed
start keeps the groups alongside the remaining forge blockers for resume.

Admission checks the space’s own blockers alongside the launch’s waits.
The queue admission claim orders a [blocker edit](progress.md#editing-space-blockers)
against both ordinary and immediate admission. An edit that commits first
holds the launch. Once admission starts the launch, the edit applies to the
agent’s work. A waiting preparation checks the space’s blockers again when
it claims the worktree. Preparation already in progress continues.

A space clears once it is done at its current HEAD, not once it merges.
Blocked agents thus start before review. A commit after `shoal done` is new
work and blocks them again. A new workspace's preparation waits for its
blockers too.

A blocker only holds a launch and never chooses what it builds on. A launch
can then wait for work without building on it, and builds on another space's
work only where its `--base` names that space. Its new branch starts from the
default branch or from that base, as any start's does.

A launch that blocks another becomes its workspace once it opens one. If the
launch never opened one, cancellation leaves its entry ID blocked. For
a space, [removal](cleanup.md#the-removal-path) preserves completion.
The queue keeps waiting on the permanent ID of unfinished work, even
after another space takes its number. Restoration under that ID lets
preparation and admission follow the restored space again.

A machine's queue waits for a space of any machine of the network, and for
one that waits in the hub's [pool](hub.md#the-pool). The hub's directory
says how a space this machine does not hold stands: a pooled one is not
done, and neither is one that another machine claimed and has yet to report,
such as a pooled start it just recorded. A missing entry clears only with a completion report. One its machine
records done counts as done only once that machine says its completion holds
at its current HEAD, which the directory does not show. Admission reads the
directory once a pass, and the blocker poll wakes it, so such a blocker
clears within that poll. While the hub cannot be reached, it blocks. A start
held on a space therefore goes wherever [Placement](hub.md#placement) sends
it, and the blocker goes along by the space's permanent ID. A queued
agent's entry ID means something only on its machine, so a start that
leaves that machine waits for the entry's space instead.

A move refuses to take a space a launch here waits for, as [Agents during a
move](moves.md#agents-during-a-move) says.

## Order

The queue starts the work that gets the most done with the fewest agents
running. Work close to finished goes before new work, and work that other work
waits on goes before the work that waits.

### One policy owns the order

One ordering policy, a `Scheduler`, orders admission and the listing alike. It
reads a snapshot of the entries, the spaces and what waits on what, and nothing
else. It owns the whole order, so a policy is replaced without touching
admission. A policy is code in `shoal-schedule`, never a script or a loaded
plugin.

Admission, with the limits and the readings that measure the machine, stays
with each machine's daemon, the only one that measures it. No policy replaces
it, so a policy changes only the order.

`shoal queue` starts and cancels entries, but it places none. A hand-placed
order would fight the rank. Positions count waiting entries machine-wide, as
admission does. For the same reason, every caller sees the whole queue, while
acting on an entry keeps the scope rules.

A space acts on the commands its own `shoal run` queued, as `shoal run --now`
starts them. Its own agent's launches and restores are left to the spaces
above it, since a stopped agent cannot restore itself.

### Every machine's queue

Each machine admits its own entries, so each keeps its own queue and the
positions it gives them. A start the hub placed on another machine would
otherwise vanish from its caller's view. `shoal queue` therefore lists every
joined machine's queue, this machine's first, each entry with its machine. A
start or a CI job that waits in the hub's [pool](hub.md#the-pool) is in no
machine's queue until a claim, so the listing shows it after the machines'
entries, with its space, as the hub's pool keeps it.

Admission weighs the pooled starts beside the machine's own entries, as
[Pooled starts](#pooled-starts) says.

The caller's daemon asks each other machine for its queue through the hub, as
the caller, and waits a few seconds at most. A machine that is offline or does
not answer is listed as unreachable, so one slow machine fails no listing.

A single-machine listing asks only that machine. It fails if the machine
cannot answer, since no other queue can supply its entries. It keeps the
repository origins that let a caller filter another machine's entries.
The selected daemon supplies its [live disk report](protection.md#live-disk-reports)
with the entries, even when its queue is empty.

An entry's ID is its machine's own. A start or cancel of another machine's
entry names that machine, and goes there through the hub. That machine checks
the caller's scope and permissions as it does for its own callers.

The caller's daemon resolves what a start or cancel names, so no client
joins listings to find the entry. It reads the listing of every machine's
queue, with this machine's entries narrowed to those the caller's scope
reaches. A pooled space names its pooled start, and an entry's ID names that
entry. A space names its agent's launch or restore, else its only entry. A
space with several other entries, such as commands, is refused as ambiguous.
The client then starts or cancels the entry by its ID and machine, or the
pooled start by its space. An entry that leaves the queue meanwhile is thus
refused, never replaced by another. A picker passes what it listed in the same
way.

### Priority

A space's [priority](../reference/queue.md#queue-order) goes first, so the user
decides what matters. Lower-priority work waits while higher-priority work
keeps coming, as the user chose.

A space's agent sets at most its own space's priority, as it gives permissions.
A label's priority comes from the repository config, so the labels an agent
edits on its issues are not capped.

For `shoal set --priority VALUE --recursive`, the daemon selects the target
and its descendants in parent-first order. The CLI sends the full change to
the target and a priority-only request to each descendant. Each space's
machine then checks the caller and records the priority itself, so a space on
another machine needs no second path.

### Scarcity

Within a priority, work fewer machines could run goes first. A pooled
start's scarcity is how many joined machines fit it by their last reports,
and an entry of the machine's own counts 1. So a Mac takes a start only it
can run before one a Linux machine could take. Scarcity reads last reports
rather than who is connected, so a machine that goes dark briefly changes no
order. Nothing reserves a slot for work that has not arrived: scarcity only
orders what waits.

### Schedules

The queue has one schedule: priority, then [scarcity](#scarcity), then tier,
then the rules within a tier. No setting changes it. A schedule that put other
work first within a priority, such as the longest chain of waiting work or a
warm prompt cache, would pass work of a higher tier, and would need a rule of
its own to keep from starving that work.

### Tiers

Within a priority, [tiers](../reference/queue.md#tiers) rank work by how close
it is to finished. A tier comes from what the work is, or from the work that
waits on it. Waiting raises no tier: a launch that has waited for hours still
goes after the build of a space whose PR is ready to merge. Priority alone
overrides the tier.

`finishing` means a PR ready to merge: open and out of draft. A draft PR still
changes, so its space ranks as `started` or `new`. A ready mark gives no tier,
since it may ask the user a question rather than offer work to merge.

CI jobs on PR heads and on the default branch rank in a tier of their own,
`checking`, above `finishing`. Every agent with an open PR waits on its CI to
go on, so such a job goes ahead of every space's agent and the commands it
starts, not only ahead of its own space's. No other work takes `checking`
from what waits on it, since that would let an agent hold back the jobs that
other agents wait on.

A CI job on a PR head that conflicts with its base goes to the lowest tier,
`conflicting`, and stays there. Its result goes unused, since the PR must be
rebased before it merges, so it runs only on capacity no other work of its
priority wants. The spaces it serves do not raise it. The conflict is the one
Shoal reports as a `merge_conflict` update, so a forge's guess about a head it
has not finished checking moves no job.

### Rank taken from other work

Priority and tier each flow along one dependency graph, from waiting work to
the work it waits on. Work that holds other work up thus runs first, so the
waiting work can go on. [Rank taken from other
work](../reference/queue.md#rank-taken-from-other-work) lists the waits.

A chat parent passes on only a priority of its own. An orchestrator's children
thus compete with every other worker.

CI jobs and reviews have no rank of their own beyond a job's tier. Each takes
the rank of the spaces it serves and goes ahead of their agents, which wait on
it. A `checking` job keeps its own tier above theirs.

A job on the default branch serves the workspaces that link its run, as a
merged workspace links its merge's runs while it waits for them. Within
`checking`, a PR's job orders by its space's steps and age, and a job that
serves no space only by its own arrival. Without the merged workspace, every
PR job that arrived after a merge would thus start before the merge's jobs.
Every merged space and broken-main detection wait for those jobs, so a
merged workspace with a low priority does not lower them below 50.

A seed build takes the rank of the first waiting entry that starts from its
seed, and goes just ahead of it.

### Areas

Within a tier, a launch of a new workspace whose issue shares fewer areas with
the existing workspaces of its repository goes first. Queued issues thus run
beside unrelated work rather than conflicting with it.

An area only orders. It never holds a launch while a slot is free, and every
area counts the same. A launch that shares areas waits while launches that
share fewer keep coming, as lower-priority work waits for higher. Only new
workspaces move, since other work's branch already exists.

### Arrival

Within a tier, once the other rules leave entries equal, the entry that arrived
first goes first. A command that runs again after a stop keeps the place its
first request took, however often it is stopped, and `shoal queue` counts its
wait from that request. A stop for higher-ranked work thus costs the command
its run but not its place behind the work that arrived since. No count of
stops exempts a command from giving way: its kept place bounds what each stop
costs instead.

The wrapper names the stopped run's execution as it asks again, and sends no
time of its own. The daemon keeps where each command's run waited for ten
minutes after it ends, by its execution, and gives that place only to the same
command in the same space. A daemon restart forgets it, so the run after a stop
then arrives anew.

### Jobs of one run

Within one CI run, the jobs that run in a Shoal workspace, which carry
`shoal` and not `docker`, start before the run's other jobs. They build the
run's code in a workspace, usually its longest work, and a run finishes with
its last job. Each run keeps the places its jobs had, so the order across runs
stays: a run's `shoal` jobs take the run's earliest places, and its other jobs
the rest. Jobs rank only in `checking`, `new` and `conflicting`, and a run's
jobs share one tier, so the rule acts inside those tiers. A machine ranks the
pooled jobs the hub offers it in the same order.

### Why an entry waits

Each waiting entry is in one state, so a wait never goes unexplained: next,
held, waiting for an update, or blocked. Each is a different situation for
whoever reads the queue. A next entry starts once a pass runs, a held one
once what holds it clears, a blocked one once its blockers are done, and the
restore of an agent that stopped idle only once something arrives for it,
which may be never.

An admission pass gives each entry it sees wait its state: blocked by its
blockers, waiting for an update, held by what the pass named, or next where
the pass named nothing. The stagger is too brief to report, so it leaves an
entry next. A restore that waits for the recovery interval's healthy
readings is held by them, since admission alone holds it back. A restore
that backs off after repeated OOM kills of its agent is held by its backoff.

The listing reads the blockers again, since they clear between passes, and
takes the rest from the last pass. A restore whose space's blockers stopped
it keeps a hold the pass named, since a message wakes it past them. An entry
that arrived since that pass is next, unless it is the restore of an agent
that stopped idle, which the listing leaves out while it waits for an
update. A pass leaves out an entry a caller holds to start
itself, and that entry keeps the state an earlier pass gave it. A `--here`
start that the queue keeps waiting thus stays held until the daemon sees
its caller let go. It does not list as next ahead of entries ranked above
it.

Memory past a level, low disk or a missing memory reading holds every heavy
start at once. Each entry's own reason then only repeats the machine's, and
hides the entries held for something else among them. The pass therefore
records the machine's hold, with its reading and the levels it waits for, and
marks the entries it holds. The listing names the hold once, and so does the
memory warning running agents get, with how many entries it holds: an agent
told that memory holds 18 entries knows its own work is what keeps them
waiting.

A coordinator hears nothing when a child's start is held or released. Holds
change with every pass, and a coordinator can rarely act on one, so the
alerts would be noise. A space's `session` section and `shoal list` show the state
of a space's queued agent for whoever asks.

## What the queue records

A policy change is measured against recorded work, not judged by a guess. The
queue therefore records each wait, and each measured run records how its
estimate held.

### Waits

When admission starts an entry, the queue records its wait: the kind of work,
its space and run, its rank at that pass with the tier it had before it took
rank from other work, the memory admission counted it at, when it arrived and
when it started, and whether the machine claimed it from the hub's
[pool](hub.md#the-pool). It also records how long each reason held it back.
A reason is what the passes named, its blockers, the update or healthy
readings a stopped run waits for, or `other` where a pass named nothing, such
as the stagger. A reason holds from the pass that first sees it until the
pass that sees another.

The daemon keeps the reasons of waiting entries in memory, as it keeps what
held each back at the last pass. A daemon restart forgets them, so the
reasons cover the wait from the first pass the daemon saw it in. A paused
command's resume records no wait, since its run records its pauses. Entries
that leave the queue unstarted, and starts the user forces, record none.

The store keeps the waits of the last week, as long as the records of runs
keep every run, so the two cover the same work.

### Runs

Each run a key's [record of runs](#expected-memory) keeps also records the
memory admission counted it at, how long each of its pauses lasted, and what
Shoal stopped it for: protection, higher-ranked work where a pause frees
nothing, a pause that outlasted its limit, or anything else, such as `shoal
stop`. It also records whether it ran again after Shoal stopped the run before
it, and whether it failed. These tell what a stop keeps of a run, as [Pause or
stop](protection.md#pause-or-stop) says, and which runs pause and for how
long, as [Which commands pause](#which-commands-pause) says. Beside its peak
and duration, the estimate shows how far each prediction missed. A CI job
records the estimate its job had as it ended, before its own run counts, which
is the one admission read unless another run of the job ended in between.

### Curves

Each run a key's record keeps, of a CI job, a command or a seed build, whole
or cut short, also records its curve: its memory, CPU, concurrency and
programs over time. A prediction of what a running run has yet to use can
then match it against the curves of earlier runs of its key. The estimate
reads only the peaks.

A curve is a series of steps of equal length from the run's start. A step
holds the highest memory a reading in it found and the mean CPU over it. It
also holds what explains that memory: the highest concurrency Shoal gave the
run, and the programs its processes ran, by executable name alone, with the
most processes of each that a reading found. A command's or CI job's
concurrency is the jobs it runs under its [jobserver](#concurrency): one for
each token its clients hold, and one more. A CI job's step takes the jobs
its wrapper last reported. A step of a run without one holds none. A step
also records what it showed of the jobserver's fifo: `read` where a client
held a token at a reading, `ignored` where a token waited at every reading
and no client held one, and `unknown` otherwise, as for a run without a
jobserver.

A step keeps only the few programs with the most processes, each name cut to
a bounded length, and a curve names a bounded number of programs. A curve
thus stays small enough for the one frame in which the wrapper sends a
command's end, whatever the command starts.

A command's and a seed build's step is 5 seconds, from the reads each second
that the wrapper and the daemon make for the peak. A command's CPU and
programs are its scope's where it runs in a scope of its own, and its process
tree's elsewhere, as its memory is. A CI job's step is 10 seconds, from its
workspace's usage samples, and counts from its claim. Each sample joins the
curve once, at the time it was read, with the programs its processes ran
then.

A curve holds at most 720 steps, whatever the run's length. Once a reading
falls past the last step, the step doubles and each pair of steps merges into
one, keeping the higher memory, concurrency and count of each program, the
mean CPU of both, and `ignored` only where both steps ignored the fifo. A curve thus keeps every peak a step held.

A step without a reading holds none. A [paused command](#paused-commands)
takes no reading, and its next reading counts its CPU from its resume, so its
curve stays comparable with those of runs that were never paused. The CPU it
used between its last reading and its pause counts in no step.

A process tree's CPU time falls when a child is reaped between its parent's
read and its own, and the child's time comes back in its parent's at a later
reading. A chain of such reaps keeps it fallen for a reading at each level.
The CPU therefore counts only past the highest total counted: a reading below
it holds no CPU, and the next past it counts from the reading that reached
it, so a reaped child's CPU counts once. A process that leaves the tree takes
its CPU time with it, and the tree's counts again once it passes that total.

`scripts/run_curves.py` writes one key's runs, with their curves, from a copy
of a machine's store, as a fixture for tests that replay them.

### Prediction

A build's memory is its concurrency times what one job costs, and that cost
repeats from run to run where the whole run's peak does not. A warm build
peaks far below a cold one, and a build in its long test tail needs little
of what it reached while it compiled. So a running command, seed build or CI
job counts at what the earlier runs of its key whose curves match its own
predict it still needs per job, rather than at its whole estimate until it
ends.

The daemon keeps each running command's and seed build's curve from the
reports it receives: a command's wrapper sends its CPU time with its memory,
and the most memory and jobs a read found since its previous report, as the
steps of a recorded curve keep the most of their reads.
A CI job's curve is its claim's. A run's admission reads the curves of its
key's latest whole runs that the OOM killer did not hit, as many as its
central prediction reads. A daemon that restarted while a command ran missed
its start, so it predicts nothing of it.

Matching reads each step's memory and cores per unit of concurrency, each
on a log scale. A build that reads no jobserver runs a job on each core at
one unit, so a difference of cores would otherwise outweigh any of memory.
Runs at another concurrency thus compare, and a
run that goes slower at lower concurrency only stretches in time, which
dynamic time warping absorbs. Open-end warping aligns the run's curve so
far with the start of each earlier run and finds the step of that run it
has reached, with the mean distance of the alignment. Each step the run
completes adds one row of the alignment per earlier run, rather than
starting over. Where steps are equally close, the run reaches the latest,
so a run in a level stretch reaches as far into it as it matches.

The closest earlier runs within a mean distance of 0.35, at most 5, are the
run's neighbours. Each neighbour's cost per job is first widened in time:
each step takes the highest within a twentieth of the run's length on each
side, so a run going slower stays covered. For each step ahead, the
prediction is the median of the neighbours' widened costs from the step
each reached on, the higher middle one of an even count. The highest of
those is the cost per job the run is predicted to reach. The run counts at
that cost times its jobs, plus the margin [Shortfalls](#shortfalls) gives,
so it reserves that less what it holds now, and never less than nothing.
That margin is also what swap on disk may hold of the run's reservation,
and what its booking keeps. The target set reads the same prediction step
by step, as [Memory over time](#memory-over-time) says. A prediction only lowers
what a run counts at: a run without a jobserver counts at no more than its
estimate, and a run under one costs each job no more than its key's runs
say of any job.

A run counts at its estimate, as before, while its key has fewer than 3
whole runs with curves, while it has fewer than 3 steps with a reading, while
no earlier run lies within the bound, and once it has run past the end of
every neighbour: it reached each one's last step and has more steps than
it. A run that turns heavier than its neighbours leaves them as its
distance grows, and counts at its estimate again. Until then, memory
protection covers it, as it covers any run that passes its estimate.

The programs each step ran do not join the distance. A replay of recorded
curves would show whether they improve the match.

#### Shortfalls

A key's margin measures how far a whole run's peak misses the median of
the peaks before it, so a key whose runs differ in size, as `shoal run test`
with and without a filter do, has a margin near its largest runs. Once a
run's curve matches, most of that difference is known, and what remains is
how far the matched prediction misses.

Each run's forecast measures that as it runs: the most bytes a step used
beyond the least the run was predicted to need before that step. The run's
record keeps it, for a stopped run too, since a stopped run used at least
that much more. A run's last step never completes, so the forecast
compares it as it fills, and the run's final curve once more before its
record keeps the shortfall. A command's readings count from its
admission, and its final curve from when its sampling began. The final
curve's steps but the last cover time it sampled, so it began no later
than their span before the run's end, and its steps are placed no
earlier than they fell. Once 10 of a key's latest 40 runs were predicted,
a prediction's margin is the largest of their shortfalls, in place of the
key's margin. Until then it is the key's margin.

A build counted by its jobs takes that margin once for the whole build,
in place of its fit's margin per job, and a waiting build keeps its fit's
margin at one job. A run that its estimate caps counts as margin only what
the cap leaves above its prediction. The [pooled reserve](#the-reserve)
and bookings so read the margin of what the run counts at. That margin
covers every miss of its key's latest predicted runs, more than the nine in
ten the pool assumes of a margin, so the pool errs high for it.

The largest shortfall, rather than a share of them, guards against a
prediction's misses, which cluster in a few runs: a run that peaks again
after its neighbours ended is short for many steps. Pooling the steps of
all runs instead lets the long runs that the prediction follows well
outweigh the few it misses.

A replay of the recorded runs of the repository's `test` command, each
matched against the whole runs before it and recorded with its shortfall,
compares margins over the 626 steps of 28 runs that a prediction counted:

| Margin | Counted, of the estimate | Unused reservation | Short steps |
|---|---|---|---|
| The key's, 9 to 12 GiB | 94% | 9.3 GiB·h | none |
| None | 32% | 2.0 GiB·h | 40%, in 18 runs |
| A 90th percentile of all steps' misses | 38% | – | 20%, in 11 runs |
| A 95th percentile of each run's largest | 62% | 5.5 GiB·h | 3%, in 1 run by 0.8 GiB |
| The largest of each run's largest | 64% | 5.8 GiB·h | none |

A short step is one where the run counted below the most it used from then
on, which its estimate covered. The unused reservation is what the run
counted beyond what it held, summed over time. Scaling the prediction by
how closely the neighbours matched, or taking the highest neighbour rather
than the median, left more steps short for the memory they freed. Most of
the runs matched one neighbour, so the highest and the median agree.

A simulation of overlapping runs shows what the freed memory does for the
work waiting behind them. It records the first 25 whole runs of the same
fixture with their shortfalls, then runs the 28 after them on a machine
whose memory follows each run's curve, with 6 to 12 GiB used outside Shoal.
The next run starts once its estimate fits below the warning level, at 85%
of RAM, beside what the running ones reserve. Past a critical level 1 GiB
higher, protection stops the newest run, which waits again and loses its
progress. With runs arriving 4 every 5 minutes:

| RAM | Margin | Last run ends after | Mean wait | Mean runs at once |
|---|---|---|---|---|
| 32 GiB | The key's | 70 min | 26 min | 1.13 |
| 32 GiB | From shortfalls | 64 min | 21 min | 1.24 |
| 40 GiB | The key's | 66 min | 22 min | 1.20 |
| 40 GiB | From shortfalls | 49 min | 11 min | 1.61 |
| 64 GiB | The key's | 40 min | 1.7 min | 1.97 |
| 64 GiB | From shortfalls | 40 min | 0.9 min | 1.97 |

At 24 GiB nothing changes: a waiting run counts at its whole estimate of
about 16 GiB until its curve matches, which fits only beside an idle
machine. No setting, arrival pattern or margin stopped a run, and
the highest memory each reached stayed the same with either margin. The
simulation holds one key's runs and memory outside Shoal that does not
grow, so it shows the rule's effect on overlap, not a machine's whole load.

`shoal queue` lists the commands, seed builds and CI jobs its machine runs,
above the waiting entries, each with what it holds, what it reserves beyond
that and how many earlier runs its prediction read. A command's run in `shoal log` names the least its prediction counted
it at.

### Replay

A replay runs recorded work through the queue's own ranking and admission
over a simulated clock, so a policy change shows as numbers over that work.
It lives in `shoal-agents` beside admission, which it calls, rather than in
`shoal-schedule`, which holds only the order: a second model of admission
would drift from the one the daemon runs.

The replay reads a copy of a machine's store. Each recorded wait becomes an
arrival at the time its entry joined the queue, with its kind, its priority
and the tier it had before it took rank from other work. A CI job, command or
seed build runs as the run of its key that started nearest its start: step by
step along that run's curve, for its duration. One whose run its record no
longer keeps is left out, and so is one whose run Shoal stopped, for
protection or for higher-ranked work, since the replay makes those stops
itself. An agent holds
the memory admission counted it at until its space's next agent stop or exit,
as the journal records them, or else until the replay ends.

A store keeps no waits from before the first wait it kept, such as those of
a release that recorded none, or those its retention dropped. There, each run
of a CI job, command or seed build stands in for its wait. It arrives as its
run started, at the estimate the run records, the default priority and the
`new` tier, since the store keeps neither its rank nor how long it waited.
Agents that started then are absent, since no record keeps their memory. The
replay says how many runs stood in, and how many agent starts the journal
holds from then. The window of a replay ends at the latest start of a wait or
a run.

The simulated machine has the memory below the warning threshold that the
replay is given, and the level past which memory is critical, since the store
records neither. It reads its memory as what the work it runs holds, plus how
far memory outside Shoal grew past its first origin in the replay, from each
later origin on. A run holds what its curve recorded at the point of its run
it has reached, and its peak where its curve kept no memory. An agent holds
what admission counted it at from its start until it ends. The origins that
ended before the first arrival start its margin, and the replay's own readings add to it as the
overload monitor's do. Admission predicts each build's end as the daemon
does, from the duration its estimate expects and how long it has run.
Recorded
estimates take the duration calibration expects, since a wait records none,
and work that calibration does not time takes its recorded run's length.
Each step of a few seconds, shorter than the
stagger, makes one admission pass. A displaced command pauses, as on Linux, while
swap on disk has room for it, and stops once its pause lasts too long. Idle
agents never sleep for higher-ranked work, since the store records no turns.
Work that ran when the recording began is absent.

A running CI job, command or seed build counts at what its forecast
[predicts](#prediction), as the daemon counts it, rather than at its estimate
until it ends. Its forecast matches the run's curve, read at how long it has
run, against the curves of its key's earlier runs: those that ended before the
first arrival, then the replay's own, each with the curve the replay read as it
ran. A run that CPU contention slows thus stretches against its neighbours, and
its key keeps the stretched curve, as on the machine. A run that its curve takes past what admission counts it at holds
the difference, which the report counts as an overrun. Admission reads what
each running command's and seed build's predicted rest leaves of its count in
each step ahead, as the daemon reads it.

The simulated machine runs under the `machine.load` the replay is given,
`balanced` unless set, with the overload levels that load sets. The load
decides how its work uses swap, as the next section says.

#### CPU

The simulated machine also has the cores the replay is given. Each CI job,
command and seed build loads them as its curve recorded, step by step
through its recorded run. A step its curve read no CPU for loads the curve's
mean. Each running agent loads them with the cores the replay is given for
an agent, a quarter of a core unless set. No record keeps an agent's CPU,
and the builds and tests an agent runs load the cores as commands of their
own.

While the running work demands more than the cores, every run with a curve
progresses at the same share of its recorded pace. Its duration thus comes
out of the replay. An agent still ends at its recorded stop, since its
turns and its user decide that. A run whose curve read no CPU loads no core
and runs for its recorded duration, and the report counts such runs. Memory
outside Shoal loads no core, since the store keeps no CPU reading of the
machine.

Admission reads the simulated CPU as it reads the real one under a
`dynamic` `machine.max_jobs`: the share of the cores the work used over the
CPU warning's window. A job beside running ones thus waits for a [busy
CPU](#busy-cpu). The replay leaves out the work that ran before its first
step, so the window reads the CPU idle there.

#### Estimates

A replay counts CI jobs, commands and seed builds at the estimates it is told
to:

- Recorded estimates are those the queue counted each wait at, which a stop
  leaves as they were.
- Calibrated estimates are those the daemon's
  [calibration](#expected-memory) gives as the work joins the queue. They read
  the runs that ended before the first arrival, then the replay's own: a run
  that ends counts whole, and a stopped one as a lower bound at the most it
  held before its stop.

Comparing the two shows whether calibration ends stops that repeat.

#### Swap and the OOM killer

Given the machine's RAM and swap on disk, the replay fills swap as the
kernel does: with what paused commands held, and with what the running work
and growth outside it hold past RAM. While they hold more than RAM, each
run with a curve keeps RAM's share of what they hold of its pace, as though
it read every page alike and waited on swap for the rest. The report counts
the GiB-hours the running work held past RAM. A displaced command pauses
only while free swap holds what it holds, and stops otherwise.

Swap serves the load as it does on the machine. Under all but `light`, free
swap holds the running work's pooled margins, so the RAM below the warning
threshold fills with what the work is predicted to use. Under `full`,
admission also plans work past the room by the [overrun
margin](protection.md#overruns) less what holds the margins, where the
running work's predicted rests free it within the margin's time.

Once swap is full too, the replay kills the CI job, command or seed build
holding the most after a step, since Shoal's scores put runs before agents.
The run waits again at once, to run from its start, and its key's runs keep
it as one the OOM killer hit. Without RAM and swap, as by default, pauses swap
without limit, swap holds no margins, the replay kills nothing, and
protection alone answers memory that runs out.

#### Protection

While what the running work holds passes the critical level, the replay
answers it as [protection](protection.md#overruns) does. It rides the
overrun out, stopping nothing, while the margin the machine's `load` sets
from free swap lasts: until swap fills by the margin's bytes past what it
held as the overrun began, the margin's time passes, or the running work is
no longer predicted to free what runs past the plan within the margin left.
Each run is predicted to end as admission predicts it. The replay follows the
overrun with the overload monitor's own code, which reads how far memory in
RAM runs past the plan, so what runs past RAM counts once, as swap. Once the
ride-out ends, it stays ended until memory falls back below the critical
level.

Past the ride-out, the replay stops or pauses one piece of work each step,
as [protection](protection.md#stop-order) chooses it: the newest review,
else the first entry of the stop order that frees memory. Of the commands
and seed builds of one band that follow one another in the order, the
overrun decision pauses or stops the one that frees enough and loses the
least while memory runs past the plan. A pause frees memory only where free
swap takes what the command holds. Without swap, nothing rides out. Every
running agent counts as working. A stopped CI job,
command, seed build or review waits again at once, for healthy readings and
its new estimate, though the forge offers a stopped job again only once its
run has finished. A stopped agent waits to be restored and then runs for the
time it had left.

#### Report

The report gives the waits overall, by tier and by kind, how long each
reason held waiting work, the runs that finished, the pauses and stops, and
the memory left free while work waited for memory. It counts protection's
stops of each key, and those that repeat: a stop of work that protection
stopped before at the same estimate, which its peak passes, so the earlier
stop taught its estimate nothing. `scripts/replay_queue.py` copies a store
and prints the recorded waits with the replay.

The report counts the runs that held more than admission counted them at,
with the byte-seconds they held beyond it, and the runs the OOM killer
killed.

For [bookings](#bookings), the report gives the waits of the work a pass
booked, and how long work waited behind a booked build, and of that how long
free memory had room for its estimate. It splits that time by what held the
work: a booking whose start is unknown, one that starts at the pass, one
that starts later, or for an agent, a build that waits for memory. A policy
that lets more work pass shows here as less time held, at the cost of any
longer waits of the booked work.

The report also gives, overall and by kind:

- the mean shares of the cores and of the memory the work may use that the
  work used, and with `--json` those of each minute;
- the time work waited while idle cores had room for the CPU it uses, a core
  for a run without a curve, and while free memory had room for its
  estimate;
- how long each reason held work while idle cores had room for it, and the
  share of the cores that stood idle while the waiting work could have used
  them;
- the time from each piece of work's arrival to its end, and the last end;
- how many times its recorded duration each run with a curve took to run,
  its waits and pauses left out.

Waits and times give their 50th and 90th percentiles and their maximum.

`scripts/replay_compare.py` measures a changed policy. It replays one copy of
a store with the default branch and with the checkout it runs in, and prints
each metric of the two side by side with the difference. It builds the
default branch from an export of its commit, in a target directory of its
own.

#### Scorecard

The scorecard picks the figures that say whether a policy serves the user. On
a `full` machine, Shoal should keep the whole machine busy, without starving
larger or higher-ranked work, and without losing work to stops, the OOM killer
or memory that runs out. So it gives:

- the mean share of the cores the work kept busy, the time work waited
  while idle cores had room for it, what held that work, and the share of
  the cores idle beside it;
- the time from each CI job's arrival to its end;
- the waits by kind and by tier, so work held back for other work shows;
- the commands stopped for higher-ranked work, protection's stops, the OOM
  kills and the runs that overran what admission counted them at;
- the GiB-hours the running work held past RAM, in swap.

A change that raises the busy share and shortens the waits and CI jobs
without raising the lost work serves the user better. Swap is a buffer, not
a loss: a run that spills into it runs on, slower, where a stop or a kill
would lose its work, and the slowdown already shows in the waits and CI
jobs.
`scripts/replay_queue.py` prints the scorecard after the report, and
`scripts/replay_compare.py` shows the two scorecards before the rest.

#### Against the recording

`scripts/replay_queue.py` also compares the replay with what the machine
recorded: the 50th and 90th percentile waits of each kind, and the mean
shares of the cores and memory the work used. It measures the recorded work
as the replay measures its own: each piece's wait from its arrival until its
first recorded start, each run from that start for its recorded duration along
its curve, and each agent at what admission counted it at, from its recorded
start until its recorded stop. It gives the mean
over the hours of each hour's difference between the two, so a replay that
matches the day's mean but not its shape shows.

#### Pooled work across machines

A replay of several machines places their pooled starts and CI jobs again,
through the hub's [bids](hub.md#bids) and its arbitration, so a placement
policy shows as numbers too. `scripts/replay_network.py` copies each
machine's store. It prints the pooled work's waits and runs under `balanced`
and under `balanced` with no seed delays, beside each machine's own work.

Each machine replays its own work as a replay of one machine does, from the
earliest wait of any machine, on the memory and cores the replay gives it and
the same [CPU](#cpu) estimate for each agent. Only the runs and memory
readings before that moment tell each machine's estimates and margin. Every CI job counts as
pooled, since a machine of a network reports its jobs to the pool. A start
counts as pooled where its wait records that its machine claimed it from the
pool. Pooled work arrives when its claimer queued it, since no store records
when it joined the pool.

The hub offers each pooled task to the machines that take it: those with its
repository, matched by name, and for a job those whose runner ran that
repository's jobs. Each machine's admission weighs the offer and bids where
it picks it, and the bid's claim holds room. After each step the hub
arbitrates the bids as its window does and grants the task, which the winner
then starts first. A pooled start takes the default mode, a heavy agent in a
new worktree. Each machine is `always_on` unless the replay names it
`intermittent`. No machine reports a speed or counts as a start's caller.

Each machine's seed follows the seed builds the replay runs there, as its
machine recorded them. The default branch moves when a machine's queue takes
a seed build of it, and requests within two minutes of a move are that move,
as another machine saw it. A seed is current once a build that started after
the latest move ends whole. No store records whether a seed build succeeded,
so a build that failed counts as one that made its seed current, and no seed
in the replay reports a failure. Its delay follows the rule of the [capacity
report](hub.md#capacity-reports), over the builds that ended before and
during the replay.

A CI job runs as long as its recorded run took, less the seed delay of the
machine that ran it as it started there, plus that of the machine the replay
grants it to. A job rebuilds what a seed behind leaves out, which is the
cost the bid window weighs. The job keeps its curve, and loads the cores of
the machine the replay grants it to, which slow it as they slow that
machine's own runs. Its curve ends where its recorded run's did, since the
seed changes only the rebuild at its start: a job that runs shorter skips
the curve's start, and one that runs longer begins with the curve's first
step for the time it adds. The hub's placement reads no CPU, so a machine's cores steer a job
away only through its admission, which bids for no job beside running ones
while its CPU is busy. A start's agent runs as long wherever it starts, so
its seed delay shows only in the report.

The report gives the pooled starts' and jobs' waits from arrival to start
under each policy, how long each job took from its start until it ran whole,
the jobs that never did, the seed delays of the machines they went to, and
how much pooled work each machine started.

#### What a replay cannot show

A replay's numbers hold only as far as its model of the machine does. Read a
result with these gaps in mind:

- Agents have no turns. The store keeps no record of when an agent works or
  idles, so every running agent counts as working and none sleeps for
  higher-ranked work. Each loads the cores with the share the replay is given
  and holds what admission counted it at, not what it used.
- Agents' own builds are invisible. A build an agent runs outside
  `shoal run` loads the real machine, and no record keeps it.
- Runs get no concurrency. Admission's jobserver grants and the control law
  play no part, so a run follows its recorded curve whatever jobs Shoal
  would have let it run. A policy that grants fewer jobs shows its effect on
  admission, not the run's longer and lighter curve.
- Contention slows runs by their CPU share and, past RAM, by RAM's share of
  what the work holds, which matched two builds swapping alone on one
  machine's SSD. Runs that swap together contend for the disk, which no
  measurement covered, and a slower disk slows them more. Memory bandwidth,
  disk and page cache slow nothing else, and a paused command leaves RAM at
  no cost.
- Memory never stalls. On the machine, stall past its stop level ends a
  ride-out and rules out pauses. The replay rides overruns out until swap
  fills or the margin's time passes, however hard the machine would thrash.
- Curves are coarse. A recorded curve keeps at most 720 steps, each its
  highest memory, so a long run's brief peaks last a whole step.
- Memory outside Shoal follows its recorded growth, whatever the replay runs
  beside it.
- Each machine replays alone, except in a replay of several machines, where
  the hub places pooled work again. A CI job arrives on the machine that ran
  it.
- A CI job's wait keeps neither its run nor its branch, so the report gives
  each job's time from arrival to end, not a run's time to green on the
  default branch or a PR.
- Work running when the recording began is absent, so the replay's first
  hours read emptier than the machine was.

## Pooled starts

Each machine sees one queue: its own entries, plus the starts and CI jobs in
the hub's [pool](hub.md#the-pool) it takes. The two stay separate stores, but one
`Scheduler` ranks them in one list, and one admission pass under the queue's
gate admits from it. A claim made beside the queue, from a snapshot of its
room, would disagree with what admission decides next: the start could wait
past a critical reading in the claimer's queue, and local work admitted
while it prepared could take the room it saw.

The machine keeps the hub's offer of the pooled tasks it takes in memory. It
reads it again every few seconds, and at once when the hub says its pool
changed, which wakes admission. The hub offers a machine nothing until a
report on its current link describes its capacity, so that first report
changes the pool too, as when a machine joins or reconnects.

Admission weighs a pooled start by its mode, as it does a launch of its own.
A start that names no mode takes the one its item's labels call for under
this machine's modes. The start carries the labels its caller's machine
read to place it, and the start here reads those too, not the forge's
current ones, so a label changed while the start waits changes neither its
weight nor its mode.
A light one, such as a light copy of a pooled workspace, waits for no heavy
slot, and its claim holds none. The claim records the weight it was bid
with, since the hub knows nothing of this machine's light modes. A start the
hub grants without a bid holds a slot until its launch, once queued, shows
the start light.

When a pass admits a pooled start, it records a claim that holds the start's
slot before it releases the gate, then the machine bids for the start at the
hub. The claim holds the slot through the bid, the recording of the space and
its preparation, until the agent starts there or a dependency blocks the
recorded launch. A lost bid, or one that never
reached the hub, drops the claim, which frees the slot and wakes admission. A
machine whose bid failed otherwise, or that restarts with a claim at its bid,
bids again, which tells it how the bid stands.

A bidding claim displaces nothing. In [the target set](#the-target-set) it
takes only memory that no running work holds, so it pauses and stops no
running work. It still keeps that memory from the entries after it, so local
work admitted while it bids cannot take its room. Only one machine wins the
start, and every machine that bids would otherwise make room for nothing. A
start no running work makes room for, even by displacement, waits unbid. A
start that fits only by displacing lower-ranked work waits for no free memory,
since that memory frees only once the start wins. A critical or missing
reading, low disk and the stagger still hold its bid back.

The bid says whether the machine starts the work in free room or only by
displacing running work, which
[the hub prefers to avoid](hub.md#bids). The claim's record keeps that, so a
bid made again says it too.

A won claim makes room. While it holds a slot, the claim
counts as a start the target set takes first, in the band of its space's
launch, so the next pass displaces the running work below it as for an entry
of its own. Until its space records that launch, the claim has no band: it
takes the room that is left and displaces nothing. The pass before the won
launch starts makes that room too, whatever passes ran while it prepared, and
the launch then starts in the slot its claim held. Once the launch waits among
the entries a pass may start, it takes its claim's place in the target set, so
the pass claims the start's memory once.

A pooled start with blockers ranks among the entries but is not admitted
until its blockers clear, as an entry of the machine's own is held back.
Admission judges them as it does its own entries' blockers. Its forge
items go into the machine's blocker poll, which keeps in memory those it
found cleared, since no record of the start here holds them to forget. It
keeps each for the starts that waited for it then, until the hub offers the
start no more and no claim of it waits to be recorded, so an item that
reopens still holds a start or launch that names it later.

Each clearance belongs to one revision of the start's blockers. Admission
and the claimer read only clearances for their offer's revision. Even if a
machine misses both the removal and the return of an issue, a late result
from the earlier poll cannot clear that issue again.

The queue lists the hub's recorded targets and reasons, as status and
progress do. A machine's own clearances affect only that machine's bid.
The hub does not remove targets based on one machine's observations.

A claim records the start's launch with the blockers that still hold it as
admission judges them: without the forge items found cleared for it, and
the spaces that finished, including those removed after completion.
The recorded launch keeps its slot and memory through setup alone. A dependency on the launch
or its space releases both. The daemon clears the immediate start on the
queue entry, including on restart, and keeps the assignment and blockers.
Once the dependency clears, the launch waits for normal admission.

A space handed over that waits in the pool ranks with the priority, own tier
and creation time it had on the machine it left, so work that was finishing
there does not go behind new work here. Once it wins, its claim takes the
band of the restores or the launch the import queues, as a won start's takes
its launch's, and admission makes that room before the agents start in the
slot its claim held.

A pooled start passes the machine's waiting work only by its rank. A pooled
start of a higher priority goes ahead of a pinned entry that waits, so the
heavy work waiting there gates no bid.

Admission weighs a pooled CI job as a job, under `machine.max_jobs`, the CPU
rule and the target set, which keep it apart from the agents' slots. Its
claim holds a job's room: it counts as one job under `machine.max_jobs` and
keeps the job's expected memory, from its bid until the job's entry leaves
the queue here. It never holds a heavy agent's slot, and it displaces
nothing until it wins. A won job waits among the entries in its room: the
next pass takes it first, past the job limits its claim counted it under,
and displaces the running work below its band to make room for it, so it
does not wait its turn again.

A pooled CI job that protection stopped on another machine carries the lower
bound that stop set, as
[A stopped job's lower bound](hub.md#a-stopped-jobs-lower-bound) says.
Admission counts it at its estimate with the bound as its key's latest run,
so the machine bids for the job only where that raised estimate fits.

## The spec

`crates/shoal-agents/specs/queue.qnt` models the launches of a few spaces on
one machine in Quint, as [The spec](states.md#the-spec) says of specs. It
models each step that waits on another process as an action of its own:
admission, the worker's spawn, its hold, its place, the agent's registration
and the worker's failure, with daemon restarts between any two. Its
invariants are these:

- Admission fills no more heavy slots than `max_heavy_agents`, and only `--now`
  starts past it.
- At most one agent takes each launch over.
- A cancelled launch never starts an agent, and no agent runs in a space
  `shoal stop` stopped until `shoal resume`.
- No launch starts while it has a blocker.
- A worker ends or takes over only the start it serves.

The order among the entries admission may start is the policy's, a pure
function over the snapshot that keeps its property tests, so the spec leaves
it open. It leaves out restores, one-shot runs and CI jobs.
