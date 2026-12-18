# Configured commands

This file says what `shoal run`, `shoal edit` and the other configured commands
do.

## Run a command

```sh
shoal run -- cargo test                  # Any command, in the current workspace
shoal run check --workspace 3 -- --quiet # A configured command, with extra arguments
shoal run                                # List the configured commands
```

`shoal run -- <command> <arguments>` runs any command in a workspace.
`shoal run <name>` runs a configured command, a
[`[commands]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#commands)
entry, and appends the arguments after `--`. A configured command runs only
through `shoal run`, even where a built-in command has the same name. An unknown
top-level command, such as `shoal check`, runs nothing and prints a line that
points to `shoal run <name>`.

Without `--workspace`, Shoal selects the [worktree containing your
directory](workspaces.md#select-a-space). From `child/crates/api`,
`shoal run -- pwd` prints that directory. A configured command uses the
child's definition and runs at the child's root. If the child lacks the
command, the run fails. Selecting a different workspace starts either
kind of command at that workspace's root. Outside managed worktrees, a
terminal picker offers workspaces that define the named command.

Bare `shoal run` lists each command in effect with its argument array and the
configuration layer it comes from. Outside a managed workspace it lists only the
global commands and the built-in defaults.

## Execution

A configured command runs as an arbitrary `shoal run` command does. It keeps
terminal input and output, the workspace's scope, its reserved-port variables
and its exit status. Shoal resolves `{diff_base}` only when the command uses it,
through the same daemon lookup as [`shoal diff`](branches.md#diff). When that
lookup fails, the command does not start.

A command, `shoal merge` or `shoal unmerge` can start while an operation holds
its workspace and will return it to ready on its own, such as the update an
agent's start makes. The command waits for that operation to end and then runs.
When the operation leaves the workspace failed, Shoal refuses the command as not
ready. A workspace that is being set up or removed refuses the command at once.

## Runs apart from their caller

An agent's `shoal run` command in its own workspace belongs to that
workspace, not to the agent.
Shoal hands the run to a runner it starts outside the agent's process tree,
with the caller's directory and environment. The `shoal run` process
then follows the run: it prints the run's output and exits with its exit
code. The run's standard output and standard error also go to files of their
own in the workspace's temporary directory, and the process copies each to
its own stream.

These end a run:

- an interrupt or the end of the following `shoal run` process;
- [`shoal queue cancel`](queue.md) of a run that waits;
- `shoal stop` of the space, by the user or a coordinator;
- `shoal done` and the space's removal.

When Shoal stops the space's agent for sleep, to make room or for memory
pressure, its runs go on waiting or running, with their place in the queue.
The `shoal run` processes the agent started end with the agent, and end
nothing. When a run ends and no `shoal run` process follows it, Shoal sends
the space's agent an update with the command, its exit code, how long it ran
and the files that hold its output. The update restores an asleep agent. An
agent stopped while it was idle also receives the result of a run that ended
after its turn, which a following process received but the agent did not
read.

When the space [moves to another machine](network.md#hand-over) as its
machine hands its work over, or the hub takes it over, each run that waits or
runs goes with it, with the variables you set that the other machine can use.
The other machine queues the run at its first arrival once the space's
worktree is ready there, and a run that ran starts over. Its result reaches
the agent there as an update. When the space stays, each run the hand-over's
stop ended reports its result to the agent here.

A run stays attached, in the caller's process tree and ending with it:

- with `--attached`;
- from a process outside every agent's process tree, such as your shell, a
  hook or a CI job's step, which no stop of Shoal's ends;
- in a workspace other than the agent's own, such as a child's, whose agent
  would otherwise receive the result;
- when standard input may carry input, such as a terminal, a pipe or a file,
  since the command may read it;
- inside an admitted command, which shares its admission;
- for a command line that is not valid Unicode.

An attached run sends no update. `shoal edit` runs its editor attached.

## Commands that run long

A command that has run three times its expected duration, and at least 5
minutes beyond it, sends the space's agent one alert, attached or not. The
alert names the command, its expected duration and how long it has run, and
wakes an asleep agent. The time leaves out the command's pauses. The alert
names the run's queue entry, so runs of one command can be told apart. Shoal
leaves the command running. To stop it, end the `shoal run` process that
follows it. A run that no process follows, such as one kept while Shoal
stopped the agent, ends only as [Runs apart from their
caller](#runs-apart-from-their-caller) lists. A command whose
runs set no expected duration sends no alert. The
[design](../design/queue.md#commands-that-run-long) gives the rule.

## Waiting for memory

`shoal run <name>` and `shoal run -- <command>` wait until the memory the
command's earlier runs used is free, so the builds and tests on a machine take
turns instead of running it out of memory together. The
[agent queue](queue.md#commands-and-seed-builds) admits the command at that
estimate. Meanwhile `shoal queue` lists it and the command prints what it
waits for, such as
`waits for memory: needs 12.0 GiB, 7.0 GiB left; estimate 12.0 GiB: 9.0 GiB from its family's runs, 3.0 GiB margin from its own errors`.
A command whose estimate passes what the machine's work may use waits for
that instead, and says it needs the whole machine.
`--now` runs it at once, as the space's
[`skip_queue` permission](modes.md#permitted-actions) allows. It starts only the
first run at once: a run that protection stopped waits for healthy readings all
the same. A run started at once, by `--now` or
[`shoal queue start`](queue.md), keeps its memory from higher-ranked work, and
only protection stops it. A configured `edit` command waits like any other;
`shoal edit` with `$VISUAL` or `$EDITOR` does not wait.

A `shoal run` inside an admitted command, such as one a configured script
runs, starts at once, since the enclosing run's admission counts it. An
interrupt or the end of the terminal's session ends a command that waits.

A configured command's runs share one estimate under its name, whatever
arguments follow it, so `shoal run test -- -p foo` counts at what
`shoal run test` used. Define a second entry to keep them apart. The estimate of
`shoal run -- <command>` goes by its exact arguments. An estimate is a central
prediction plus a margin in bytes for how far the command's predictions
missed, as for a [CI job](ci.md#job-admission). Arguments that have never
run predict the median of their family's runs, the runs of the same program
and words before the first option, such as every `cargo nextest run -E …`. A command without
such runs predicts the median of the repository's commands. The margin reads
the command's own errors once it has 10, else its family's, else its
repository's. A command without an estimate counts at what a starting agent
counts at, and never starts ahead of a CI job, command or seed build that
waits ranked above it. The
[design](../design/queue.md#expected-memory-of-a-command) says why. A waiting
command's message names its estimate, its margin, and whose runs and errors
set them. Each run adds a `Command ran` entry to the space's [log](log.md) with
its peak memory, how long it ran and the estimate it waited for.

A run that Shoal stopped names why in that entry, and in its `stop` with
`--json`:

- `protection`: [protection](load.md) stopped it, for the reading that passed
  its stop level, as the [log](log.md#entries) prints it;
- `displaced`: higher-ranked work took its memory where a pause could not
  free it. The entry names that work's kind, a CI job, a command, a seed
  build or an agent, and its space where it has one;
- `long_pause`: its pause outlasted its limit.

A run that the user or its caller stopped, such as with `shoal stop` or
Ctrl-C, names no cause.

Under memory pressure, [protection](load.md) stops work in the reverse of the
queue's rank. At one priority and tier, it stops commands holding memory after
idle agents and before working ones: the newest first, or, once memory in use
passes its stop level, the one whose stop loses least work. It leaves a
command predicted to end soon to end, where the machine's
[margin](load.md#overruns) lets it, and may pause one instead, which prints
`paused for critical memory pressure; resumes once it fits`. A stopped command
prints
`stopped for critical memory pressure at <time>; runs again once it fits`,
waits for healthy readings and its memory, and runs again, so its caller sees
a slow command rather than a failure. Build tools such as Cargo keep what they
finished, so the rerun redoes only what was being built. The stop raises the
command's estimate above what the stopped run reached, so it runs again only
where that much fits, however often it was stopped. Any stop of a run past its
estimate does the same, such as a pause past its limit or `shoal stop`.

A command that runs again after a stop keeps its place in the queue: it waits
ahead of the work of its tier that arrived after its first request, and
`shoal queue` counts its wait from that request.

A stopped command runs again only once Shoal has verified that no process of
the stopped run survives. Otherwise it exits non-zero, saying so, and
`shoal stop` stops what is left.

### Jobs at once

While memory protection reads memory, a command whose estimate is known runs
under a make jobserver of its own, which `MAKEFLAGS` and `CARGO_MAKEFLAGS`
name. Cargo and rustc follow it over their own `-j`. GNU make and GCC's LTO
follow it unless `-j` gives them a number of jobs, which they then run on
their own. Cargo, rustc, GNU make 4.4 and later, and Ninja 1.13 and later
can reach the jobserver by path even through scripts that close inherited
descriptors. Older GNU make needs the inherited descriptor.

The command starts with one job, so it waits only until one job fits,
and Shoal adds a job at a time while memory leaves room for it, highest
priority first, up to one on each core. As memory tightens, Shoal takes jobs
back as they end, and halves them at once when memory passes a warning. A
tool that reads no jobserver runs as many jobs as it chooses, and once its
runs show that, its command counts at its whole estimate. The
[design](../design/queue.md#concurrency) gives the rules.

### Paused commands

Work of a higher priority or tier can take a running command's memory, as
[Memory and rank](queue.md#memory-and-rank) says. Shoal then pauses the
command. On Linux with room on a swap on disk, it freezes the command's scope
and pushes its memory to swap. On macOS, it stops the command's process group
with `SIGSTOP`, so macOS compresses and swaps its memory. The command prints
`paused for higher-ranked work; resumes once it fits`, and `resumed` once it
fits again. Where a pause frees too little, such as on a machine with zram
swap, for a Linux command that runs in no scope of its own, or on a machine
whose recent pauses freed less than half of what the commands held, Shoal
stops the command instead, and it prints
`stopped for higher-ranked work at <time>; runs again once it fits`.

A command paused for ten minutes stops instead, and runs again once it fits,
since it may hold what the work it gave way to waits for, such as a file lock.
Where its earlier runs failed after a longer pause than any of them survived,
it stops once it was paused as long as that. A command whose paused runs
failed more often than its other runs' failure rate and chance explain, or
whose
[`[commands]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#commands)
entry sets `pause = false`, never pauses: it stops instead.
A paused command waits in [`shoal queue`](queue.md) for its resume, and
`shoal queue cancel` cancels it: it thaws, stops and runs no more. A stop of
any kind thaws a paused command first, so it ends as a running one does. A
paused command holds only what stays in RAM. A command that fails after a
pause, such as one whose own timeout ran out while it was frozen, runs again
as a stopped command does.

## Attest a CI check

A command that [`[ci.attest]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
names attests a CI check. `shoal run <name>` posts that attestation on HEAD
when the run:

- runs the command in full, without arguments after `--`, as the config
  defines it when Shoal admits the run;
- starts, once Shoal admits it, and ends at a committed HEAD, with no staged,
  unstaged or untracked change;
- exits with status 0;
- comes from a caller whose [`push` permission](modes.md#permitted-actions)
  is not `"deny"`, which leaves out the steps of a CI job.

Shoal posts it as the agent account, as the success status
`shoal/attest/<check>`, and posts nothing for a run that fails. A commit the
forge does not have yet gets it after the push: right after a push Shoal
makes, or at the next poll of a PR the space follows.
[Attested checks](ci.md#attested-checks) says how a CI job reads it.

## Agents are not commands

`shoal run <name>` runs only `[commands]` entries, even one named after an
agent. Such an entry runs as a plain command: it gets no agent prompts or exit
alerts, and `{prompt}` expands to an empty string. For an agent's name that no
entry defines, the error says to start the agent with `shoal start --in
[workspace] -a <name>`. [Agents](agents.md#launchers-and-trust) says how Shoal
launches them.

## Edit

`shoal edit [workspace] -- <arguments>` opens a workspace in an editor. It runs
the `edit` command, such as `edit = ["zed", "{path}"]`. Without one, it runs
`$VISUAL`, or else `$EDITOR`, split on whitespace, followed by the workspace path
and the arguments after `--`.

## Review commands

The `review` and `review-worktree`
[commands](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#commands)
run a review tool such as [tuicr](https://github.com/agavra/tuicr), which must be
on PATH.

`shoal run review` runs the `review` command, with the arguments after `--`.
`shoal review request` asks a reviewer agent for a
[local review](reviews.md#local-reviews) instead.

The `review` command reviews committed changes, so it leaves out the uncommitted
changes that `shoal diff` shows. `shoal run review-worktree [--workspace W]`
reviews those. The review tool keeps its own sessions, exports and forge access.
Export its feedback and hand it to your agent yourself, as
[tuicr's export documentation](https://github.com/agavra/tuicr/blob/main/docs/CLI.md#output-for-scripts-and-agents)
describes.
