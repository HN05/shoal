# Agent queue

This file says how the agent queue admits and orders agents, and what `shoal
queue` and `shoal set --priority` do. [Agent queue](../design/queue.md) gives the
reasons.

```sh
shoal config set machine.max_heavy_agents dynamic   # Start agents while memory and disk allow
shoal config set machine.max_heavy_agents 3         # Fixed machine-wide limit
shoal config set machine.max_heavy_agents 0         # Only light agents start here
shoal config set agents.max_heavy_running 2 --repo shoal  # And at most two of them in this repository
shoal config set agents.max_heavy_running none --repo docs # No repository limit
shoal start <issue-url> --agent claude          # Starts now, or queues when no slot is free
shoal start <issue-url> --agent claude --now    # Starts now regardless of the limits
shoal start <issue-url> --agent claude --add-blocker <id> --add-blocker i12  # Starts once that workspace and i12 clear
shoal resume -A                               # Queues the restore of every stopped agent
shoal queue                                   # Waiting and starting entries; on a terminal, pick one to act on
shoal queue start <entry>                     # Starts a waiting entry, by its space's number or its ID, now regardless of the limits
shoal queue start --attach <entry>            # Starts it and attaches this terminal to its agent's session
shoal queue start <pooled> --machine <name>   # Starts a pooled start or CI job now on that machine; without --machine, where the hub places it
shoal queue cancel <entry>                    # Removes a waiting entry, a failed launch or a pooled start; a restore's agent stays stopped
shoal start <issue-url> --priority urgent      # Its queued launch and new space rank ahead of the rest
shoal set s3 --priority urgent                # Ranks the space's queued work ahead of the rest
shoal set s3 --priority 30                    # Any number from 0 to 100
shoal set s3 --priority urgent --recursive    # The space and every space below it
```

## Heavy slots

