# Overload protection

This file covers how the daemon protects the machine's memory and disk, and
how it shares the CPU: which resources stop work, the signals it reads, the
warnings it sends, the order it stops work in and the share each of its tiers
gets.
[Overload protection and stops](../reference/load.md) says what each threshold
and stop does, and the
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#overload)
gives each option.

## Hard and soft resources

A hard resource fails work or freezes the machine when it runs out. Shoal
admits work against it and takes it back from running work. A soft resource
only slows work down when it is busy. Running work shares it by weight and
priority, and Shoal never pauses or stops work for it. A busy soft resource may
only hold back a start.

| Resource | Kind | Before a start | Running work |
|---|---|---|---|
| Memory | hard | [Admission](queue.md#dynamic-admission) reserves it and waits for it | Paused or stopped |
| Disk space | hard | Admission waits for it | Cleaned up after, or stopped |
| GPU memory | hard | Shoal reads none | Shoal reads none |
| CPU time | soft | A CI job beside running ones waits for a [busy CPU](queue.md#busy-cpu) | Shared by [weight and nice level](#tiers) |
| Disk I/O | soft | Nothing waits | Shared by [weight and I/O priority](#tiers) |
| GPU compute | soft | Nothing waits | Never paused or stopped |

Stopping work for a soft resource loses the work for nothing the machine
needs: the rest runs no faster than the stopped work would have let it.

## Signals

Protection is configured for the whole machine. Memory and disk protection are
on by default. CPU warnings are opt-in.

One `load` setting sets the default memory thresholds and CPU warning level.
It says how responsive the machine stays to its user:

- `light` is for a work machine the user sits at, such as a work laptop.
- `balanced` is for a machine shared with other work, such as a hosted
  website.
- `full` is for a machine dedicated to Shoal. Its responsiveness does not
  matter, but its throughput does.

Swap is a buffer for running work, never room to plan new work into. A
[paused command](queue.md#paused-commands)'s memory waits in swap under every
level. Running work rides an [overrun](#overruns) out in swap as far as the
machine's margin goes, which follows `load`: none under `light`, a
misprediction now and then under `balanced`, and up to the free swap under
`full`.

A user thus chooses by purpose, without tuning each percentage. An explicit
threshold overrides it.

What a higher level gives Shoal is memory and CPU, never laxer stall. A
thrashing machine finishes less work, so `full` stops admitting where
throughput starts to fall.

### CPU

CPU readings only warn agents, and stop nothing. A warning waits for busy time
that lasts, since a short peak tells an agent nothing.

The warning's busy time leaves out niced time. Work at low priority, such as the agents'
[work](#tiers) or the user's own niced work, takes only the cores nothing else
wants.

### Memory

On Linux, memory protection acts on stall time, not only on available memory.
With swap, the kernel keeps `MemAvailable` just short of any threshold while
swap fills and the machine thrashes. A threshold on it thus triggers with the
OOM kill, if at all.

Pressure stall information is the main signal. RAM in use is the backstop. It
catches an allocation too fast to stall first, and it serves kernels without
stall information.

Swap is no room for new work. Work planned into swap runs only by evicting its
own working set, and a larger swap file would admit more of it. Memory in use,
and the room admission reads from it, are therefore RAM's alone, whatever swap
the machine has.

On macOS, memory in use is what Activity Monitor counts as used: app
memory, wired memory and the pages the compressor occupies. File-backed and
purgeable pages count available, as `MemAvailable` counts the page cache.
macOS's own free percentage, which `memory_pressure` prints, counts every
page in RAM that macOS could compress as available, a running build's
included. Admission books what a build has yet to use on top of the
machine's reading, so on that percentage a growing build would read as
leaving room for more work. A page the compressor takes counts at its
compressed size, so compression frees room as it happens.

No level reads swap. Swap in use counts idle pages parked there, such as a
browser's, as much as a machine running out of memory, so a level on it would
stop work on a machine that is fine. While memory is pressed, the daemon logs
swap in use, disk and zram together, and the rate of pages swapped in beside
stall, so a level can be set from them.

The warning and the stop read full stall, the time every task waited for
memory, since that time is throughput lost. Some stall, the time any task
waited, rises with ordinary reclaim and says less about lost work. Recovery
reads some stall over a minute, so memory reads safe only once even partial
stall has settled.

Either signal counts. Memory is critical when either signal is, and safe only
when both are.

### Windows and late samples

Stall stops work only once it has held for its window, so one burst stops
nothing. Only a reading below the stop level ends that window, never a late
sample. The kernel's ten-second average stays valid however late Shoal reads
it, and a thrashing machine is where samples come late.

A late sample does end the windows of CPU use and of health. CPU use is a
difference between two samples, and a daemon starved of time is not healthy.

## The monitor

The monitor samples the machine and decides on an OS thread of its own, which
reads no store. On a thrashing machine the async runtime is starved too, and a
decision that waited on store reads came too late. The monitor hands each stop
and warning to the runtime without waiting on it.

The monitor hands over one stop at a time. Once a stop has stopped something,
the monitor waits out the cooldown and starts its windows again.

A stop that waited for the runtime acts on the pressure the latest sample
found. It stops nothing once a sample found no pressure, or once a reload
changed protection since that sample.

While memory is under pressure, the monitor logs the readings it decides on,
at a limited rate. The daemon log then traces how an incident built up.

Each stop carries the reading that passed its stop level, with whose memory it
read, its value and the level it passed, and the stopped agent's or command's
entry in its space's log records it. A stop can then be checked afterwards
against the threshold it acted on, without the daemon log.

## Overruns

An overrun is memory in use past its stop level: running work grew past what
admission planned for, which is memory below the warning level. Stopping work
there in the stop order, whatever each run has left, would run a build seconds
from its end again from what its build tool did not keep. So protection
answers an overrun with whatever loses the least work: it rides the overrun
out, pauses a run or stops one.

### The margin

How long a machine can run over depends on its swap. Without swap, the OOM
killer or the work slice's `MemoryMax` kills something. Zram holds its pages
in RAM, so it holds no overrun. Swap on disk slows work down without failing
it. Each machine therefore has a margin: how far memory may run past the plan,
and for how long, before the overrun hurts.

The margin follows `load`. `light` has none, since the user sits at the
machine. `balanced` has half the swap on disk free as the overrun begins, for
two minutes: a misprediction now and then. `full` has all of it, for ten
minutes. A machine without swap on disk has none, whatever its zram.
`overrun_gib` and `overrun_minutes` override either part.

macOS compresses memory and adds swap as it needs, so its margin would be the
swap it reports free while its pressure stays below warning. Protection there
stops work only at critical pressure, so no overrun it answers has a margin.

### Riding out

Protection rides an overrun out where the running work is predicted to free
what it runs past the plan within the margin's amount and time: the commands',
seed builds' and CI jobs' predicted ends free enough, or a build still gives
back jobserver tokens beyond its grant, which frees memory as its jobs end and
loses no work. Admission holds every start meanwhile, since memory in use past
its stop level reads as critical.

A ride-out ends, and does not start again until memory falls back below its
stop level, once:

- full stall passes its stop level, held or not,
- swap fills by the margin's amount past what it held as the overrun began,
- the margin's time passes, or
- the running work is no longer predicted to free enough within the margin
  left.

The margin counts only the swap the overrun filled. Pages already in swap,
such as an idle browser's, never count against it, and a small swap gives a
small margin. Stall stays the hard limit on every machine: its stop stops work
whatever margin is left.

A config reload recomputes the margin of the overrun underway from the swap
free as it began, and keeps whichever of the old and new amount and time is
smaller. Turning the margin off ends the ride-out at the next sample, and no
reload lengthens one.

### Pause or stop

Once an overrun no longer rides out, protection walks the [stop
order](#stop-order) as before. Where it reaches commands and seed builds of
one band, which follow one another in the order, one pure decision,
`shoal-schedule`'s `overrun`, picks which of them to pause or stop, and how.
It takes the choice that frees what memory runs past the plan and loses the
least work, or else the one that frees the most:

- A stop loses the run's own time, less the share of it its build tool keeps.
  That share is what whole runs of its key after a stop no longer take, by
  their median against that of its other whole runs, once each has three.
  Until then it is none.
- A pause loses the time the run waits until the others' predicted ends free
  room for it again. A pause that would outlast its [pause
  limit](queue.md#which-commands-pause) stops there, losing that wait and its
  stop.

A run whose key's paused runs fail more often than chance explains never
pauses, as [Which commands pause](queue.md#which-commands-pause) says, so the
decision only stops it or rides the overrun out.

A run predicted to end within the margin left is neither paused nor stopped:
it frees its memory before the overrun hurts. Without a margin, as under
stall, or once memory runs past the margin's amount, no run is spared.

A pause frees memory only for memory in use, where swap on disk takes what
the run holds in RAM, as [Paused commands](queue.md#paused-commands) says.
Under stall the disk a pause writes to thrashes already, so while full stall
passes its stop level, protection only stops, whatever memory in use reads.
Where memory in use is not past the plan, the stop order decides alone.

A run's end, stop or pause frees only what it holds in RAM, less its active
page cache, which outlasts it. A CI job a bid only reserves room for frees
nothing, and neither does one whose swap and page cache cannot be read, as
outside a scope. A build sheds only tokens beyond the jobs it started with.

The monitor's thread reads no store. It reads the commands and seed builds
from the queue's memory, and the CI jobs' predicted ends and whether a build
sheds tokens from what the latest admission pass found, as values. Once two
dispatcher sweeps, 30 seconds, pass without a new admission pass, as when
nothing waits, it counts none of what that pass found.

### Records

Each overrun leaves a record of a week: how far memory ran past the plan, the
margin, how far swap filled, the highest full stall, and how its ride-out
ended. A later change can learn the margin from how stall responded. The
daemon log names each overrun as it ends.

## Stop order

Protection stops work in one stop order, the reverse of the queue's rank. The
work the queue would start last thus gives way first, and one rank decides both
what starts and what stops. `shoal-schedule` computes the order beside the
queue order from the same snapshot.

The order holds four kinds of work:

- `shoal run` commands and seed builds. Each waits for admission again and
  runs again, so a stopped build redoes only what its build tool had not
  finished, and its caller sees a slow command rather than a failure. The
  stop raises its estimate, so it runs again only where more memory fits.
- Demos, which Shoal restarts.
- Connected tracked agents. A stop goes through the agent's execution wrapper
  and keeps its work and leases.
- CI jobs, which come last, newest first. A job runs only while the work that
  waits on it does, so it is the work closest to its end, and a stopped job
  starts over. Protection stops one only once no other work that holds memory
  is left, which means the job overran its estimate.

The daemon, places and workers are never in the order. A one-shot run, such as
the gate's, stops before anything in it, as [the gate](gate.md) says.

### Rank

A command, demo or agent takes the rank the queue gives its space's agent. A
running seed build ranks above every space. Only a higher
priority or tier ranks work above other work, so the rest of the queue's order
decides only within one priority and tier.

Within one priority and tier, the cheapest stop goes first:

1. an idle agent, which loses no turn,
2. a paused command, whose memory is mostly in swap already,
3. a command, newest first, or as the [overrun](#pause-or-stop) decision picks,
4. a demo, newest first,
5. a working agent.

### Agents

An agent comes only after every running agent below it in the space tree,
light ones included. A coordinator thus never stops while its children work.

Among the agents of one priority, tier and loss free to go, each rule decides
only where the ones before it tie:

- A heavy agent goes before a light one.
- The agent the user interacted with longest ago, or never, goes first. The
  user is likely working with the agent they touched last.
- The agent that holds the most memory goes first, so a runaway process stops
  before an innocent agent. An agent counts the memory of the running agents
  below it, which stop with it. An agent without a reading goes after those
  with one.
- The agent whose space the queue would start last goes first.
- Within a space, the agent idle longest goes first, or else the newest
  working one.

An agent's memory is its own at its space's latest [usage](#work-usage)
sample, without its space's commands, which the order stops on their own.

The order reads the user's [interaction](agent-lifecycle.md#interaction), never
whether a terminal shows the agent. A host such as Herdr may count every agent
as shown, and a user who attaches may walk away.

### Idle and working

An idle agent counts as working while its work may start its next turn. That
holds while a subagent runs, as its hooks report, or while a process of the
agent runs outside its process group.
[Subagents](../reference/agents.md#subagents) says how long a subagent whose
stop is lost counts. The agent's hook that waits for the next update runs
outside its process group too, marked so that it does not count. So does a
`shoal run` client that follows a run a runner holds, with the shells that
wait on it: the run's end restores the agent with its result, as
[queue.md](queue.md#who-owns-a-command) says.

An agent without turn reports counts as working.

### What each stop must free

Each consumer of the order takes the first entry that frees what it needs:

- Load protection takes the first entry that holds memory worth freeing. It
  never stops a light agent for its own sake, nor a command or a space whose
  processes use negligible memory. Under memory pressure it stops an asleep
  agent's running lease before any agent or CI job.
- Disk protection takes every agent.
- [Making room](agent-lifecycle.md#making-room) takes an idle agent with a
  slot and no running agent below it. Putting an idle agent to sleep must
  never stop working ones.

Stopping an agent stops every running agent below it first.

## Stopping an agent

The wrapper ends the agent's process group. Once the wrapper reports the stop,
the daemon stops the agent's processes outside that group, such as background
shell commands, that it verifies by their identity. Automatic and manual
restores both need the execution proven stopped.

When that proof fails, the waiting wrapper stays connected. It restores the
agent once the proof holds, instead of leaving an execution nobody knows.

## Stopped CI jobs

The runner [retries a stopped job](runner.md#cut-off-jobs-rerun) regardless
of this machine's readings. The forge offers the job to every runner.
Each runner's queue admits the retry like any other job.

## OOM scores

On Linux, the kernel's OOM killer follows the stop order. The kernel picks its
victim by `oom_score_adj`. Left alone, that put the daemon's service at 200,
above agents' builds at 100, so the kernel killed a small `shoal` process
before a large `rustc`.

The daemon therefore maps the entries of the order onto scores from 900 down
to 800. It lowers its own score to the floor its service manager allows
without privilege. That floor differs between machines, so the service unit
cannot state it.

The band is narrow because the kernel adds a thousandth of RAM and swap to a
process's score per point. With a wide band, a 2 MB process at the top
outranks a 25 GB one near the floor, so each OOM kill frees almost nothing
while the machine thrashes. Within the band, the order decides only
between processes whose sizes differ by less than a tenth of RAM and swap;
beyond that, the kernel takes the larger. The band stays high, so Shoal's work
goes before the user's own programs at the floor.

Shoal's Git processes, including the daemon's checkpoints, fetches and
merges, move to the last score as they start, rather than stay at the
daemon's floor. A Git command over a large worktree can hold most of RAM, and
at the floor it would rank below every entry of the order. The process that
starts Git sets the score, since a hook in the child would make every spawn
fork the daemon instead of using `posix_spawn`.

A command's processes are those of its execution and every process below its
child, so a `shoal run` inside it takes its place too. A seed build's are those
of its running step's process group.

Terminal servers, such as `zellij` and `zmx`, among an execution's processes
keep the floor, as wrappers do. Killing one frees almost nothing and ends the
sessions it serves. A CI job's scope and a seed build's step take their
entry's score whole.

The kernel kills a CI job's scope whole. A job that loses a process fails
anyway, so killing all of it frees all its memory.

## Tiers

Under load, Shoal must stay responsive. CPU and disk time go to three tiers,
in this order:

1. The daemon, with the workers, places and wrappers it starts. Every command
   and hook waits on it. Shoal's merges and pushes also run in this tier, where
   they were started.
2. The agents, local reviewers and the gate. An agent waits on the gate.
3. The agents' work includes `shoal run` commands, CI jobs, demos, setup and
   any other command a wrapper starts. On Linux it also includes
   [repository hooks](execution.md#repository-hooks).

The daemon decides each execution's tier, and the execution's plan carries it
to the wrapper.

### Slices and weights

On Linux, the tiers run in nested slices. A weight orders a control group only
against its siblings, so each level of the tree gets a pair:

```
shoal.slice
├── shoal.service              CPUWeight=1000 IOWeight=1000  (daemon)
└── shoal-work.slice           memory cap
    ├── shoal-work-agent.slice CPUWeight=1000 IOWeight=1000  (agents)
    └── shoal-work-task.slice  CPUWeight=100  IOWeight=100   (work)
```

The unit sets the service's slice and weights. The scopes the daemon starts in
its own slice, for places and workers, sit beside it at the same weights, which
a scope does not inherit from the service. The daemon sets the
sub-slices' weights at runtime, as it sets the [memory limit](#memory-limit),
and corrects them each minute. The memory cap stays on `shoal-work.slice`, so
it covers agents and their work alike.

The tiers take weights, never `CPUWeight=idle`. Idle scheduling can starve a
build that holds a lock an agent waits on.

`IOWeight` takes effect only where the user's service manager has the `io`
controller. systemd does not delegate it by default, and only root can.

### Nice values and I/O priority

On every platform, the wrapper starts each command at its tier's priority,
which the command's children inherit:

| Tier | Nice | I/O |
|---|---|---|
| daemon | 0 | default |
| agent | 0 | default |
| work | 10 | Linux: best-effort level 7; macOS: `IOPOL_THROTTLE` |

A command never starts below the nice value its wrapper already has.

Agents keep nice 0, level with the daemon. The daemon cannot go below 0
without privileges. [CPU](#cpu) warnings leave niced time out, so niced
agents would drop out of the reading that warns them.

On Linux with scopes, the weights order all three tiers, and nice orders
processes only inside one control group. On macOS, and on Linux where no scope
starts, nice and the I/O policy alone give the order: the work goes below the
daemon and the agents, which rank level.

Linux's I/O priority holds only under the BFQ scheduler. On `none`, the default
for most NVMe drives, disk order holds only where `io` is delegated.

### What stays in the agent tier

Agent tools start their hooks as children in the agent tier. Raising their
priority would take a `systemd-run` per hook, a D-Bus round trip on every
tool call. The daemon handles hook requests in its own tier.

A build an agent runs directly in a tool call, without `shoal run`, is a child
of the agent and stays in the agent's tier. Shoal cannot tell it from the
agent's own processes, so agents are told to run builds through `shoal run`.

## Memory limit

`memory_limit` caps Shoal's work, not the machine. On Linux the kernel enforces
it on `shoal-work.slice`, where [Execution](execution.md#work-commands) puts the
work:

- `MemoryHigh` sits at the limit. Work above it is throttled, reclaimed and
  swapped out before anything dies.
- `MemoryMax` sits a twentieth above it, as the last resort. Its kills stay
  inside the slice, so the desktop and the daemon keep their memory whatever
  the work does.

The daemon sets both at runtime rather than in a unit file. The cap thus
follows `shoal config reload`, and nothing of it outlives the boot.

The daemon also checks the slice's cap every minute and corrects one that
differs from the limit. A cap another Shoal left, or one a failed call never
replaced, thus lasts at most a minute.

### The default limit

On Linux a machine is protected only under a limit. `load` therefore sets one
where the config leaves it out. The limit is a share of RAM that leaves room
for zram, whose compressed pages RAM holds outside the slice. `"none"` is the
only way to run without a limit.

macOS has no default limit. Its kernel enforces none, and protection already
reads its own memory pressure, so a default would only make admission count
less memory. A development build has none either, since it leaves the slice to
the installed Shoal.

### Protection under a limit

Protection and admission count the limit as the machine's memory, and read the
slice's own stall. Shoal thus warns and stops work before the kernel throttles
it.

Where the slice's `MemoryHigh` sits below the limit, as one another Shoal set
before the daemon corrects it, they count that cap as the machine's memory
instead. The kernel throttles the work from there, so the work's own reading
names the stall it causes.

The slice's memory is the working set of its live work: what its processes
hold, what they swapped out and the active page cache its live scopes hold.
The kernel's `MemoryHigh` counts all page cache, so leaving all of it out
would let work fill the slice far past the limit before Shoal read it as full.

The active cache of live scopes counts because their work keeps re-reading
it, such as the rlibs a build links. Reclaiming it stalls the work, and the
kernel reclaims it only under throttling. Inactive cache frees cheaply, so it
stays out, or a slice would read as full of files nobody reads again.

The active cache that ended scopes left stays out too. When a scope ends, the
kernel charges its pages to the slice above it, where they stay active until
the kernel deactivates them, long after anything reads them. Counting them
would hold admission and stop work while RAM sits free. The slice's active
cache less the sum over its live scopes is that cache. A new build may re-read
pages an ended one left, such as rlibs, which stay charged to the slice. When
it does, the kernel reclaims them only under `MemoryHigh`, and the slice's own
stall rises, which holds admission and stops work as any stall does.

Swap that ended scopes left stays out for the same reason. The kernel keeps
charging a tmpfs file's pages to the slice after the scope that wrote it ends,
until the file is deleted, and under pressure moves those pages to swap.
Counting them would let files nobody reads, such as a stopped sandbox
daemon's store reserve on a tmpfs `/tmp`, hold admission while RAM sits free.
The slice's swap less the sum over its live scopes is that swap. Whoever
reads such a page again brings it back into RAM, where the slice's memory
counts it.

macOS has no such control. There the limit holds only through protection and
admission, on the usage Shoal samples.

## Work usage

The daemon samples what each workspace's processes use, found by the workspace
identity in their environment. The user can then see which workspace loads the
machine. Admission learns a settled agent's memory from these samples. Load
protection reads them to pass over a space that frees too little, to stop the
heaviest agent first and to warn the heaviest spaces.

The samples count apart what a space's commands, such as its `shoal run`
commands and demos, and what they started hold. Admission thus learns a
settled agent's memory outside them. A tool call over which the agent's own
memory rose by a build's worth tells it to build through `shoal run`.

A workspace's containers count in its usage. The daemon reads them from the
container runtime's stats, by the project name Shoal gave them. A settled
agent's memory thus includes the services its work started. A CI job's
containers count in its workspace's usage, found by the
[labels](runner.md#shoal-finds-a-jobs-containers-by-their-labels) Shoal gave
them on the API the job started them on. A sample in which a running job's
API does not answer counts as incomplete, as one whose runtime fails does.
The containers of an ended job whose removal failed still count while their
API answers, since they may still run. An ended job's API that does not
answer is left out, since nothing could read what it runs.

The daemon reads the stats through the Docker Engine API, which Docker and
Podman both serve on a Unix socket. A sample thus starts no process. It finds
the socket as the runtime's CLI finds its host, from the environment the
daemon inherited and Docker's contexts. It computes CPU and memory as
`docker stats` does. Where the CLI talks to a host that no local socket
serves, such as one over SSH, or the socket does not answer, the daemon runs
the runtime's `ps` and `stats` instead.

A container's memory counts what it swapped out at full size, as a job's
peak does. The stats say so on cgroup v1 with swap accounting on. On cgroup
v2 they leave it out, so the daemon reads `memory.swap.current` from the
container's cgroup on the host, which it finds through the container's
process. A runtime in a VM, such as Docker Desktop, runs its containers out
of the host's reach, and their swap does not count. Neither does that of the
containers the runtime's commands read.

Work that leaves the workspace's environment, such as work handed to a shared
server, counts only for the machine.

## Kills and peaks

The wrapper, not the daemon, reads its command's scope, since the wrapper learns
of the command's end first.

The wrapper polls the scope rather than watching it. A scope the kernel kills
whole is gone in moments, however it is watched. A SIGKILL that comes with a
kill the slice counted since the last read therefore names the kill.

A scope's peak is its highest working set, as the slice's memory counts it.
`memory.peak` counts the inactive cache a build reads too, and would make every
job look as large as the files it touched. A peak read from a process tree,
without a scope, counts no page cache, since cache belongs to no process.

## Warnings

Warnings come before stops. Below each enabled protection's stop threshold,
the daemon queues an alert for the agents that protection may stop. They thus
know of the load before anything stops. A CPU warning comes before no stop,
since nothing stops for CPU, and tells the agent why its work runs slower.

A memory warning goes to the spaces whose agent protection could stop, as
[What each stop must free](#what-each-stop-must-free) says, and whose memory is
at least the average of those spaces. A space's memory is its own reading, as
the [stop order](#agents) takes it, without the agents below it. An agent that
uses little thus reads no warning about load it does not cause. When none of
those spaces has a reading, every space with a running agent is warned. CPU
and disk warnings go to every space with a running agent: a busy CPU slows
every agent's work, and disk protection stops every agent.

A memory or CPU warning is a heads-up that asks for no action, so agents keep
to their work. It never wakes an idle agent: it gives the agent nothing to do,
and a woken turn costs tokens. It waits for the agent's next update or turn.

A disk warning wakes the agent of a space with write access to the worktree it
works in to run `shoal cleanup outputs "$SHOAL_SPACE"` once its builds finish. Naming the
workspace limits cleanup to its own worktree. [Resetting outputs](repositories.md#resetting-outputs)
preserves sharing with the seed on the next build.

The disk warning of any other space, without the remedy, waits for its agent's
next turn. A reviewer only reads its worktree, so it builds nothing there. A
chat has no worktree to clean, even when it writes a worktree it holds.

A warning repeats per signal and space only after an interval. Warnings never
stop, clean up or notify.

Shoal does not check the warning thresholds of memory in use and disk against
stop thresholds. Lowering a stop threshold thus never invalidates
their configuration.

## Disk protection

Disk protection reads the space available on each filesystem that holds
workspaces or daemon state. A failed reading authorizes nothing on its
filesystem and blocks recovery. The readings of other filesystems still
protect them.

### Disk cleanup

Below `reset_free_gib` (48 GiB by default), disk protection
[resets build outputs](repositories.md#resetting-outputs) on that filesystem.
The defaults give resets a 16 GiB head start before the 32 GiB warning wakes
agents. The warning leaves agents 30 GiB to finish their builds and clean up
before the 2 GiB stop. A sudden drop can cross several thresholds in one pass,
and the stop then follows at once when cleanup frees too little.

Before planning resets, the monitor retries deletion of leftover reset
staging on that filesystem, even when no workspace qualifies. Then it deletes
the seeds' [kept snapshots](repositories.md#kept-snapshots) there, which only
branches based on older commits start from. A seed whose snapshots a new
worktree clones at that moment keeps them until the next pass. It reads free
space after each attempt because a failed deletion can still free some space.
If space remains low, the monitor takes the largest estimated gain first and
reads free space again after each reset. A failed reset leaves the next
candidate eligible.

The monitor keeps each estimate across passes to avoid walking the output
trees every 30 seconds. It checks the change log for executions and resets,
including commands that ended between passes. A different worktree, seed
or starting checkpoint also needs a new measurement. Refreshing a copy
replaces its ignored files and records a new starting checkpoint even when
it skips setup. Eligibility checks still run on every pass.

Below `cleanup_free_gib`, disk protection frees space in the order
[Disk cleanup](../reference/load.md#disk-cleanup) gives. It removes idle
cleanup candidates without waiting out their idle delay, through the same
removal path and repository settings as idle cleanup.

### Disk stops

The monitor checks daemon state before listing workspaces. Below the stop
threshold it holds queue admission and signals running seed builds and
one-shot agents before warnings or cleanup. A later complete sample at or
above the cleanup threshold releases the hold. The daemon watches state space
and full-store errors independently of the cleanup pass. Connected wrappers
receive a stop through an in-memory channel and consult the current record
snapshot without joining the SQLite queue. A wrapper waiting to restore
an agent ignores this signal. The runner requests reruns for interrupted
local CI jobs.

When a stopped `shoal run` exits, the next pass can reset its outputs. Agents
restore once space reaches the cleanup threshold, so restores cannot
fill the disk again at once. Other commands stay stopped until the user runs
them again.

The daemon preallocates 512 MiB beside the database in `state.db.reserve`.
If the filesystem lacks preallocation or allocates too few blocks after
a sync, the daemon writes random bytes to resist compression. It verifies
that the synced file still has a link and enough allocated blocks, then
samples free space again before reopening admission.

ZFS can count a synced file's blocks seconds later. When the written
reserve still shows too few blocks, the daemon keeps the file and remembers
its device and inode. Admission stays closed while later monitor passes
check the same file again without writing. If the file reaches its full
allocation, admission reopens once free space allows. If five minutes pass,
the daemon releases the file and writes a new one on the next pass. A file
it did not write, such as a sparse file or one left by an earlier daemon,
is replaced at once.
Before opening the store it checks the allocation and releases it if the
state filesystem is critical. A critical reading during operation releases
the reserve before recording stops. The monitor replaces a missing or
partial reserve only when the state filesystem can spare the allocation
and keep more than the cleanup threshold free.

### Live disk reports

The daemon keeps the current disk problem in memory. The local queue and
daemon status show the path, machine, available bytes when known and the
cleanup threshold. The inbox puts this report before decisions regardless
of how many alerts the user has yet to read. If cleanup leaves too little
space, the inbox leads with the amount to free. Shoal rounds this amount
up so the displayed action covers the shortfall. Queue and status JSON
keep exact byte counts.

The monitor retries a failed alert write. After an incident, the monitor
requires a successful recovery notification and checks for a newer stop
before it clears the emergency hold. Agent restore still applies its
sustained recovery and manual resume rules.
