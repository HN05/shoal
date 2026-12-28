# Agent queue

Use `shoal queue --print` to find out why work is waiting. Each machine
decides what fits locally. A high rank gives work first consideration.
It can still wait for setup, dependencies, healthy readings or capacity.

## List the queue

`shoal queue` offers an interactive picker on a terminal. The listing groups
entries by state and orders each group by rank. Positions are local to each
machine. Use `--repo` to narrow by repository or `--machine m2` to see one
machine without the hub pool.

| What you see | What to check |
| --- | --- |
| Running | Check how much memory each admitted build holds and reserves. |
| Starting | The agent has a place reserved while it registers. |
| Next | This work is eligible for the next admission pass. |
| Held | Check the machine reading above the entries, then the entry's own wait. |
| Blocked | Check [dependencies](#blockers) and [preparation](#preparations-that-wait). |
| Failed | Fix the reported error and [retry the launch](#failed-starts). |

A running row says `no process` while Shoal has no process group or runner
execution recorded for the build (`has_process: false` in JSON). This can
happen during startup or between seed steps. Zero memory use alone tells
you nothing about whether a process has started.

With `--json`, look at `rank` for inherited priority and tier, and `wait`
for the limiting resource. A machine-wide hold gives the reading and
reopening threshold. For memory, compare `needed` with `left` after
higher-ranked claims. A booking time can be unknown while a running build
has no duration estimate.

### Pool bids

**Pool bids** lists the work from the [hub's pool](network.md#placement) that
this machine offered to take and reserves room for until the hub decides. Each
row gives the space, the CI job or agent launch, the machine and what it
reserves: a job slot with its memory, or an agent slot. Work that is held can
wait for this room.

A bid leaves the list when it loses, wins or reaches three seconds without an
answer. A won job or launch then appears as work of the machine. The list
needs no answer from the hub. Use `--machine m2` for another machine's bids.
`--json` lists them in `bids`, each with its `reserves`.

## Start or cancel an entry

Use the entry ID or its space selector. A space selects its agent first,
otherwise its only entry. This includes a sleeping agent whose restore
the listing hides.

For a specific command, pick its row in `shoal queue` or copy the full
`entry.id` from `shoal queue --json`. A listing filter applies only to that
listing. Start and cancel look across machines. If the command leaves the
queue or retries with a new ID, list again before acting.

```sh
shoal queue start s3
shoal queue start --attach s3
shoal queue cancel s3
```

These are alternatives. Starting now bypasses admission limits and can
increase memory pressure. It cannot clear dependencies, skip preparation
or restore over surviving processes. A launch whose workspace is still being
set up starts as soon as that ends, and its worktree stops waiting for a
[seed build](setup.md#new-workspaces). While that setup does not run, as after
it failed, the start is refused with what runs it. Use `--attach` on a
terminal for a launch or restore. For pooled work use `--machine` to choose an
eligible machine or let the hub choose. Pooled starts cannot attach this way.

A launch or CI job can move between a machine's queue and the hub's pool
while the start is on its way, as when a machine gives a job back. The start
then follows it to where it waits now, up to three times, when the place
it tried refuses it as absent. Work that left every queue is refused by its
selector with where it last waited, and work that kept moving with where it
waits now.

Cancel a waiting or failed launch to remove its entry. Cancelling a
restore leaves the agent stopped for `shoal resume`. A cancelled command
exits. Stopping or removing a space cancels the commands waiting there, and
a command that asks to run once its space's removal began is cancelled at
once. A seed build can return on the next check. Once a machine claims a
pooled launch, manage its space there.

Scoped callers can act on work below them and their own queued commands.
Starting now also requires [skip_queue](modes.md#permitted-actions).

## Launch a new workspace

`shoal start` records the workspace and queues its agent. Preparation
normally runs before agent admission. Use `--wait` to wait for preparation.
Commands that need the worktree must wait until it exists.

### Preparations that wait

A blocked launch can remain `preparing` without a worktree. Shoal resolves
`--base` when it creates the worktree. A missing base branch on a space,
an unfinished copy source, low disk or a failed disk reading can also
delay creation. In these cases `--wait` returns without waiting for the hold
to clear. Stopping preparation keeps the workspace. Use `shoal setup s3`
once the hold clears.

### Failed starts

For `preparation_failed`, retry with [shoal setup](setup.md#failed-setup).
A worktree retry uses the original source and checkpoints earlier files
before overwriting them. Inspect any partial Git worktree the retry refuses.

A launch failure or registration timeout frees the slot. Check `shoal inbox`
or the failed queue entry. After correcting the cause use `shoal resume s3`
to retry with a new entry ID. A zero heavy limit needs a config change or
a move to another machine. Use `shoal rm s3` only to remove the workspace.

For a restore, check which failure Shoal reported before retrying.

- If a waiting wrapper exits after admission but before the agent starts,
  check the `restore_failed` entry in [the log](log.md#entries) for the
  exit code and error. The restore stays queued. The daemon can start
  the agent again without that wrapper.
- If a restore started by the daemon times out after two minutes without
  the agent starting, the `queue_failed` alert means the agent remains
  stopped. Correct the reported problem and run `shoal resume s3`.

### Where an admitted agent runs

[Queued starts](terminals.md#queued-starts) can open in the originating
terminal host. Otherwise `terminal.default_host` selects the host.
Use `shoal attach s3` to join the session.

## One agent per workspace

A running or queued agent prevents another launch in its workspace. Resume
a stopped agent to keep its session. **Using `--replace` discards the
stopped or asleep agent, its last sessions and stopped commands** before
queuing the replacement. A session left by a normal exit does not block
a new launch.

## Blockers

Use `shoal start --add-blocker s91` with a start target. Repeat the flag
for spaces, queued agent IDs or forge items such as `i41`, `pr7` and `ci3`.
A space without a repository needs forge URLs. Use `--base` separately to
build on a dependency's branch. Neither `--now` nor `--focus` can wait for
blockers.

A workspace must be done at its current HEAD. Another commit can block
dependents again. A space without a worktree must be done. Removing unfinished
work can leave the wait in place. Find the permanent ID with
`shoal progress --space s3` and use
[shoal set](progress.md#edit-space-blockers) to remove or replace it, even if
another space has reused the number.

Implementing modes also check forge dependencies and the issue's
“Blocked by” section. The agent waits while every assigned issue is
blocked, even [after launch](progress.md#a-blocked-agent). Adding a prompt
does not bypass the wait. An unavailable forge dependency list produces
a warning. Remote space waits remain blocked while the hub is unreachable.

## Heavy slots

`machine.max_heavy_agents` defaults to `dynamic`, which uses measured
capacity alone. A number adds a machine cap. Zero refuses ordinary heavy
launches. `agents.max_heavy_running` adds a per-repository cap.
`--now` bypasses limits but a heavy agent still counts. A new workspace
still runs its setup first, without waiting for a [seed build](setup.md#new-workspaces).

### Who holds a slot

A heavy agent holds a slot while starting, running or awaiting reattachment.
Saved recovery work can also hold one. Done spaces, last sessions and restores
waiting for an update hold none.

A machine reserves a slot for a pooled heavy launch from its
[bid](#pool-bids) through setup. It releases the slot if it loses the bid, the
hub does not answer in time or a dependency blocks the assigned launch.

Light agents, including reviewers, skip heavy slots and the time between
agent starts. They still wait for critical or missing readings and low disk.

## Memory admission

Agents and builds wait for different readings.

An agent, launched or restored, starts however little memory is left. It
waits for no estimate, no memory warning and no build that waits for memory.
Critical or missing readings and low disk still hold it. An agent that load,
low disk or the OOM killer stopped first waits for
[healthy readings](#what-a-restore-waits-for). Heavy agents start at least
ten seconds apart. An agent's memory counts once the machine's reading shows
it. For memory, its start makes no idle agent sleep and pauses no command.

A build, whether a command, CI job or seed build, needs healthy readings and
room for its [estimate](run.md#waiting-for-memory). After a warning, memory
use must fall below its recovery level, and so must stall
[while memory is short](load.md#memory-pressure). Running builds reserve their
expected remaining growth. A build without an estimate counts at what
settled agents use on average, at least 1 GiB, or at 2 GiB before any agent
has run for three minutes. CPU can delay additional CI jobs.

### Readings and disk

Critical memory, unreadable memory or disk, and disk below `stop_free_gib`
hold ordinary starts. The least free filesystem across state, workspaces
and workspace roots determines disk room. A disk warning holds additional
starts. Disabling a protection removes its reading from admission.

### Memory and rank

A build of a higher priority or tier can put idle agents to sleep or
[pause or restart commands](run.md#paused-commands). A working agent or
running CI job keeps its memory. A command started with `--now` or
`queue start` keeps it too, unless [protection](load.md) intervenes.

A large waiting build can reserve a future start (`booked`). Smaller
builds may pass if they should finish before then or fit alongside it.
Otherwise they wait `behind_booking`. Agents start past a waiting build. The
builds they start still queue by rank.

### Upstream limits

`upstream_limit` means the proxy saw a rate or quota limit for the
account, model and upstream. Other models can proceed. Configured keys
share limits across the hub. Check the reporting machine and reset time.
Without a reset Shoal uses 15 minutes from the last refusal. A successful
request can clear the hold sooner. For a waiting restore Shoal may
[probe](../design/queue.md#probes) with a retained request.

## Commands and seed builds

[Commands](run.md#waiting-for-memory), [CI jobs](ci.md#job-admission) and
[cache warmings](setup.md#warmed-caches) share memory but take no heavy
slots. One build can start alone with healthy memory even if its estimate
needs the whole machine. Commands rank with their workspace. Each cache's
warming goes just before the first waiting work that waits for that cache,
as its [patience](setup.md#cache-requirements) allows. A warming nothing
waits for runs after all priorities and displaces nothing.

`shoal queue` names the caches an entry waits for, and when its patience
ends. For an [exclusive cache](setup.md#exclusive-caches) it names the space or
warming that holds it. During worktree creation, `shoal queue start` on a
launch ends the wait for warmings and lets setup finish. At admission it
starts the warmings the launch waits for. On a command or warming, it
starts that entry at once without them,
but fails while another holds an exclusive cache the entry waits for.

## Restores

Automatic restores enter the same queue once the previous processes stop.
See [recovery commands](load.md#restore-commands) for manual recovery.

### What a restore waits for

The reason for the stop determines when the agent can return.

| Stop | The restore waits for |
|---|---|
| The space was blocked | nothing blocking the space, or an alert that wakes the agent |
| Idle | an update for the agent |
| Load or disk space, mid-turn | the recovery interval's healthy readings |
| The OOM killer | its backoff, then what its stop calls for and healthy readings |
| Any other stop mid-turn, such as a signal | a free slot |

### Restores that wait for an update

An idle sleeper holds no slot after its processes stop. It appears in
`shoal list` as asleep and stays out of the queue until an update arrives.
Use `shoal attach s3` or `shoal queue start s3` to wake it directly.
A restore waiting for healthy readings can retain its wrapper's slot
without blocking other eligible entries. An unreachable hub delays a
restore until reconnection.

## Priority

`shoal set [SPACE] --priority VALUE` accepts `low` (25), `normal` (50),
`urgent` (75) or a number from 0 to 100. The priority ranks the space's queued
work and the work it waits on, as [Queue order](#queue-order) says. It lasts
until changed, through `shoal done` and conversion.

`--recursive` also sets every space below it that your scope reaches, on
every machine. The output names each space it set and each it failed on, such
as one whose machine is offline. A failure leaves the others set, and the
command exits 1.

`shoal start --priority` sets it on the new space, and the launch ranks with
it while queued.

A space's agent sets the priority of its own space and those below, at most
to its own space's. What it starts without `--priority` takes its own space's
priority when that is below `normal`. You, and an agent whose scope reaches
every space, set any.

## Queue order

Higher priority goes first. Shoal uses the explicit priority, then the
highest matching issue label under `[priority.labels]`, then 50. Within a
priority, work that fewer machines can run goes first. Local entries count
as one machine. For [pooled work](network.md#the-pool) Shoal counts eligible
machines from their latest reports. Tier breaks the next tie.

### Tiers

| Tier, highest first | Work |
| --- | --- |
| `merging` | CI on the [merge queue](issues.md#through-the-merge-queue)'s candidate |
| `checking` | CI on PRs and the default branch |
| `finishing` | Agents whose space opened or was assigned an observed open, non-draft PR |
| `started` | Restores of agents that have worked in the space |
| `new` | Other launches and CI jobs |
| `conflicting` | CI on a PR head with a reported merge conflict |

Waiting longer does not raise a tier. [Dependencies](#rank-taken-from-other-work)
can raise it.

### Within a tier

Shoal breaks ties in the following order.

1. A launch of a new workspace whose issue shares fewer areas with the
   workspaces of its repository.
2. The space with the larger share of its plan steps done.
3. The space created earliest.
4. A CI job ahead of an agent of the same space.
5. The entry that arrived first. A `shoal run` command keeps the arrival of
   its first request when it runs again after a stop, and when it asks again
   after the daemon restarts. A CI job from the hub's pool keeps when the pool
   took it. Within one CI run, its jobs that
   carry `shoal` and not `docker` take the run's earliest places, and its
   other jobs the rest.

An area is a label with the
[`[issue] area_prefix`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#issues).
A workspace holds the areas of its assigned issues and PRs until it is
removed. A space without a worktree holds none.

### Rank taken from other work

Priority and tier can rise independently through chains of dependencies.
Check the source shown beside each in `shoal queue`. A blocker, child,
thread holder, base workspace or lease holder can inherit rank from the
work it delays. Spaces without a worktree pass children only an applicable
priority.

A command takes the rank of each command blocked on a file lock it holds,
shown as `blocked on a lock it holds`, and of the work waiting for an
[exclusive cache](setup.md#exclusive-caches) it holds, shown as `waiting for a
cache it holds`. Its space keeps its own rank. While a
probe tests whether a stalled command waits for a paused one, the paused
one ranks with it as `probing whether it waits on this`. See
[waits between commands](run.md#waits-between-commands).

CI jobs take rank from linked work. Default branch jobs keep at least
normal priority. A conflicting job inherits only priority.
