# Run commands

## Run a command

```sh
shoal run                         # List commands and where they come from
shoal run -- pwd                  # Keep this directory inside the worktree
shoal run test -- --help          # Append arguments to a configured test command
```

A named [command](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#commands)
runs at the root of the [selected worktree](workspaces.md#select-a-space).
Inside a child, Shoal uses that child's definitions. Selecting another
workspace with `--workspace` starts either form at its root. Outside
worktrees the listing shows global commands and built-in defaults.

The command gets workspace scope and reserved port variables. Shoal resolves
`{diff_base}` through [shoal diff](branches.md#diff) when needed. A failed
lookup prevents launch.

## Waiting for memory

**A command may run more than once.** Check that repeating partial work is
safe. Use `shoal queue` to see why a command waits and `shoal log` for its
peak memory, duration and estimate.

Configured runs share an estimate by name even when trailing arguments
differ. Give expensive variants separate names. Shoal keeps whether a
configured run had arguments, not what they were. Arbitrary runs use their
exact arguments. New commands can borrow estimates from similar commands
or the repository. The wait message identifies the prediction and margin.
A run inside an admitted command shares that admission and its [exclusive
caches](setup.md#exclusive-caches).

`--now` bypasses the first wait subject to [skip_queue](modes.md#permitted-actions),
but fails while another command holds an exclusive cache it needs.
Higher-ranked work cannot displace that run, but [protection](load.md)
can still stop it. A retry waits for room.

| Stop in the log | What happens |
| --- | --- |
| `protection` | After memory pressure the command waits for recovery and a larger estimate to fit. |
| `displaced` | Higher-ranked work needed memory that pausing could not free. |
| `long_pause` | A pause reached its limit, so the command restarts when it fits. |

A command whose entry [names caches](setup.md#cache-requirements) may first
wait for them to warm. Before it starts, its worktree takes the warmed
outputs of each copy cache it has none of. It also waits for its turn at an
[exclusive cache](setup.md#exclusive-caches).

Retries keep the original queue position. If Shoal cannot verify the old
processes ended, the command exits nonzero. Inspect the reported processes
and use [shoal stop](load.md#shoal-stop) to stop what remains.

### Jobs at once

When memory protection has readings and a command has an estimate, a
jobserver can start it with one job and add jobs as memory allows. Cargo
and rustc follow the jobserver. An explicit numeric `-j` can override it
for GNU make or GCC LTO. Tools that ignore it may end up waiting for their
full estimate. See [concurrency](../design/queue.md#concurrency).

### Paused commands

Higher-ranked work can pause a command and let it continue once memory
is free. Linux needs a suitable scope and disk swap. macOS suspends the
process group. Where pausing frees too little, Shoal stops the command.

A pause lasts at most ten minutes and can end sooner based on prior
failures. A command that fails after a pause can run again from the start.
Set `pause = false` on a configured command that cannot tolerate freezing.
It can still stop and retry. Use `shoal queue cancel` on a paused entry to
thaw and stop it without a retry.

### Waits between commands

Two commands can contend for one lock, such as Cargo's build directory
lock in one workspace. On Linux, Shoal reads the kernel's lock table every
five seconds and finds each command blocked on a lock another command
holds. The holder then ranks at least as high as the commands waiting for
it, so work they outrank cannot pause it. Shoal counts a waiting command
at the memory it holds until its holders are predicted to end. A command
blocked on a paused holder gives way first, so the holder resumes, ends and
releases the lock. The wait ends at the first look that no longer shows
it, and with either command.

Without a lock table, as on macOS, Shoal only suspects a wait: a command
used no CPU time while a command of its workspace stayed paused. It then
probes the guess, ranking the paused command with the stalled one so that
it resumes. If the stalled command moves, the resumed one keeps that rank
for the rest of the suspicion. If the resumed command stays idle for 30
seconds while the stalled one stays still, the guess goes. No suspicion
lasts longer than five minutes, and the pair then rests as long.

Shoal logs each wait it finds or suspects, each probe and how it ended,
and commands that wait for each other.

## Runs apart from their caller

An agent running a command in its own workspace can leave it running
between turns. A workspace runner stores stdout and stderr separately in
the workspace temporary directory. The following `shoal run` process
prints both streams and returns the exit status.

If Shoal puts the agent to sleep or stops it for pressure, the run can
continue. Its runner is no [leftover](daemon.md#what-belongs-to-a-space), so
`shoal stop --leftovers` leaves it running. An unattended result reaches the
agent as an update with the exit status and output paths. The result survives
a daemon restart or a full disk. A runner that is killed before its command
ends leaves no result. The run then ends without one: the following
`shoal run` says so and exits with 1. On [hand-over](network.md#hand-over) the
destination queues the command at its original arrival. A running command
starts over there.

Use `--attached` to tie the command to its caller. Runs also stay attached
outside an agent's process tree, in another workspace, inside an admitted
command, with non-Unicode arguments or when stdin may carry input,
including a terminal, pipe or file. Attached runs send no update.

Interrupt the following process to end a run. Cancel a waiting entry with
`shoal queue cancel`. Stopping the space, marking it done or removing it
also ends its runs.

## Commands that run long

A command with a duration estimate alerts the agent once after reaching
both three times the estimate and five minutes beyond it. Pauses do not
count. The alert identifies the queue entry and leaves the command running.

## Attest a CI check

To attest a [configured check](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci),
run the full named command without extra arguments. Start and finish at
the same committed HEAD with no staged, unstaged or untracked changes.
The command must exit successfully and the caller's [push permission](modes.md#permitted-actions)
must allow at least a proposal. CI steps cannot attest.

Shoal posts `shoal/attest/<check>` as the agent account. If the forge
lacks the commit, push that same commit. Shoal can post after its own
push or on the next watched PR poll. See [attested checks](ci.md#attested-checks).

## Agents are not commands

A command named after an agent runs without agent prompts or exit alerts.
Use `shoal start --in 3 -a codex` to launch an agent in workspace 3.

## Edit

`shoal edit` runs the configured `edit` command attached. Otherwise it uses
`$VISUAL` or `$EDITOR` with the workspace path and any arguments after
`--`. Only a configured editor waits for memory.

Outside a worktree and without a workspace, `shoal edit` picks a worktree on
a terminal from the list `shoal cd` offers, by the spaces with access to it.
It opens that worktree as the picked space, whose `edit` command gets the
worktree's directory name, branch and path for `{workspace}`, `{branch}` and
`{path}`. A command with `{diff_base}` works only in a space's own worktree.

A worktree opened through a chat, or through your own access as `s0 user` in
`shoal worktree ls`, opens in its own directory with the `edit` command and `[env]` of the
repository's checkout. Shoal does not track that editor, and it does not wait
for memory.

## Review commands

Use `shoal run review` for committed changes and `shoal run review-worktree`
for uncommitted changes with the configured review tool. For an agent
review use [shoal review request](reviews.md#local-reviews).