An agent of a
[heavy](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
mode takes a heavy slot while it runs.
[`machine.max_heavy_agents`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
limits the heavy slots of the machine. It takes `dynamic`, the default, or a
number from 0. Every value admits through [memory
admission](#memory-admission). A number also caps the count of heavy agents on
the machine, and `dynamic` sets no cap. 0 starts heavy agents only with
`--now`. `shoal start` refuses any other heavy
agent there, with the reason. A heavy launch already waiting there, such as
after the limit changed, [fails](#failed-starts).

[`agents.max_heavy_running`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#agent)
limits one repository's heavy agents, within the machine's limit. A chat
without a repository counts toward the machine's limit alone.

### Who holds a slot

Each tracked agent of a heavy mode, a workspace's or a chat's, holds a heavy
slot while it:

- runs,
- awaits reattachment after a daemon restart, or
- waits for `shoal resume`.

An agent holds none once its space is done, or while its restore waits for an
update. `shoal done`, the agent's exit, `shoal restore --discard-agent` and the
space's removal free its slot.

A pooled start this machine's admission picked holds a slot from its bid
through setup. A lost bid frees the slot. If a dependency blocks the
launch after assignment, the machine keeps the launch and releases its
slot and memory. Once the dependency clears, the launch waits for room
like other queued launches.

The bid pauses and stops no running work. Once the hub grants the start,
lower-ranked running work makes room for it while the claim holds a slot.

### Light agents

An agent of a
[light](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
mode holds no slot. It starts at once, whatever the agent limits and the
memory in use, past a memory warning too. Critical or missing readings and low
disk still hold it back, as they hold every start.

## Memory admission

Under every limit, agents start one at a time, at least 10 seconds apart. Each
start needs memory to read healthy, and room below the memory and disk
thresholds of [`[machine.overload.warning]`](load.md#warnings), which
[`load`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine) sets.

Memory reads healthy past no memory warning and below both memory levels of
`[machine.overload.recovery]`: memory in use, and on Linux the stall of some
task over the last minute. Its recovery part is the rule
[restores](#restores-that-wait-for-healthy-readings) wait for. Past a memory
warning, no heavy agent, CI job, command or seed build starts until memory
reads healthy again, so one quiet sample amid stall starts nothing.

The margins of the running builds' estimates stay free below the warning
threshold, as a reserve for mispredictions, except where free swap on disk
holds them, as [`load`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#overload)
says.

CPU holds back no agent. Only a [CI job](ci.md#job-admission) beside running ones
waits for it.

### Memory of new agents

For its first three minutes, a new agent counts at the memory a settled agent
uses. That is the average resident memory of the agents that have run longer,
outside the commands their spaces run, at the latest usage sample. It is at least 1 GiB, and
2 GiB before any agent has run that long.

A start must fit the memory left below the warning threshold, after:

- every such new agent uses what it is expected to, and
- every running [CI job](ci.md#job-admission), command and seed build uses
  what it has yet to use.

With no agent running and memory healthy, one starts however little room
memory and disk leave, unless a reading below stops it.

### Readings and disk

These readings start no agent:

- critical memory, including memory stall past its stop level before it has
  lasted long enough to stop work,
- free disk below `machine.overload.disk.stop_free_gib`,
- a failed memory or disk reading.

Free disk is the least free space across the state directory, every
workspace, and each repository's directory of workspaces, which holds its
seed. With free disk below `[machine.overload.warning] disk_free_gib`, no agent
starts beside running work. Turning memory or disk protection off ignores its
readings here. With memory protection off, starts are not spaced 10 seconds
apart.

## Reviews

A [reviewer](reviews.md#the-reviewer) is an agent of the light `review` mode,
so it holds no heavy slot. It waits in the queue, and protection stops it, as
any light agent. As a child of the workspace it reviews, it takes that
workspace's rank.

## Commands and seed builds

A [`shoal run` command](run.md#waiting-for-memory) and a repository's
[seed build](setup.md#seed-builds) hold no slot either. Each waits until the
memory its earlier runs used fits: a central prediction and a margin its
prediction errors set, as for a [CI job](ci.md#job-admission). Its earlier
runs predict how long it takes the same way, which its
[booking](#memory-and-rank) reads. One without an estimate counts at what a
starting agent counts at, and never starts ahead of a CI job, command or seed
build that waits ranked above it. Until it ends, it holds what it has yet to
use of its estimate.

- It does not wait the 10 seconds between starts, since it counts at its whole
  estimate from its start. An agent or job admitted beside it waits for the
  next pass.
- With no CI job, command or seed build running and memory healthy, one
  starts whatever it needs, since the agents beside it free no memory by its
  waiting.
- One whose estimate passes what the machine's work may use, below the memory
  warning threshold, counts at that while it waits and while it runs, and its
  wait says it needs the whole machine.
- A waiting command ranks with its workspace.
- A seed build prepares the CI jobs of its repository and the launches of
  its workspaces whose worktree is yet to be made, which start from the
  seed. A copy of a live workspace takes that workspace's files instead. It waits just ahead of the first of them in the queue, at its
  priority and tier, and takes memory from running work only where that
  entry would. A merge thus pauses or stops no running work unless the work
  that needs the seed outranks it.
- A seed build that no waiting work needs waits after every other entry, and
  starts in memory nothing ranked above it takes, pausing or stopping
  nothing. Seed builds go in the order they arrived.

Protection stops them in the [stop order](load.md#stop-order), the reverse of
the queue's: below their space's working agent and above its idle one. Each
then waits again, for healthy readings too, before it runs again. Agents count
at their own memory, without their space's commands, so no agent reserves
memory for builds it may run later.

## Launch a new workspace

`shoal start` of a new workspace sends the daemon one launch, whoever makes
it. On a terminal, the start first asks what it leaves to a picker. Then the
daemon:

1. records the workspace at once as `preparing`, below the caller or the space
   `--parent` names,
2. queues its agent there, and
3. prepares the workspace in the background: it creates the worktree and runs
   setup and the post-setup hook.

The agent waits in the queue for that preparation, holding no slot, and then
for a heavy slot. The start returns and reports both. `--json` emits the
workspace record, then the queue entry.

### Agents that run in the caller

Some starts run the agent in the caller:

- `--here` runs it in this terminal.
- A focused start from a terminal opens its place beside the terminal at once.
- The user's agent that Happy runs runs in the caller's process.

`shoal create` opens the workspace's shell where a focused start would open
its agent.

Such a start holds the agent's entry and shows the preparation. It then
starts the agent:

- at once, where `--now` or a focused start asked for that,
- otherwise when a slot is free,
- otherwise not, leaving the agent to the queue.

`--json` then emits the workspace record, or the entry when the agent waits.

`--wait` returns once the preparation ends. It reports a failure as a start
from a terminal does.

### Before the worktree exists

Until its worktree exists, commands that read the workspace refuse it.
`shoal rm` then removes only its record and leases.

### Failed preparation

A preparation can fail while it creates the worktree, or in setup or the
post-setup hook. The workspace is then `failed`, and its agent keeps waiting.
Shoal records a `preparation_failed` alert. The alert reaches the workspace's
[coordinator](create.md#coordinators). It names two
commands:

- `shoal setup <space>` retries the preparation. It creates the worktree first
  when the workspace has none.
- `shoal rm <space>` removes the workspace.

[Setup](setup.md#failed-setup) says how a failed setup is retried or accepted.

### Failed worktrees

Some commands create a workspace at once: `shoal create`, `convert`, a
restore, a copy and a linked worktree's copy. A workspace whose worktree fails there
also stays `failed`. `shoal setup <space>` creates the worktree again from
what the workspace was made from:

- a restore's checkpoint, or
- the linked worktree that `worktree add --copy PATH` copies. The retry names
  it when it is gone.

The retry keeps what an earlier try left there in a checkpoint before it
writes files over it. It refuses files that a cut-short `git worktree add`
left, and names their directory.

A restore whose worktree fails still opens the space with its links and
agents. It ends by naming that retry.

### Preparations that wait

A start whose agent waits for other work, as [Blockers](#blockers) says,
leaves the workspace `preparing` without a worktree, which lists show as
`preparation blocked`. `shoal list` and its overview's `setup` show what it
waits for,
and `shoal attach` and `shoal resume` refuse the workspace naming it. Once that
work is complete, the daemon creates the worktree as any start does, from the
default branch or from `--base`, which resolves only then. It then sets the
workspace up, and the agent waits for that in turn.

A start whose `--base` names a space that has no branch with a worktree yet
waits the same way, blocked or not, until it has one, as
[Base branch](workspaces.md#base-branch) says. A `--copy` of a workspace
that is still preparing waits for that preparation too.

With disk protection on, a preparation also waits before it creates the
worktree while free disk is below `[machine.overload.warning] disk_free_gib`,
or unread. It starts once disk space allows. `--wait` returns at once for a
preparation that waits.

`shoal stop` of a preparing workspace cancels its agent's entry and keeps the
workspace. Its preparation then waits until `shoal setup` runs it. While the
preparation waits for work, a base space's branch, a copied workspace's
preparation or disk space, `shoal setup`
refuses the workspace and `shoal rm` removes it.

## Admission

The daemon starts waiting entries in [rank order](#queue-order) as slots free
up. It passes over an entry whose repository is full or that does not fit in
memory. Each start records a `queue_started` alert.

Before an agent starts in an existing workspace, its branch may move, as
[when a refresh runs](branches.md#when-a-refresh-runs) says.

### Memory and rank

Each pass gives the machine's memory to the highest-ranked work that fits, running and waiting alike. It counts the memory
free below the warning threshold, plus what idle agents and `shoal run`
commands hold, since those give it back. It keeps free a margin for memory
outside Shoal, such as your browser, to grow by: about as much as it grew
over fifteen minutes on nine occasions in ten over the last day. A one-off
spike that peaks within fifteen minutes, such as a short build you run
outside Shoal, counts only while it lasts and does not widen the margin; a
slower climb can. Shoal learns it on Linux where
`memory_limit` sets a limit, as it does by default. It takes running work and
waiting entries in [rank order](#queue-order), running work first within one priority
and tier:

- A waiting entry that fits what is left takes its expected memory and starts
  once that much is free. One that does not fit takes none.
- The highest-ranked CI job, command or seed build that does not fit is
  booked: it starts once the running builds' predicted ends free what it
  needs, or once no build runs. A build ranked below it starts only where it
  is predicted, with its margin, to end before that booking, or where it fits
  in the memory left beside the booked build then. A build whose duration
  nothing predicts passes only beside it.
- A build waiting for memory holds back heavy agents ranked at or below it.
  An agent asleep after an idle stop may pass the build when its watched PR
  merges or a [merge run](links.md#merge-runs) finishes. A restore you ask
  for directly by a message, an attach or your own `shoal resume` also
  passes, as does a light agent.
- Running work that no longer fits gives its memory back. An idle agent goes
  to [sleep](sleep.md#making-room). A `shoal run` command
  [pauses](run.md#paused-commands), or stops where a pause frees no memory.
  A paused command resumes once it fits again. A stopped command runs again
  however often it is stopped, and keeps its place in the queue.

Only work of a higher priority or tier takes memory from running work. For
example, a CI job of an open PR stops the build of a new workspace's agent to
take its memory. A [seed build](#commands-and-seed-builds) takes the rank of
the work that needs it, and takes none where no waiting work needs it.

These never give memory back: a working agent itself, an agent you are engaged
with, a light agent, an agent with a running agent below it, a demo, a review,
a seed build and a CI job. Neither does a command started by
`shoal queue start` or `shoal run --now`, which only protection stops, nor a
command that started less than a minute ago, or one predicted to end before
the work that would take its memory, which for an agent is any command whose
end is predicted. A command that passed a booking and runs past its predicted
end gives its memory back to any higher-ranked work. A waiting entry that a
count, the CPU or a reading holds back takes no memory from running work. An
entry outside the target waits with `memory`, whose `left` is what the work
ranked above it leaves.

### Upstream limits

The [proxy](agents.md#retrying-proxy) of a running agent may find its upstream
rate-limited or out of quota for the model a request named. The queued agents
that would send requests of that model to that upstream, as the same account,
then wait with `upstream_limit`, and others start ahead of them. A queued
agent's model is its restore's last limited model, or else the model a
restored agent ran with or a launch's `--model`, or else its tool's configured
`model`, which may be an alias, such as `opus` for
`claude-opus-4-5`. One with neither starts. A proxy without an
`upstream` and a `key` sends each agent's own login, so its limits hold the
queued agents of the same tool and model. They wait until:

- the reset the upstream names, or, without one, 15 minutes after the proxy
  last met the limit, or
- a request of the same model to the same upstream and account succeeds
  through any proxy, or
- a probe of the limit gets an answer.

On a machine joined to a hub, the limits of a proxy with an `upstream` and a
`key` cross machines: a limit another machine met holds the queued agents of
the same model, upstream and account here, and `held_by` names that machine,
as in `upstream rate limited on glm-5.3 at https://gateway until 14:30,
reported by fedora`. An answer or a probe's answer on any machine lifts the
limit on every machine.

While a limit of a proxy with an `upstream` and a `key` holds a restore, the
daemon probes it: 10 minutes after the last request of the limit's model and
account, it sends again the request the proxy kept when the limit last refused
one. It sends it with the proxy's key, reads only the status and first event of
the answer, and drops the rest. No agent sees it. A refusal keeps the limit
standing until the end it names, and the next probe waits 10 more minutes, or
until a later `Retry-After`. No probe comes within 10 minutes of the limit's
end. A key no restore's proxy kept a request of is not probed. Across a hub,
the 10 minutes count from any machine's last probe of the key, and each probe
waits a random 0 to 60 seconds first while another machine is in reach, so
one machine probes a key at a time.

The daemon log names each limit a proxy reports, with its execution, kind,
model, upstream and end, each probe and its outcome, and when a limit lifts.
It names the machine of each limit and lift another machine of the hub
reported.

### Where an admitted agent runs

An entry queued from another host's pane, block or tab opens a background tab
or window where it was queued, as [Queued starts](terminals.md#queued-starts)
says. Otherwise it runs where
`terminal.default_host` puts it: by default, a detached zmx session that
`shoal attach` reaches.

### Failed starts

An admitted agent keeps its slot until it registers. A start that fails, or
whose agent does not register within two minutes, frees the slot. A waiting
launch that the machine's limits never admit fails too: a heavy agent's where
`machine.max_heavy_agents` is 0. A launch that waits for room that can free,
such as a slot or memory, keeps waiting. A failed launch stays on its space, a
workspace or a chat, as a `failed` entry with its error.

- `shoal queue` and `shoal inbox` list it.
- Nothing admits it, and it keeps no space from cleanup.
- Its failure reaches the agent of the nearest space above with one, or else
  your alerts. It names the reason, `shoal resume <space>`, which queues the
  launch again exactly as it was under a new entry ID, and `shoal rm <space>`.
  A launch the limits never admit names what lets it start: a higher limit, or
  `shoal move` to a machine that admits it, then `shoal start --in` there.

A new launch in the space replaces the failed entry. The space's removal drops
it.

### Start now

`--now` starts the agent at once, regardless of the limits, once its
workspace is prepared. `--focus` does the same for a scoped caller, as its
space's [`skip_queue` permission](modes.md#permitted-actions) allows.

A start you wait for also starts its agent at once:

- one that `--focus` focuses, or
- one started from a terminal that opens focused: its mode or `[terminal]`
  sets `focus = true`, or, with the setting unset, its agent starts without
  an issue or arguments.

Each of these starts still takes a slot, from when it queues while its
workspace is prepared. With `--add-blocker`, an agent that
only the setting or a waiting prompt focuses instead waits for its
blockers.

## One agent per workspace

A workspace has one agent of its own. The daemon refuses a launch in an
existing workspace, from any caller, while that workspace's agent runs or
waits in the queue, also while a blocker holds it back. The refusal names
`shoal attach`, `shoal restart`, `shoal stop` or `shoal queue`, as fits.

A stopped agent awaiting `shoal resume` also refuses a launch. So does an
asleep agent whose restore Shoal queued on its own. The refusal names
`shoal resume` and `--replace`. Without `--replace`, a start on a terminal
asks whether to resume the stopped agent, replace it or cancel.

A start with `--replace`:

1. stops the wrapper that waits to restore an asleep agent,
2. discards the agent, with its last sessions and stopped commands, as
   `shoal restore --discard-agent` does, and
3. queues its own agent.

`--replace` applies only to a start of a workspace's own agent: with `--in`,
or on a branch or issue the workspace has. A scoped caller replaces only the agent of a space below its own,
as it discards one.

A last session, whose agent exited on its own, does not count: the new agent
replaces it. A space that reads the workspace's worktree never counts.

## Restores

An agent's automatic restore waits in the same queue as launches, ranked with
them. It waits from when the agent's processes stop, whether its wrapper or
the daemon restores it. [Automatic restore](load.md#automatic-restore) and [sleep](sleep.md)
say when an agent stops and what brings it back.

### What a restore waits for

A restore waits for what the agent's stop calls for:

| Stop | The restore waits for |
|---|---|
| The space was blocked | nothing blocking the space, or an alert that wakes the agent |
| Idle | an update for the agent |
| Load or disk space, mid-turn | the recovery interval's healthy readings |
| The OOM killer | its backoff, then what its stop calls for and healthy readings |
| Any other stop mid-turn, such as a signal | a free slot, or room for its load |

An agent the OOM killer ended waits as the [load reference](load.md#signals-to-an-agent)
says: for healthy readings besides an update for one killed between turns,
and after a second kill before a finished turn, for a backoff too. With
`[machine.overload.recovery]` disabled, it waits for a free slot instead of
healthy readings.

The restored agent takes the slot over once it runs.

### Restores that wait for an update

A restore that waits for an update holds back nothing behind it. Once the
agent's processes are proven stopped, it holds no slot until an update
arrives. It then needs a free slot, or room for its load, as a launch does.
With disk protection on, it also needs `disk.cleanup_free_gib` available, but
does not wait for healthy readings.

Once an update arrives, `shoal queue` and the
[`Asleep` line in status](sleep.md#asleep-in-lists-and-status) show what
still holds the restore back. Besides admission limits, the queue names
disk space below the cleanup threshold, changes to linked items that
prevent delivery and a wrapper that has yet to start waiting. The daemon
logs the hold once and again if the reason changes.

### Restores that wait for healthy readings

A restore that waits for healthy readings keeps its place without holding back
the entries behind it. While its wrapper waits, it keeps the agent's slot:

- On a machine its count fills, it takes that slot back.
- It still needs room for its load.
- A lowered limit holds it until other agents leave.

A stop, a reload or an unhealthy reading before the restored agent starts
returns the restore to its place.

Stopping the workspace removes the restore's entry and keeps the recovery
record. So does a restore that Shoal refuses.

### Waiting wrappers

A waiting wrapper restores its agent in place. A wrapper can exit after its
restore is admitted and before the agent starts, as one whose binary an
upgrade removed can. The restore then stays in the queue, as a signal stop's
restore does, and opens where the agent ran.

Such a failure records a `restore_failed` entry in the space's
[log](log.md#entries) with the wrapper's exit code and the error it reported.
The alert to the space names the same error.

A daemon restart or a lost connection keeps the order. Once a waiting
wrapper's execution has ended without reattaching, the daemon starts the agent
as it starts a signal stop's restore.

`shoal resume` of an agent whose wrapper waits uses that entry. The restore
keeps its place and waits only for a heavy slot. `--now` or `--focus` starts
it at once in its wrapper.

### Restores without a wrapper

A restore that `shoal resume` or a signal stop queues joins the back of the
queue and waits as above. `shoal resume` makes it wait only for a heavy slot,
and it keeps its place.

The daemon starts such a restore as it starts a queued launch. It runs:

1. in the place the agent stopped in, once that place is back at its prompt,
   where the place's host keeps it after its agent;
2. otherwise in a background place of the host it stopped in, where that
   host's config lets it open places, such as `terminal.herdr.new_tab`;
3. otherwise where `terminal.default_host` puts it.

A restore whose agent has not started within two minutes records a
`queue_failed` alert and leaves the agent stopped.

Stopping the workspace or marking its assignment done cancels a pending
restore. Resuming or forgetting the agent another way removes it.

## Blockers

`--add-blocker` names what blocks a launch's agent, in a workspace or a chat.
Repeat it for more. It takes:

- a workspace or chat in the repository by selector or ID, such as `s91`.
  A chat without a repository can wait for a space in any repository,
- a queued agent by its entry’s ID, or
- an issue, PR or CI run by selector, such as `i41`, `pr7` or `ci3`, or URL.
  A chat without a repository needs a URL for a forge item.

Use [`shoal set`](progress.md#edit-space-blockers) to change those waits
before or after launch.

An implementing mode also waits for the open issues its forge records as
blocking it: Forgejo and GitHub issue dependencies and GitLab "is blocked by"
links. When the forge cannot list them, such as with that feature turned off,
Shoal warns and they block nothing. The open issues and PRs that the lines of
the issue's "Blocked by" section name block it too, whoever wrote the lines,
so a line holds the launch on any machine of a hub. A listed item that
cannot be read, such as one deleted since, blocks nothing. A task or prompt leaves
these waits unchanged, including with `--in`.

An implementing agent waits while every assigned issue has an open blocker.
Shoal checks when the agent queues, while it waits in its space and
[while it runs](progress.md#a-blocked-agent).

A blocked launch queues even without a limit. It starts once:

- every workspace that blocks it is done at its current HEAD,
- every chat is done,
- every queued agent has opened its workspace and that workspace is done, and
- every issue is closed, or done in a workspace that links it, one of the
  repository or of any repository for a chat without one.

A removed space or queued agent no longer blocks. A commit after `shoal done`
blocks the launch again. Shoal reads issue state every 30 seconds.

A blocker only holds the launch. A new branch starts from the default branch,
or from [`--base`](workspaces.md#base-branch), as any start's does. To build
on a blocker's work, name its space with `--base` too. A blocked start's
`--base` resolves only once its worktree is created, so a ref that does not
exist yet is not refused at the start. `--now` and `--focus` cannot wait for
blockers.

On a machine joined to a hub, a blocker may be a space of any machine, or one
that waits in the hub's pool, by its number or ID. Blockers do not decide
where the start runs. A space of another machine clears once that machine says
it is done at its current HEAD, and a pooled one is not done. Shoal reads how
such spaces stand every 30 seconds, and they block while the hub cannot be
reached. A start that goes to another machine waits for a queued agent of this
one as the space the agent's entry starts in.

For a pooled start, `shoal queue --print` shows each blocker by space ID
or item URL with its reason. Pass that ID or URL to
[`shoal set --remove-blocker`](progress.md#edit-space-blockers).

## List the queue

`shoal queue` lists the entries of every repository, or of one with `--repo`.
On a machine joined to a hub, it lists every joined machine's queue, this
machine's first. Each machine admits its own entries, so an entry's position
counts the waiting entries of its machine. Each line starts with the number
of the entry's space, which `queue start` and `queue cancel` take, and its
space's name. A seed build's and a waiting CI job's space is a task space,
which lasts while the build or job waits or runs, and which `shoal status`
and `shoal log` read. Then it shows its machine, once an entry waits on another
machine, and:

- the state: `queued, position N` or `starting`;
- for a waiting entry, what it waits for, as [Why an entry
  waits](#why-an-entry-waits) names it;
- for a waiting CI job, command or seed build, its `estimate`: what it is
  expected to use, its central prediction and whose runs made it, and its
  margin and whose errors set it; then, where its runs predict it, how long
  it is expected to take, with the same parts.

[`shoal queue --machine m2`](network.md#inspect-one-machine) prints only
the work waiting or starting on m2. It excludes starts still in the hub
pool. Add `--repo` to filter those entries by repository.

The listing groups the entries by their state: starting, next, held,
waiting for an update, blocked and failed, each in rank order.

When memory, disk or a missing memory reading holds every heavy start on a
machine, the listing names that hold once, above the entries, with its reading
and the entries it holds, such as `admission held: memory 95% in use (opens
below 80%, stops work at 98%), 18 entries waiting`. A memory hold names the
share of memory in use, of the machine or of Shoal's work under its limit,
whichever is higher. It also names each stall on memory that keeps admission
closed, with the level admission opens below: how often some task stalled over
the last minute, and how often every task stalled over the last 10 seconds. On
macOS, whose own pressure level decides, a memory hold names that level
instead. A disk hold names the filesystem with the least free space, that
space, and the space at which admission opens again. The entries it holds then
say only `held`.

### What holds the memory

Above the entries, the listing shows how admission counted each machine's
memory at its latest reading, under `Memory, read <time>`, or `Memory on
<machine>, read <time>` where it lists several machines. Admission reads memory
on each pass that weighs waiting work, so on an idle queue the time shows how
old the account is. It steps from RAM to the room for new work:

```
Memory, read 2026-12-20 14:02
  21.0 GiB of 64.0 GiB RAM available, 43.0 GiB in use
    51.0 GiB below the 80% warning, less the 43.0 GiB in use
  - 2.0 GiB kept for memory outside Shoal, now 29.0 GiB, to grow
  = 6.0 GiB unused
  - 4.0 GiB booked by 2 starting agents, 2.0 GiB each
  - 3.0 GiB that running commands and seed builds have yet to use
  - 1.0 GiB for their margins, pooled, which they use last
  = 0 B left for new work, bookings pass it by 2.0 GiB
```

Available RAM can pass what is left for new work by far. Admission plans
below the warning threshold, keeps room for memory outside Shoal to grow,
and counts the bookings: what running work is expected to use beyond what it
holds now. Swap on disk that holds the running builds' margins adds them
back. Where the memory limit on Shoal's work leaves less than RAM, its room
replaces RAM's. A machine with memory protection off shows no `Memory`
section.

Under `Use`, or `Use on <machine>`, the listing sums up how busy the
machine's CPU was and how much of its RAM was in use, over the last hour, six
hours and day, from the five-minute steps each machine keeps for a day:

```
Use
  CPU busy 85% over the last hour, 60% over 6 hours, 41% over the day
  RAM in use 70% over the last hour, 66% over 6 hours, 62% over the day, at most 91%
```

Under `Running`, each command, seed build and CI job on that machine then
shows when it is predicted to end, what it holds, what admission reserves for
it beyond that, and what admission counts it at: its prediction from its key's
earlier runs once its curve matches them, its whole estimate until then, its
jobs under a jobserver, or an agent's start without an estimate. Its reserve
includes its margin, which the memory account above pools with the other
builds' margins. A booking waits for those ends: a build with no predicted
end, whose length is unknown or which ran past its prediction, leaves the
booking of a build that needs its memory unknown. A paused command shows
`paused` instead: it waits to resume as waiting work, so no booking waits for
its end. A waiting entry's `left` is what this room leaves it once the work
ranked above it took its share.

### Why an entry waits

Each waiting entry is in one of four states:

- `next`: nothing held it at the last admission pass, so only the next pass
  or the stagger between starts stands before its start. An entry that
  arrived since the last pass is next.
- `held by` what held it back at the last pass.
- `waits for an update`: the restore of an agent that stopped idle, which
  starts only once an update, a message or an answer arrives for it.
- `blocked by` the spaces, issues or setup that block it.

What holds an entry back is one of:

- memory, with what the entry needs and what is left, and that it needs the
  whole machine where a build's estimate passes what the machine's work may
  use,
- memory and its booking, for the highest-ranked build that waits for
  memory: when it is booked to start and how much memory that leaves beside
  it for builds ranked below, or that a build of unknown length must end
  first, which no build ranked below passes,
- the booking of a build ranked above it, with when this one would end, or
  that its length is unknown, for a build that neither ends before that
  booking nor fits beside it,
- a build waiting for memory ranked above it, for a heavy agent,
- memory kept for a higher-ranked entry, which it names,
- a waiting build ranked above it, for a CI job, command or seed build without
  an estimate,
- a build without an estimate ranked above it, for a CI job, command or seed
  build,
- low disk space,
- `machine.max_heavy_agents`, `machine.max_jobs` or `agents.max_heavy_running`,
- a full `runner.permit` pool,
- critical memory pressure,
- a missing reading of the machine's memory, the work's memory or the CPU,
- a busy CPU, with its percentage and the level a job waits at,
- a move of its space, whose agents start where the move ends,
- the recovery interval's healthy readings, for an agent or a run that load
  or disk space stopped,
- the backoff after repeated OOM kills of its agent, with the kills and when
  the backoff ends.

A restore shows its agent,
and a command its `shoal run` command.

A start or a CI job that waits in the hub's [pool](network.md#the-pool) is in no
machine's queue until one claims it. The listing shows it after the entries,
as a row of their table with `pool` as its machine, and a CI job's row says
so. `queue start` and `queue cancel` take it by its space's number, and their
pickers offer it after the entries. A start `shoal stop` stopped stays out of the listing
until `shoal resume` offers it to the machines again.

A machine that is offline, or does not answer within 5 seconds, is listed as
unreachable, with why, after the entries. When the hub cannot be asked, the
listing names that and lists this machine's entries alone.
`shoal list` shows each queued agent in its space's row, or else after the
spaces, with its state. The space's `session` section shows its queued agent
under `queued`, and `--json` gives it as `queued`.

On a terminal, `shoal queue` picks a waiting entry or a pooled start. It then
starts it, an entry with or without attaching to the agent it starts, or
cancels it.

### The queue as JSON

`shoal queue --json` gives `entries`, each with its `machine` (`id` and
`name`, none on a machine in no network), `here` for this machine's, its
`repository` for another machine's, with the `origin` and `name` that
machine reports, and the `entry` itself. `unreachable` lists the machines
without a listing, each with its `error`, and `hub_unreachable` says why the
hub could not be asked. `pooled` lists the spaces of the starts that wait in
the hub's pool for a machine, and leaves out the stopped ones. A blocked
start includes `blockers` with each `target` and `reason`. `entries`
come in the order of the listing's groups.

Each `entry` gives:

- `kind`: `launch`, `restore`, `job`, `command` or `seed_build`;
- `space_id`, the space it starts its agent in, a workspace or a chat, once
  that space is recorded;
- for a restore, its stopped `execution`; for a job, its `job` with its run;
  for a command, its `command`;
- `blockers` while any remain, among them `its setup`, for the workspace it
  opens;
- `wait` for a waiting entry, with its `state`: `next`, `held`,
  `waits_for_update` or `blocked`. A held entry's `held_by` gives its
  `reason`:
  - `memory`, with `needed` bytes and the `left` bytes that the work ranked
    above it leaves, and `whole_machine` true where `needed` is all the
    machine's work may use, which a build's estimate passes,
  - `booked`, for the highest-ranked build that waits for memory, with
    `needed` and `left` as for `memory`, the Unix-seconds `at` it is
    booked to start by, absent while a running build of unknown length must
    end first, and the `beside` bytes that booking leaves beside it,
  - `behind_booking`, for a build ranked below the booked one, with the
    Unix-seconds `booked` of that booking and `ends`, when this build would
    end; each absent while unknown,
  - `behind_build`, for a heavy agent ranked at or below a build that waits
    for memory,
  - `reading`, with the `reading` admission could not take: `memory`,
    `work_memory` or `cpu`,
  - `pressure`, while memory is past its stop level or stalls past it,
  - `disk`, `max_heavy_agents`, `max_jobs`, `repository_limit` or `permits`,
  - `cpu`, with the `busy` and `level` percentages,
  - `upstream_limit`, with the `limit`, `rate_limited` or `exhausted`, the
    Unix-seconds `until`, the `model` and `upstream` it was met on when
    they are known, and the Unix-seconds `next_probe` when the daemon will
    probe it,
  - `moving`, while a move takes its space,
  - `hub`, for a restore whose start found the hub out of reach, until this
    machine reaches it,
  - `restoring_place`, for a restore whose start restarted the Rex server
    that held its agent's block, for up to 30 seconds while that block
    takes the restore over,
  - `recovery`, for an agent or a run that load or disk space stopped,
  - `oom_backoff`, for the restore of an agent the OOM killer ended `kills`
    times before it finished a turn, until the Unix-seconds `until`;
- `machine` in a held entry's `wait`, where memory, disk or a missing
  reading holds every heavy start on its machine, with that hold's `cause`:
  - `memory`, with the `used_percent` in use and, where the kernel reports
    stall, the `stall_percent` of the last minute some task stalled on
    memory and the `full_stall_percent` of the last 10 seconds every task
    did. `opens` holds the levels admission opens below, under the same
    names, and `stop` the `used_percent` and `stall_percent` at which work
    stops,
  - `native_memory`, with the `pressure` macOS reports, `warning` or
    `critical`, where that level decides,
  - `disk`, with the `path` and `free` bytes of the filesystem with the
    least, and the `opens` bytes at which admission opens again,
  - `reading`, with the memory `reading` admission could not take, `memory`
    or `work_memory`;
- for a waiting entry, its `rank`, with its `priority` and `tier`. For each it
  took from other work, `priority_from` or `tier_from` gives that work's space
  number or launch name in `from` and the `dependency`: `blocked`, `parent`,
  `thread`, `stacked`, `lease` or `serves`. A seed build takes its priority
  and tier with `serves` from the work that starts from its seed. One that no
  waiting work needs has `last` set to `seed_build`, which puts it after
  every priority.

`running` lists the commands, seed builds and CI jobs each machine runs, each
with its `reservation`, its `holds` and `reserves` bytes and the `counted_at`
it reads, whose `by` is `prediction` with the earlier `runs` it read,
`estimate`, `jobs` with their number, or `agent_start`, its predicted `end`,
either `{"state": "by", "at": <Unix seconds>}` or `{"state": "paused"}` and
absent where it has no predicted end, and for another machine's, that
`machine`. `loads` gives each listed machine's
`memory`, as [What holds the memory](#what-holds-the-memory) shows it: the
`total`, `available` and `below_warning` bytes of RAM at its
`warning_percent`, the `swap_covered` margins, the `outside` memory and its
`outside_margin`, the `limit_unused` bytes under the work's limit where they
decide, the `unused` bytes, the `bookings` (`starting_agents` at `agent_start`
bytes each, `jobs`, `builds` and pooled `margins`), and the `left` and `short`
bytes. Its `used` lists the machine's steps of the last day, oldest first,
each with its start `at`, its `cpu_busy_percent`, and its
`memory_used_percent` and `memory_peak_percent`, each absent where no reading
spans the step.

`shoal list --json` stays a list of workspaces.

## Start or cancel an entry

`shoal queue start` starts a waiting entry now, regardless of the limits, as
`--now` does. It takes the entry's ID or its space's selector or ID.
For example, `shoal queue start s.` starts the current space's entry.
A space selects its agent's launch or restore, or else its only entry; a space with
several other entries, such as commands, is refused. It selects among the
entries the caller acts on, as [Scope](#scope) says. An entry of another machine starts there, through the hub. It also restores an idle agent that waits for an update. An entry
already starting is left to start, and the command reports it. It refuses:

- a launch that something still blocks, such as the work whose branch it
  builds on, its setup or the hub's pool,
- a restore whose agent's processes have not stopped yet.

With `--attach` on a terminal, it then waits for the session the agent runs
in, and attaches to it as `shoal attach` does. It waits up to ten minutes,
since setup comes first. Only a launch or a restore starts an agent to attach.
For another machine's entry, the machine that runs its space waits until the
start resolves, and the command then attaches to the agent through it. A start
that fails there fails the command with its error. An entry whose space that
machine has not recorded yet, such as a chat's launch before it starts, is
refused.

Given the number or ID of a space that waits in the hub's pool, `shoal queue
start` has the hub grant its start or CI job now to the machine `--machine`
names, or else to the one its placement picks, as [The pool](network.md#the-pool)
says. A CI job goes only to a machine whose runner takes it, and a named
machine whose runner does not is refused. That machine starts the start or
job regardless of its limits. The command answers with the space and its
number once that machine recorded it, and a CI job keeps both while it runs.
Where the machine is offline, the command fails and the start or job stays
in the pool. `--machine` applies to no other entry, and `--attach` to no
pooled start.

`shoal queue cancel` removes a waiting entry, of this machine or, through
the hub, of another. It selects the entry as `queue start` does. Given the
number or ID of a space that waits in the hub's pool, it takes the start out
of the pool. Once a machine claimed the start, it refuses it, and `shoal rm`
removes the space. A cancelled restore stops the
waiting wrapper as `shoal stop` does, and leaves the agent for
`shoal resume`. A cancelled command exits, naming the cancel. A cancelled
seed build frees its task space's number and waits for the next check. `shoal stop` of a space also cancels the
commands waiting to run there. `shoal rm` also removes a waiting launch by its
ID. A starting entry belongs to its workspace.

### Scope

Every caller sees every entry. A scoped caller cancels the entries its scope
reaches:

- those of the spaces below its own,
- the commands its own `shoal run` queued, but not its own agent's launches
  and restores,
- a CI job's, through the spaces its run is for,
- a new space's launch, through the parent it goes below.

A scoped caller starts an entry its scope reaches as its
[`skip_queue` permission](modes.md#permitted-actions) allows. Its daemon checks
the scope before it asks for approval, so an entry out of reach asks nothing.
For an entry on another machine or a start in the hub's pool, the CLI asks
the caller's daemon for approval first. The machine that holds the entry
checks the caller's scope.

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

Waiting entries start by priority, highest first, and a [seed
build](#commands-and-seed-builds) just ahead of the first entry that needs
it. A space's priority, from 0 to 100,
is:

1. the one set on it,
2. else the highest its issues' labels map to under `[priority.labels]`,
3. else 50.

A queued launch has the priority it was queued with, or else the highest its
issue's labels map to, until its space exists.

Within a priority, work fewer machines could run starts first. A start that
waits in the hub's [pool](network.md#the-pool) counts the joined machines that
can run it, by what each last reported, and an entry of this machine's
counts one. So a machine takes a pooled start only it can run before one
another machine could take. Then entries start by [tier](#tiers), and within
a tier by the [rules below](#within-a-tier).

### Tiers

Tiers start highest first:

1. `checking`: CI jobs on PRs and on the default branch.
2. `finishing`: the agents of a space with an open PR out of draft that it
   opened or was assigned. Shoal counts a PR once its watch or poll has read
   it. A draft PR and a [ready mark](completion.md#ready-for-review) give no
   tier.
3. `started`: restores of agents that have worked in their space.
4. `new`: other launches and CI jobs.
5. `conflicting`: CI jobs on a PR head whose merge conflict with its base
   Shoal reported, since the PR must be rebased before it merges.

An entry keeps its tier however long it waits. Only the work that waits on it
raises it, as [below](#rank-taken-from-other-work). The spaces a `conflicting`
job serves give it only their priority. Shoal ranks only the jobs its own
[runner](ci.md#runner) takes.

### Within a tier

Within a tier, entries start in this order:

1. A launch of a new workspace whose issue shares fewer areas with the
   workspaces of its repository.
2. The space with the larger share of its plan steps done.
3. The space created earliest.
4. A CI job ahead of an agent of the same space.
5. The entry that arrived first. A `shoal run` command that runs again after
   a stop arrived with its first request. Within one CI run, its jobs that
   carry `shoal` and not `docker` take the run's earliest places, and its
   other jobs the rest.

An area is a label with the
[`[issue] area_prefix`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#issues).
A workspace holds the areas of its assigned issues and PRs until it is
removed. A chat holds none.

### Rank taken from other work

Work that other work waits on takes that work's priority and tier where they
are higher. It takes each on its own, through any chain of waits. Work waits
on:

- what blocks a queued launch or a space's progress: for an issue, the spaces
  working on it; for a PR, the spaces that opened or were assigned it; for a CI
  run, its queued jobs and those of its workflow on the default branch;
- a workspace's children;
- the holder of a thread another space opened that waits;
- the workspace a stacked one builds on;
- the spaces holding a lease another space queues for.

A seed build takes the priority and tier of the first waiting entry that
starts from its seed, and nothing else's.

A chat passes its children only a priority of its own: one set on it, from its
issues' labels, or passed down to it. Its children otherwise compete with
every other worker.

A CI job ranks with the highest-ranked space its run links: a space that
links the run itself, links the run's PR or works on the run's branch. A
workspace whose PR merged links its merge's runs on the default branch under
[`[pr] watch_merge_runs`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs),
so their jobs rank with it. A job takes that space's priority even when it
is below 50, except that a job on the default branch keeps at least 50.

`shoal queue` shows each waiting entry's priority and tier. For each it took
from waiting work, it shows that work and why, as in `priority urgent (from 7,
its parent), finishing (from 12, blocked on this)`. It then shows each area a
launch shares with the spaces holding it, as in `sharing area/daemon: 12, 15;
area/cli: 3`. A seed build that no waiting work needs shows `after every
priority, as a seed build no waiting work needs` instead.
