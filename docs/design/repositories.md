# Repositories

`shoal-repositories` owns registrations, directory moves, contributions,
sync and build reuse. Other subsystems refer to the core repository record
but only this crate writes it. Ask the daemon about lifecycle reservations,
running work, trust and resource use before changing a directory.

## Identity and ownership

Match a [registration](../reference/repo.md#register-a-repository) by
normalized origin or canonical path. Use its stable ID for ownership.
Users can rename repositories and the hub can renumber them.

Record each repository's origin URL, so other machines' replicas match it
with their registrations of the same origin. Match every request, report and
placement that names another machine's origin against the recorded origins,
so both sides of a match read the same one, also after a clone's remote
changes. The checkout's Git config stays the source of truth for code that
acts on the checkout. Read the origin at registration and at the start of
each [sync](../reference/repo.md#default-branch-sync), before the fetch, so
a repository without a reachable remote still records it. Hold no
transaction while Git reads. Write the origin only when a read finds it
changed. A read that fails, times out or finds the checkout gone keeps it,
and a failed read never fails the sync. Before a report to the hub first
names the repositories, on each link to the hub and when the hub starts to
report its own, read every origin without fetching, giving up on each after
30 seconds. The hub also reads them when it accepts a member, without
waiting. Sharing a repository and exporting a space read the origins they
send first, so a remote added just before still counts. Until a read finds
the origin, the repository matches no other machine's.

The daemon reads the origins no registration holds yet once at startup,
before it serves requests or starts the hub, so a release that recorded no
origins leaves no reader to take a missing one for no remote. Startup gives
up on each read after 3 seconds, within the time a client waits for the
daemon, and logs it; a later pass records it.

An origin another machine sends selects the registration that records it
before one whose source has it, so a clone whose remote changed loses to
the registration that holds the origin now. A URL that a user names
matches a registration's source first and its recorded origin after, also
when it registers the repository, so a clone's new remote URL selects that
clone instead of cloning it again.

Resolve existing symlinks and parent components before reserving a new
directory atomically. Workspace cleanup owns the worktree alone. An
explicit checkout or workspace path can sit outside the repository
directory, so location alone proves neither ownership nor containment.

### Spotlight on macOS

On macOS, a root that Shoal creates is a link to `<parent>/.<name>.noindex`,
which holds its contents. Spotlight skips a directory by that name. It ignores
`.metadata_never_index` below a volume root, and its privacy list needs root,
so only the name keeps build output out of the index. The link keeps
`root_dir` the same path on every system.

Shoal uses an existing root as it finds it. Only `repo move` changes it.

## Stalled directories

A macOS access prompt can block even a metadata read indefinitely.
Probe new directories for write access and bound worktree inspections.
A timeout can also mean memory pressure. Report the observed failure
without assuming its cause.

Group stalled worktrees by parent path without another filesystem read.
Alert once and allow one recheck at a time. Until a check succeeds, skip
cleanup and output resets there. Block unattended removal of ancestors
and PR cleanup of a base with an inaccessible dependent. End the timeout
before installing outputs so it cannot interrupt a swap.

## Moving and removing

Change the registration state and record the operation in one transaction.
This closes admission to new work before any filesystem change. Include
worktrees that a space only holds. See the
[move](../../crates/shoal-repositories/specs/moves.qnt) and
[removal](../../crates/shoal-repositories/specs/removal.qnt) models.

A [move](../reference/repo.md#move-repositories-to-a-new-root) reserves
the worktrees and records the destination. After interruption, finish
updating paths and repairing Git links if the directory arrived. Otherwise
roll back, deleting only directories with the recorded identity. Account
for agents' trust entries and for spaces without a worktree that use the root
directly.

Bind [deletion](../reference/repo.md#delete-a-repository) to the confirmed
registration on each machine. Verify checkout identity and boundaries,
remove spaces through shared cleanup and delete the repository directory
only when empty. Resume from recorded progress. External worktrees need
explicit force and the same boundary checks. Automatic recovery cannot
supply that consent.

A start can read the repository's checkout before it requests a workspace.
If removal wins that race and the checkout disappears, report the removed
repository by ID so the caller can distinguish removal from a Git failure.
Report it too when the removal takes the workspace during its preparation.

## Contributions

Only a fresh contribution clone qualifies for unattended removal. Reusing
a registration must never put the user's checkout under that policy.
Keep the fork because it may predate the contribution or hold the only
copy of a branch.

Persist the [grace period](../reference/repo.md#remove-a-contribution)
and cancel it when work returns. A running contribution holds the clone
through its connection. Allow a minute after restart for reconnection.
Check for remaining work and record removal together under the creation
gates. Recheck before deleting on recovery. Withdraw if work appeared
before deletion began. Once files have gone, finish removal.

## Temporary directories

Key each space's `TMPDIR` by ID outside its worktree to avoid dirtying
Git or capturing scratch files in checkpoints. Mark the root's shared
`.tmp` with the state directory so another daemon leaves it alone.
Remove scratch data with its space and sweep orphans by record identity.

## Seed builds

Each [named cache](../reference/setup.md#caches) that warms has a seed of
its own, in `.seed/caches/NAME`. Its seed builds the local default branch
in a locked detached worktree. A copy cache publishes a snapshot of its
paths and private directory for new worktrees to clone privately. Sharing
a live output directory would let concurrent builds overwrite each other's
work. A shared cache's warming fills the one live directory, whose tool
addresses entries by content, so its snapshot keeps no outputs. A failed
seed is [machine news](coordination.md#machine-news), since every space
created there starts without its outputs, and creation can proceed without it.
A space that waited for the seed hears so itself.

Seeds warm, publish and fail apart, so one cache's refresh or failure
leaves the others' snapshots usable. Key their state, builds, waits, run
estimates and queue entries by repository and cache. A worktree takes
each cache's snapshot and keeps any path or private directory it already
has, so preparation never replaces a consumer's edits. Its private
directories leave with its worktree, and cleanup sweeps those whose
worktree has no record. Remove the single seed of earlier releases at
`.seed` itself, never build there.

A warming can reserve the whole machine. Refresh the image before taking
the build slot. Hold the slot through publication but take no Git or
snapshot lock into the queue. Use the latest tip and snapshots at
admission so a busy branch can make progress. If the jobs or exclusive
caches changed, ask again for the new resources.

Once admitted, try the Git gate and snapshot locks without waiting. On
contention, release admission, wait for the busy lock and let go of it
before rejoining the queue. Restart from checkout even if the second
checkout was blocked, since copying may have changed the outputs.
A recheck error leaves the commit eligible at the next refresh.

Release admission after the last step and container cleanup, before
publication waits for readers. Clone under a shared snapshot lock and
replace or delete under exclusive access. Keep one spare clone of the
current snapshot to shorten creation.

### Kept snapshots

Require matching commands, outputs, environment tracking policy and image
identity. Require matching `[env]` too unless the tool invalidates its own
outputs on environment changes. For example, changing `NODE_ENV` can change
the packages installed without leaving a record the next build will check.

Keep older snapshots with distinct preset inputs, such as lockfiles.
Discard snapshots whose commits are gone. Custom commands supply no input
list, so only the current snapshot survives. Prefer matching inputs, then
the fewest files changed, then the newest snapshot. Compare actual tips
because a branch can change dependencies after it forks.

### Seed waits

[Queue admission](queue.md#work-that-waits-for-its-caches) waits when a
pending build matches the required inputs and no compatible snapshot
does. Compute Git diffs outside ranking. Wait for the decision, allow work
on lookup failure and invalidate decisions when builds or snapshots change.
Check again against the new worktree's HEAD. A held worktree uses the best
available snapshot immediately because its agent works elsewhere. So does
the worktree of a [claimed CI job](queue.md#work-that-waits-for-its-caches).

A build can run for longer than the user will wait. When they ask to start
an agent at once, take the best available snapshot even while its worktree
already waits. A slower first build is the cost they chose.

The preparation worker waits for worktree creation without the ordinary
request timeout. Timing out would make it report a failure and end the
preparation while the daemon still waits for a seed. Cancelling a preparation
during creation wakes the wait. The creator takes the best available
snapshots for a later setup and the worker stops before running setup.
Only the current preparation's cancellation counts, so a retry can wait
for a seed again.

A preparation's patience counts from when it starts to wait, in memory. A
daemon restart prepares the worktree anew, so its patience starts over.

### Spaces that only read

A reviewer, auditor or planner reads code without building it, yet a
seed build can wait for disk or memory far longer than its review takes.
Decide once, from the mode, whether a new worktree needs build outputs, and
record the answer with its pending plan, which ranking and preparation
read. Hub placement reads the same mode setting from each machine's
report. A read-only start then never waits for a build, promotes one or
favours a warmer machine. Skipping setup or a
detached HEAD shows nothing about how the agent works, so neither decides.

### Outputs a command takes

A command can name a copy cache its worktree lacks, because the cache
warmed after the worktree began. Between admission and start, once no other
command runs in the worktree, clone the snapshot a new worktree would
choose. Install only where nothing exists: the worktree's own outputs are
newer to its owner than any seed. A failure leaves the command to start cold.

The worktree's owner may save files meanwhile. Stage the clones first, as an
output reset does, then reserve the workspace and only then list the files that
differ from the seed's commit, uncommitted edits included. Date those before the
outputs arrive, so an interruption can only cause extra rebuilding.

Date the unchanged files back to the seed's times only in a worktree without
any other output. Another tool's outputs may be older than a file's last
change, and dating that file back would hide the change from the tool. Git
cannot tell an output from another untracked file, such as a copied `.env`,
so any of them keeps the times. The cost is that tools which judge by times
rebuild what they took.

### Warmings that need other caches

A warming that needs a copy cache starts from a fresh clone of that cache's
current snapshot, without its own earlier outputs. Build tools judge
outputs by file times, and one worktree's times cannot suit outputs from
two commits. Keeping the earlier ones could publish stale results. Check
out tracked files again once the clones are in place, since Git may track
files inside an output.

Record in a snapshot which snapshots its warming started from, and warm again
when any of them changed. A warming can start before one it needs, as when its
patience ends or that one fails, and then holds or lacks outputs that the
retry must bring.

### Seeds in an image

A machine keeps one seed per warmed cache. Build in the configured image
where the runner handles that repository's container jobs. A host build
can link different libraries. Match image IDs because tags can move.
When runner availability is uncertain, keep the snapshot and defer the
build to avoid rebuilding twice.

A container can outlive the runtime CLI. Record its API before starting
it and clear the record only on confirmed removal. Retry under the seed
gate and keep admission while it could still write. Recover before the
first build wait, move or deletion. A `seed_failed` alert identifies the
container, API and record. Give up the record only if the runtime is
permanently gone. See the
[container model](../../crates/shoal-repositories/specs/seedContainers.qnt).

The container cannot ask the push gate for permission. Mount read-only
system Git config that redirects pushes to a nonexistent repository.
Mount Cargo sources at stable paths for fingerprint reuse. Give fork jobs
a private writable copy so they cannot poison trusted builds. Treat failed
fork lookups as untrusted.

### Resetting outputs

Cloning into an existing workspace can hide changes older than the build.
Before installing outputs, advance times on changed files, local edits,
new unignored paths, files the seed modified and containing directories.
Restore seed times on unchanged tracked paths only after installation, and
never on a path that changed after Shoal began to list the changes. Tell by
its change time, which programs cannot set.
An interruption can then cause extra rebuilding without masking edits.

A reset requires compatible settings and untracked outputs on the same
filesystem. Ordinary builds may use installed packages without reinstalling
them. Install scripts can generate code in `node_modules` from any project
file, such as a database schema. When a reset includes `node_modules`,
Shoal skips the workspace if Git reports any change outside the outputs
since the seed commit. Shoal checks during planning and again before
installation.
Shoal skips changed symbolic links, changed submodules and untracked nested
repositories because updating a link or directory time cannot invalidate
artifacts built from its contents.

Manual cleanup, its previews and [disk protection](protection.md#disk-cleanup)
check for registered [`shoal run` commands](execution.md#commands-that-wait-for-memory)
in every space working in that worktree. Read access from another worktree
does not extend protection to this one. A queued run has no execution yet.
A CI job's steps build without `shoal run`, so its claim protects its worktree
until the job ends. Otherwise a swap could take files from under a running
compiler or linker.
Agents and terminals can stay open. Shoal skips the process scan because
a persistent shell can keep its working directory in the tree indefinitely.
Other commands outside `shoal run` receive no protection from output resets.

Stage a private clone, reserve the worktree and recheck executions in
the same short store write that swaps outputs. Move old outputs outside
checkpoint reach. Journal the swap before purging staging. Retry cleanup
under both reset and snapshot locks. After a crash between renames, a
[named reset](../reference/removal.md#build-outputs) restores missing
outputs. The [reset model](../../crates/shoal-repositories/specs/diskResets.qnt)
checks both orders of execution registration and installation, and a claimed
CI job.

## Build tool presets

Seed only outputs that survive relocation. Cargo needs stable compiler
options and relative output paths to reuse incremental work. Its wrappers
map paths for workspace crates, including Clippy, leaving dependencies and
target queries alone. An explicit wrapper in `[env]` takes precedence.
Xcode embeds absolute paths in DerivedData, so share reusable caches
instead.

## Shared caches

Share only content-addressed caches or tools that lock entries. A cache
whose tool does neither uses `access = "copy"`, which gives every worktree
a private directory. Empty shared caches only while the repository has no
tracked execution or seed build.
Serialize the move to trash with execution registration. Recheck owner,
names, device and inodes against the plan. Delete only planned batches
and the new batch. Later passes can reclaim interrupted batches.

## Superseded CI

With `ci.cancel_superseded`, a successful sync can cancel older unfinished
default branch runs once the same workflow has a run on the tip. Require
ancestry in the fetched history. A newer push may have reached the forge
since the fetch.
