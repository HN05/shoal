# Repositories

This file covers `shoal-repositories`: registered repositories and their
directories, contributions, seed builds, presets and shared caches.
[Repositories](../reference/repo.md) says what the `repo` commands and
`shoal contribute` do, and [setup](../reference/setup.md) how seeds, presets,
shared caches and temporary directories work; this file gives the reasons.

## Records

The registered repositories are a record kind of core, since the tables and
records of other subsystems refer to them, and only `shoal-repositories`
writes them, as [live state](daemon.md#live-state) says. Removing a
repository removes what refers to it.

Each repository records where it stands: registered, moving or removing.
Other subsystems read that state to refuse new work in a repository whose
directory moves or that is being removed. The repository's state changes in
the transaction that starts or ends the operation of its move or removal,
which records the step that runs.

A contribution's grace period is a record too. Each sweep pass claims the
periods of the contributions it still finds left alone, and ends the rest.

## Repository directories

Every repository owns a directory in `machine.root_dir`. Its workspaces go
there by default, and a URL clone lives there as `.checkout`, a name no
workspace can take. So worktrees are grouped per repository, never nested in a
checkout, and lie outside the state directory. A root inside the state
directory, a checkout or a recorded repository directory is refused.

Repository roots and explicit workspace paths resolve existing symlinks and
lexical `..` before their boundary checks and creation, even when trailing
components are missing. The checks thus see the directory that creation
writes.

The daemon reserves each directory atomically and never reuses it. Cleanup
owns a worktree, never its parent.

An explicit workspace path changes where one creation goes. The repository
directory stays as it was. A checkout registered in place at
`~/shoal/<name>/<anything>` adopts that directory.

### Spotlight on macOS

On macOS, a root that Shoal creates is a link to `<parent>/.<name>.noindex`,
which holds its contents. Spotlight skips a directory by that name. It ignores
`.metadata_never_index` below a volume root, and its privacy list needs root,
so only the name keeps build output out of the index. The link keeps
`root_dir` the same path on every system.

Shoal uses an existing root as it finds it. Only `repo move` changes it.

## Registration

Registration is idempotent. It matches a registration by normalized origin
URL, then by canonical path. It never fetches.

Each repository has a stable ID apart from its display name, so a rename
changes no record that refers to it. A selector keeps the caller's argument
beside its canonical path. [Select a repository](../reference/repo.md#select-a-repository)
says which match wins.

### Numbers

A repository's number selects it as briefly as a space's, since a name can
be long to type. A selector made only of digits is always a number, so a
name never is one, and no repository takes a name of digits or of a
selector's shape.

## File access that waits

### Writing a new directory

Before registration, workspace creation or an export writes a directory, the
daemon creates a file there itself, under a time limit. The daemon's file
access can differ from the terminal's. On macOS, opening a file on a volume
the daemon lacks access to can wait for a permission prompt no one sees.

### Waits in a worktree

File access in a worktree can wait without end. While macOS waits for an
answer to a privacy prompt, for any process, every new process that opens a
file in the protected location waits too. It waits until someone answers the
prompt or the kernel interrupts it with `Interrupted system call`. Each Git
the daemon starts there waits the same way.

Shoal cannot end the wait. It keeps the wait from holding up unrelated work,
wherever the worktree is and whichever permission it waits on.

The daemon's own reads in a worktree can wait too, such as reading its
ownership marker or whether it exists. No time limit interrupts a read that
waits in the kernel. So requests and sweeps read worktree files on the
blocking pool, where a read holds no runtime thread and a check's time limit
ends the wait for it.

### Stalled directories

The daemon's checks of a worktree run under a time limit and report what they
could not read. They include the startup audit and its recheck, the sweep's
branch observation and cleanup checks, the Git reads of a space's overview and sections, and
the reads of a checkout's or worktree's config file, which every command that
resolves settings waits on.

A check that runs out of time or is interrupted marks the directory that
holds the worktree as stalled. The daemon reports it once as an alert, and in
`shoal status` outside a space until a check there finishes. Heavy memory pressure can slow a
check that much with no prompt waiting. So the report says the check timed
out, and names a prompt as a possible cause only on macOS.

The stalled directory comes from the path alone, since reading the filesystem
could stall too. It groups a repository's workspaces, which a prompt for their
location holds up together.

Checks skip a stalled directory until a recheck is due, and while another
check rechecks it. So each sweep rechecks it once. Work that must not act on
what it cannot read waits for the directory:

- Disk protection skips stalled directories when it plans output resets.
  The time limit covers each workspace inspection, including measurement.
  It ends before installation so a timeout cannot interrupt a swap.
- The sweep's cleanup phases skip a workspace or checkout in a stalled
  directory. When a recheck is due, they read its HEAD themselves, since
  branch observation left nothing there for them to read.
- An unattended removal, deleted-worktree cleanup included, is refused while
  a workspace below it is in a stalled directory.
- PR cleanup skips a base while a workspace stacked on it is in one.

### Listings and pickers

Listings read HEAD for review marks under one short limit for the whole list,
and skip stalled directories, leaving staleness unknown. So `shoal attach` and
`shoal list` answer from the daemon's state.

Repository pickers start Git only to tell apart repositories that share a
name. They read those origins at once, under a short limit. A repository whose
origin they cannot read shows its recorded source.

A request that matches this machine's repositories with other machines' by
origin, such as `shoal repo ls`, the start picker or a scoped caller's view of
the hub's repositories, reads those origins at once under the same short
limit. A repository whose origin it cannot read matches no other machine's.

## Moving the root

A repository directory moves only whole, into a new `root_dir`, while nothing
runs in it or uses it. Checkouts and workspaces outside it stay where they
are.

The daemon reserves the directory's workspaces and records the move before
anything moves. Then it switches the records and repairs Git's worktree links.
So a daemon that stopped during a move finishes it once the directory has
arrived, and rolls it back otherwise. A rollback deletes only directories that
carry their recorded identity. The move verifies, repairs and records every
worktree of the repository, whether a space works in it or only holds it. A busy
held worktree refuses the move, and no lifecycle operation starts on any
worktree of a moving repository.
`crates/shoal-repositories/specs` models the move and the removal in Quint,
across crashes and directories that go or change underneath them.

`repo move` stops the commands and agents running there as `shoal stop` does.
It queues the agents' restores for after the move, since a stop keeps
sessions, which resume by ID from any directory. The daemon carries the
agents' trust entries to the new paths.

### Chats without a repository

The chats without a repository run in `root_dir`, so they go with the root.
Their agents stop the same way. Their temporary directories, attached files and
kept session files move into the directory that holds the repositories. Their
records name the configured root, which is that directory or links to it. So
a root that becomes a link is empty once they have moved.

## Removing a repository

`repo rm` binds its confirmation to each machine's resolved registration, by
the ID that machine gives it. So a confirmation never removes a repository the
user did not see listed.

The removal verifies the checkout's identity and boundaries before it deletes
the checkout. It removes the repository directory only once that is empty. It
removes every workspace through the shared removal path. It records its
progress, which the daemon resumes when it starts, and a retry finishes
too. Until the removal finishes, the repository takes no new workspace.
A branch or issue start reads the repository's branches before it asks for
its workspace, so a removal may take the checkout from under it. A read that
fails then names the repository by its ID and says it was removed once its
checkout is gone.

Every worktree Shoal records for the repository is Shoal's, whether a space
works in it or only holds it. A held worktree goes with the removal of its
last holder, as any space's removal takes it.

A linked worktree outside Shoal may hold work Shoal cannot see, so it refuses
the removal unless the request forces its deletion. The forced removal checks
each such worktree's boundaries as the checkout's and deletes it through Git
once the spaces are gone. A removal the daemon resumes never forces it, since
only the user's request may. The removal's preview reports the refusal, so
`repo rm` refuses before it asks for confirmation.

## Contributions

A contribution is a URL clone registered for work in a repository the user
does not maintain. `origin` stays the repository itself, so issues, PRs and
syncs use it. When the user's login cannot push there, the user's fork becomes
the `fork` remote and `remote.pushDefault`. Git, `pr open` and cleanup all
honour that setting.

An existing registration never becomes a contribution, since its checkout is
the user's own.

The registration refuses the agent the contribution starts before it forks or
clones, when that agent is off, no command starts it, or the caller's `PATH`
lacks its programs. Only the global settings can name it then; the start checks
it again under the repository's.

### Removal

Cleanup removes a contribution through `repo rm`'s path once nothing of it has
been left for the unattended grace period.
[Remove a contribution](../reference/repo.md#remove-a-contribution) lists
what counts. It keeps anything a later command could use and any work the
remotes lack, since no one confirms the removal.

A running `shoal contribute` holds its contribution through its daemon
connection, in memory, from registration until the command ends. A command
whose daemon restarted holds it again on its new connection. So every
contribution counts as held for the first minute the daemon runs.

The final check records the removal in the same transaction, under the gates
that workspace creation takes. Queue and chat records refuse a repository
being removed. So nothing new starts in it once the check passes.

The removal records that cleanup started it. A daemon that resumes it, or
a later sweep, checks again before it deletes anything, since work may have
appeared while the daemon was down. A check that finds something left
withdraws the removal, and the contribution takes new work again. Once the
removal deletes files, it finishes.

Removal never deletes the fork. Shoal does not record whether it created it.
Deleting a forge repository cannot be undone, and the fork may hold the only
copy of a PR's branch.

## Temporary directories

Each workspace and chat gets its own temporary directory as `TMPDIR`. It lies
outside the worktree, so it neither dirties the worktree nor enters
checkpoints. It is named by the space's ID, which never changes or comes back
as a name can. Its path stays short enough for the Unix sockets that tools
create in it on macOS.

The directory of a chat without a repository lies in `root_dir`'s `.tmp`. The
daemon marks that `.tmp` with its state directory, so another daemon sharing
`root_dir` leaves it alone.

The directory exists only while its space's record does. The daemon creates
it once the record exists, and the removal of the space deletes it. The
cleanup sweep deletes any directory without a record, with the directories in
it that the owner may not write, since nothing there is worth keeping. The
post-remove hook runs after the directory is gone, so it keeps the inherited
`TMPDIR`.

## Seed builds

A repository's `[setup.seed]` keeps builds of its local default branch that
new worktrees start from. Live workspaces share no build directory: a shared
directory serialises or corrupts concurrent builds. A copy-on-write clone
costs no space until a branch rewrites a file, and needs no support from the
build tool.

The daemon owns a locked, detached seed worktree in the repository directory.
It builds there when the branch moves, then freezes the configured outputs as
a snapshot. So a running build never reaches a workspace.

### Settings a snapshot depends on

A snapshot records the settings it was built under: its build commands, its
output paths, its `[env]`, whether its build tool tracks `[env]` and the ID
of the image it was built in, if any. A refresh rebuilds the seed when any
of them changes.

A new workspace starts from the snapshot when its own build commands, output
paths, `tracks_env` and image match the snapshot's. Its `[env]` must match too only
when the tool does not track it. A tool that records each output's
environment and rebuilds what a change affects gains from an old snapshot and
cannot be harmed by one: its worst case is a full build, which a skipped seed
gives anyway. A package manager has no such record. `NODE_ENV=production`
changes what `npm ci` installs, so its snapshot serves only the same `[env]`.

Each preset that keeps a seed output says whether its tool tracks `[env]`, and
the default holds only when each of them does. A seed command or the
repository's own output paths default to not tracking it, since Shoal cannot
tell which tool built those outputs.

### Kept snapshots

A branch based on an older commit of the default branch may build other
dependencies than the tip does. The tip's snapshot would then give it
third-party outputs it rebuilds. So the seed keeps up to two older snapshots
beside the current one.

A preset names its tool's build inputs, such as `Cargo.lock` and the
`Cargo.toml` files. Two commits that agree on them share their third-party
outputs. When a build installs a new snapshot, it keeps the newest older
snapshots whose commits differ from the new one in build inputs. An older
snapshot with the same build inputs gives a worktree nothing the new one
lacks. A snapshot whose commit the repository lost cannot be compared with a
worktree. Both go. A seed command of the repository's own names no build
inputs, so its seed keeps only the current snapshot.

Copy-on-write snapshots share the blocks that no later build rewrote. A kept
snapshot thus costs the outputs the builds since rewrote, which a
dependency update makes most of the third-party outputs.

### Choosing a snapshot

A new worktree compares each snapshot its settings may use with its own
commit. It starts from the snapshot whose commit has its build inputs, then
from the one whose commit differs in the fewest files, then from the newest.
A merge base would miss a branch that changed its build inputs itself. The
daemon log names the chosen commit and why.

Only the current snapshot has a spare, since most new worktrees start from
the default branch's tip. A worktree that chooses a kept snapshot clones it.

### Seed waits

While a seed build waits or runs, the agent queue asks whether each CI job
and new worktree that would start from the seed
[waits for it](queue.md#work-that-waits-for-its-seed). The work waits when
the build's commit has its commit's build inputs and no snapshot its
settings may use does. The pending commit is the commit the build builds,
or the default branch's tip while the seed is behind.

The answer needs Git diffs, so ranking never computes it. A task of the
daemon decides the work that ranking looked up and wakes the queue when an
answer changes. Until the task decides, the work waits, so it never starts
from a snapshot the build is about to replace. A failed decision lets the
work start. A new build, a published snapshot or a failed build makes every
answer of the repository stale, and the task decides each again. So does
a minute's age, since a named revision may move while a build runs. Answers
nobody looked up for a while go.

A new worktree checks its own HEAD the same way before it chooses a
snapshot, under its own settings, and waits while the pending build brings
it build inputs no snapshot it may use has. Where its settings may not use
what the seed builds, it waits for nothing. It checks again whenever the seed's snapshots or pending
build change, so a published, failed or discarded build ends the wait. The
daemon log names the workspace that waits.

A worktree a space holds without working there starts at once from the best
snapshot there is, whether `shoal worktree add` gives it to the space or a
restore reopens it for its holder. The space's agent goes on working in its
own worktree meanwhile, so no agent in the held worktree learns of a wait.
A wait would also hold up `shoal worktree add`, which returns only once the
held worktree's setup ends.

### Seeds in an image

A seed built on the host serves a `[shoal, docker]` job only when the host's
toolchain, libc and system libraries match the image's, which they seldom do.
So `[setup.seed] image` builds the seed in an image, as such a job runs:
under the rootless runtime, with the seed worktree, the repository's Git
directory and its caches mounted at their host paths. Outputs and the paths
they record are then those a job's workspace sees.

The image comes from config, not from the images jobs use: Shoal sees a
job's image only once its runner takes it, after the workspace has started.
A job's workspace starts from the snapshot when the configured image's ID, as
the runtime has it, is the snapshot's. A tag pushed again changes the ID, so
its jobs start without the seed until it rebuilds, and the rebuild runs a full
`cargo clean`, as a toolchain update does: the same toolchain may link against
other system libraries. The refresh pulls the image every hour, so it finds
such a push even when no job pulled it. A pull that fails while the runtime
has the image, from a registry out of reach or for an image built only on the
machine, leaves the seed building in the image the runtime has.

The seed builds in the image only where the machine's runner runs the
repository's `[shoal, docker]` jobs, as the runner answers from
`runner.enabled`, its registration, its labels, its forge and the machine's
runtime, since only
those jobs start from it. Elsewhere it builds
on the host, for the machine's own workspaces. One machine keeps one seed per
repository, so where the seed builds in an image, workspaces on the host
start without one.

A runtime whose socket accepts a connection but whose API is slow to answer,
as while Podman's socket-activated service starts, or a runner lookup that
fails, leaves that answer unknown. A refresh then keeps the seed's snapshot
and builds nothing. Building on the host meanwhile would cost a full rebuild
there, and another in the image once the runtime answers. A new job workspace
starts without the seed meanwhile. A socket that refuses the connection, such
as one a crashed daemon left, counts as no runtime, so the seed builds on the
host.

Once a job's container exists in a repository that builds a seed, Shoal
compares the job's image with `[setup.seed] image` by name, in full, and tells the user of a difference
once per pair of names while the daemon runs. It compares names, not IDs: a
tag pushed again alerts nobody, since the seed rebuilds for it.

A step's container outlives the runtime's CLI that a stop or a deadline
kills, and a daemon's end cuts a build short before it removes one. Its name
is the same for every build of the repository. Before a step starts the
container, the build records the runtime's API in the seed directory, and it
deletes the record once a removal confirms the container gone. So a daemon's
end leaves the next daemon where to remove the container, even while that
API's service, such as Podman's, has not come back and discovery finds no
runtime. Each build removes the recorded container before it checks the
worktree out and after each step, and removing the seed or moving the
repository removes it too. A daemon's first refresh of each repository's
seed removes it under the seed's gate, before it plans or waits for a build,
which an unreachable registry or memory pressure could hold up for long.
Until then, emptying the caches finds no idle seed while a record names a
container. `crates/shoal-repositories/specs/seedContainers.qnt` models these
steps across daemon restarts. A removal that fails is tried again until
the runtime confirms the container gone, and the build keeps its gate and
admission meanwhile: the container could otherwise write to the worktree and
its caches once the build ends, beyond the queue's count. After five failed
removals, a `seed_failed` alert names the container, its API and the record.
Deleting the record gives the container up, for a runtime that has gone for
good.

The build's memory is the container's, as the runtime's stats report it. The
runtime runs the container's processes outside the CLI's control group, so a
step reads an OOM kill from the container's state, which stays until its
removal. The runtime also runs the container outside the work slice, so the
limit on Shoal's work counts each running seed container's latest reading as
work outside it. Until a container's first read succeeds, while its reads
fail, and once its reading is older than 30 seconds, the work counts as
unread, as it does when a workspace's container cannot be read. So does a
container an earlier daemon left, until its removal succeeds. The alert that
tells the user unread work holds back starts names the repository of each
unread seed container.

A step's container cannot reach the push gate's helper, which asks the
daemon. The seed's task space may push nothing, so the container's Git reads
a system config file, mounted read-only from the seed directory, that rewrites
every push URL, as the gate's rewrites name them and every other, to a path no
repository holds. Git reads the system file first, so these rewrites win ties
with the repository's own, as the
[gate's](permissions.md#plain-git-push) do. The file includes the
image's `/etc/gitconfig` after them. The step sets `GIT_CONFIG_NOSYSTEM` to
`0` over the image's environment, so its Git reads that file.

A build in an image runs without the jobserver a build on the host shares
among its steps. The jobserver hands each step a descriptor, and the runtime
starts the container's processes, which inherit none of the CLI's.

### Cloning into a new workspace

A clone of a large build tree takes minutes. So creation clones after its Git
operations, outside the repository's Git gate. The workspace is neither ready
nor set up until the clone ends.

The daemon keeps one spare clone of the snapshot ready. Creation moves it into
the new worktree, and a background task clones the next. Creation clones
itself only when no spare is ready.

Clones read the snapshot under the seed's own lock, shared. A swap or deletion
of the snapshot takes it exclusively. So creations and the refill clone at the
same time, and only taking the spare is exclusive. The daemon clones a new
snapshot and deletes the old one outside the Git gate, which it takes only to
swap them.

### Modification times

Tools that compare modification times treat every freshly checked-out file as
new. So creation gives the seed's modification times to the tracked files its
commit left unchanged. It does the same for the directories holding them in
which it changed no path, since Cargo's `rerun-if-changed` on a directory
reads the directory's own time.

A seed build that ends after the checkout leaves outputs newer than the
checkout's times. Cargo would then reuse an artifact built from a source that
differs from what the build read. So creation gives the current time to the
files its commit changed, to the tracked files the seed build left modified,
which the snapshot names, and to the directories holding either.

Creation dates files only when it cloned an output. Beside outputs the worktree
already had, older times could hide changed sources.

### Resetting outputs

A reset gives an existing workspace a fresh clone of the current snapshot.
Build outputs grow as a branch changes. Deleting them would leave the next
build to start from scratch and give up sharing with the seed.

Manual cleanup selects only spaces the caller controls. For named targets,
the daemon checks control of each space before resetting any of them.
It groups proposed permissions into one approval request.

The daemon lists the snapshot once per repository. It counts the allocated
bytes of workspace files the snapshot lacks or whose size or modification
time differs. This estimate includes artifacts two workspaces still share
from a retired snapshot. Exclusive extent counts would miss those files.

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
Agents and terminals can stay open. Shoal skips the process scan because
a persistent shell can keep its working directory in the tree indefinitely.
Commands outside `shoal run` receive no protection from output resets.

Under the shared snapshot lock, Shoal takes a spare or clones into staging
beside the snapshot. Shoal reserves the worktree for an update while it
checks inputs and adjusts timestamps outside the store writer. A short
store write checks for runs again and swaps the outputs before another
execution can register. A run that registers after planning blocks the swap.
A run that reaches registration during the update waits for release.
The [disk reset spec](../../crates/shoal-repositories/specs/diskResets.qnt)
checks both orders. Shoal moves old outputs out
of the worktree so checkpoints cannot capture them. The journal records the
swap and its estimated savings before Shoal deletes the old outputs.

Shoal purges staging after the swap, before another reset and at daemon
startup. [Disk cleanup](protection.md#disk-cleanup) also retries deletion.
It checks the seed owner under the reset lock and shared snapshot lock.
If either lock is busy, the sweep leaves staging alone. If a crash interrupts
the two renames, a [named reset](../reference/removal.md#build-outputs)
restores the missing output.

A branch edit may predate the seed build. Before swapping outputs, Shoal
gives the current time to
files that differ from the seed commit, including local edits and unignored
new files, to the files the seed build left modified, and to directories
containing either. A crash can then leave
extra work for the next build but cannot expose seed artifacts with stale
source times. After the swap, Shoal restores the seed times
for unchanged tracked paths. Cargo can then reuse the seed's artifacts
without overlooking older edits.

### Clones and subvolumes

A clone still costs time per file. So on btrfs each output is a subvolume,
whose snapshot takes the same time for any number of files. A freeze turns a
plain output directory into one, once a probe shows that Shoal can remove the
subvolumes it makes. Removal destroys them before it deletes the rest.

Other filesystems use reflinks or APFS clones. ZFS datasets and APFS snapshots
cover more than one directory, so neither serves. A platform without clones
skips the seed rather than copy it.

### Best effort

A seed is best effort. Its failures notify and never fail creation.

A build waits only for its admission in the agent queue, at the memory its
earlier builds used, as a `shoal run` command does. The queue already waits
for healthy memory and holds back on low disk, so a build joins it as soon as
the branch moves, under load too. A machine that always runs jobs would
otherwise seldom queue one. Spare clones take no admission, so they wait while
the host is under pressure instead, and never add load an agent would feel.

A build reads the default branch's tip once admitted, and builds that. One
build thus covers every commit that arrived while it waited. It gives up its
admission when the snapshot already holds that commit with the current
settings.

While a build waits or runs, it has a [task space](spaces.md#task-spaces)
below [the system space](spaces.md#the-system-space), whose number selects its
entry. On Linux with [systemd scopes](execution.md#systemd-scopes), the
daemon starts a helper in a fresh scope under `shoal-work-task.slice` for
each preset or custom step. The child joins that scope before exec, keeping
its jobserver descriptors. The helper keeps the scope alive until the daemon
reads its OOM count. The daemon kills remaining scope members and waits
for an empty scope on step exit or interruption. If the daemon dies, the
helper sees its pipe close and kills the scope. Separate container runtimes
control their own workloads.

The daemon samples the scope's [working set](protection.md#work-usage)
every second for the build's peak. Without a launcher the daemon runs the
step directly and samples its process tree.
Protection stops it as the [stop order](protection.md#rank) ranks it. A
stopped build is no failure, and builds again once readings recover.

Each repository's seed refreshes on a task of its own, so a build that waits
or fails never delays another repository's. A repository's builds run one at a
time, behind its seed's lock.

## Build tool presets

A repository's `presets` name the build tools it uses. Each preset sets up
what its tool needs to stop repeating work across workspaces, so common stacks
need no script.

A tool whose build outputs survive a move into another path gets a seed. A
preset's seed runs the default branch's own build code, as
`setup.seed.command` would. A tool whose cache already serves every checkout
gets only what makes the cache's keys independent of the workspace path, or one
cache where each checkout would keep its own.

### Cargo's seed

Cargo gets a seed rather than a shared compiler cache such as sccache. A
shared cache needs another tool and gives up incremental builds.

The seed builds what each common command needs, since Cargo builds each with
its own settings. `cargo test` builds a proc-macro member with other settings
than `cargo build --all-targets` does. `cargo check` makes the dependency
builds that `cargo clippy` uses too. Cargo keeps clippy's builds of the
workspace crates apart from `cargo check`'s, so without its own step every
workspace would type-check them from scratch for clippy.

Cargo tracks `[env]`. Its fingerprints record `RUSTFLAGS` and the variables
a unit's build reads, through `env!` or a build script's
`rerun-if-env-changed`, so a change to one rebuilds what it affects. Variables that only change how a build runs, such as
`CARGO_BUILD_JOBS`, change no output. So a workspace starts from the seed after
an `[env]` change, rather than build everything until the seed catches up.

Clippy's lint arguments are rustc options, and rustc discards incremental
state built under other options. So the seed passes none, and serves clippy
runs that fail on warnings through Cargo's `build.warnings` instead. A step
without lint arguments also denies nothing, so a default branch with warnings
still seeds.

A failure of the clippy step alone still freezes the snapshot and notifies.
Its outputs serve only clippy runs, and clippy is an optional component that a
toolchain can lack. A timeout or cancellation there fails the build, as in any
step.

### Cargo's clean builds

Cargo never deletes the outputs of a unit whose hash changed. Releases,
lockfile and toolchain updates and crate moves change those hashes. So the
seed `target` would keep every earlier build, and each freeze, spare and clone
would copy them.

The seed therefore runs `cargo clean --workspace` first when something those
hashes read has changed since the snapshot's build, and only then. It keeps
third-party units. Most refreshes rebuild a few crates incrementally, while
one that changes unit hashes rebuilds most of the workspace anyway.

A toolchain update changes the hash of every unit, third-party ones too. So
then the seed runs a full `cargo clean`, as it does when no snapshot records
a toolchain. Otherwise each update would add a build of every dependency
that no later build reads.

### Cargo's wrappers

A seed serves the workspace crates only if their incremental state survives
the move. rustc reuses that state only under the same compiler options, which
include the working directory. It reuses generated code only for the same
output directory. So the preset runs the workspace's own crates through a
wrapper that maps the working directory to `.` and passes the output directory
relative to the workspace root. Cargo's `trim-paths` does not help, since its
flags name each package's directory.

The mapping is an unstable flag. Stable rustc takes it only for the crates
`RUSTC_BOOTSTRAP` names. So the wrapper names each crate it builds there and
allows it no unstable features, while a nightly rustc gets only the flag, and
crates keep the features they enable.

Dependencies and Cargo's target queries stay as the toolchain builds them.
Cargo builds dependencies without the wrapper. A grant would change the cfgs
that target queries print. The wrapper drops the flag for a rustc that no
longer takes it.

`cargo clippy` replaces the workspace wrapper with `clippy-driver`. So the
preset also sets `RUSTC_WRAPPER`, which Cargo runs before `clippy-driver` for
the workspace crates and before rustc for everything else. A second script
there hands only the `clippy-driver` runs to the workspace wrapper.

That replaces a user's own `RUSTC_WRAPPER` or `build.rustc-wrapper`, such as
sccache, whose work the seed already covers. One set in `[env]` wins, as every
variable there does, and clippy then runs without the mapping.

### Cargo in CI runners

CI runners set `CI`, under which Cargo leaves incremental compilation off. It
then misses the seed's builds of the workspace crates. So the preset gives
Shoal [runner](runner.md) jobs `CARGO_INCREMENTAL=1`, the only setting that
overrides `CI`. Agent workspaces do not get it, since it would make their
release builds incremental too.

The setting reaches the steps through the runner's own environment. A
workflow's `env` replaces that on both forges, so a workflow can still turn
it off. Forgejo's `runner.envs` would replace that `env`, and GitHub's
`GITHUB_ENV` would override it.

### Cargo in containers

Cargo's fingerprints of dependencies record their sources' absolute paths,
which lie under `CARGO_HOME`. An image keeps its own `CARGO_HOME` inside each
container, so every job would download the crates again. So the preset gives
a seed build in an image and the `[shoal, docker]` jobs one `CARGO_HOME`, a
shared cache mounted at its host path. Their dependencies' fingerprints then
match, and Cargo's download lock keeps concurrent jobs apart. Workspaces on
the host keep their own `CARGO_HOME`, whose sources their own builds already
name.

Cargo writes that directory whenever it downloads a crate. A job of a fork's
PR runs code nobody reviewed, so it gets its own copy of the directory,
mounted at the same path, rather than a read-only mount it could not
download into. It gets the copy whatever its `CARGO_HOME`, which a fork's
config could point elsewhere while the shared cache stays mounted. It never
writes the sources the repository's own jobs read. Shoal asks the forge
whether a job's run is a fork's when it claims the job, so a job queued
before an update is judged as any other, and a failed read counts as a
fork's.

### Caches independent of the path

Go trims paths. ccache takes the workspace as its base directory. Zig shares
its local cache.

Xcode's DerivedData records absolute paths, so no seed survives the move.
Xcode instead shares one compilation cache, with the workspace and DerivedData
paths mapped out of its keys. Xcode also needs one package checkout per set of
resolved pins, which only an `xcodebuild` argument can choose. So the preset
puts a wrapper first on the `PATH` of workspace processes.

These presets trade real source paths in debug info and stack traces for the
shared cache. That is why they are opt-in.

### Xcode's own directories

The shared cache does not shrink a workspace's own build directory, since
Xcode copies cached results into each DerivedData. That folder lies outside
the worktree, keyed by the project's path. So the preset makes removal delete
it, and disk space cleanup delete what earlier removals left. Xcode rebuilds
it on demand.

Package checkouts are shared by pins rather than owned by a worktree. So only
those nothing pins go, and only after a day unused, since a build that
resolves packages rewrites its pins while it runs.

Xcode trims the compilation cache itself.

## MCP servers

A preset also brings the MCP servers its tool's agents use, as `xcode` brings
Xcode's bridge. `[mcp.NAME]` adds, changes or turns off servers by name in
every layer, as `[env]` does for a preset's variables.

Shoal gives each workspace and chat agent its repository's servers in the
agent's own syntax, beside the servers in the user's own config. So a server
that only some repositories need belongs to their config, rather than to the
user's, which every session starts. Shoal never edits the agent's own config
to do it. An agent whose integration has no such syntax starts none.

## Shared caches

A tool that locks its cache entries or addresses them by content, such as
`GOCACHE` or sccache's directory, can share one cache between live workspaces.
`[caches.NAME]` gives a repository one directory per cache, so workspaces stop
repeating downloads and compilation. The scope is explicit, since a cache that
live workspaces share is safe only for such tools.

A cache is disposable, so `shoal cleanup caches` and disk space cleanup empty
it. They do so only while no tracked execution or seed build of the
repository runs. Registering an execution prepares the directories in the
transaction that records it. So emptying under the store's write lock cannot
race a start. A preview only reads the execution records. Before moving
anything, cleanup checks that the shared directory still holds the same
cache names and inodes on the same device and that Shoal owns them.
A move puts the directories in a fresh batch under `.caches/trash`.
Machine cleanup includes any interrupted batches in its plan, even when
no shared cache remains. After the move, cleanup deletes only the batches
it planned and the one it created.

## Superseded CI

Several merges in a row each start the default branch's CI, and only the
newest head's result says whether the branch is broken. Decision: under
`[ci] cancel_superseded`, each background sync that succeeds lists the default
branch's runs and cancels the unfinished ones on older commits of each
workflow with a run on the tip. The sync is where the daemon learns of a new
tip, and its next pass catches a run that started after the last one. The
checkout's history decides which commits are older, so a run on a commit
pushed after the fetch stays. A forge that cannot cancel runs is logged and
left alone.

## The crate's boundary

The `Repositories` service registers repositories and looks them up. It also:

- prepares the `root_dir` that holds them, and moves their directories into a
  new root,
- resolves the config layers of repositories and their spaces,
- keeps each checkout's default branch in sync, and cancels the CI its new
  tip superseded,
- builds the seeds and starts new workspaces from their snapshots,
- empties the shared caches,
- removes repositories and sweeps finished contributions.

The crate's interface reaches what stays with the daemon:

- the spaces a removal or move takes, and whether a workspace's worktree may go
  or move with it,
- where the chats without a repository keep their files,
- the subsystems that work and keep files in a repository's directories, and
  the agents that trust its paths,
- the hooks' executables and environments, which read ports and temporary
  directories,
- fetching and fast-forwarding a default branch, which the refresh of a
  workspace's branch shares,
- whether the host has headroom for a build.
