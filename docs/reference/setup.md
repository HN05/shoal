# Setup and hooks

## Workspace setup

```sh
shoal setup 3          # Retry or rerun setup for workspace 3
shoal setup w12        # Target a particular worktree
shoal setup 3 --skip   # Accept a failed setup after ownership checks
```

A new worktree starts with the outputs of its [warmed caches](#warmed-caches)
when available.
Shoal runs the [pre-setup hook](#setup-hooks), copies
[ignored files](#copy-ignored-files) and runs the configured
[`setup.command`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#setup).
The command must exit successfully and leave no processes running.
The post-setup hook runs after readiness and before the agent starts.

### Run setup

Give setup and hooks executable paths. Put arguments and shell logic in
the script. Setup runs with workspace scope. Interrupting the command
cancels it, but closing the terminal lets it continue.

Setup belongs to the worktree, whichever space works there or holds it.
`shoal setup w12` runs it as your space when your space writes the worktree,
else as the space that works there, else as a space that writes and holds it.
In a worktree its space holds without working there, setup starts no
containers, and a failure names `shoal setup w12` rather than offering to
delete the space or accept the failure. Restoring a space, or a worktree with
`shoal restore w12`, sets up each worktree it opens for a space that holds it.

For a workspace that another machine of the network runs, `shoal setup` and
`shoal refresh` run setup and the post-setup hook on that machine, in its
daemon's environment. `shoal setup w12` runs it on this machine if it has
worktree 12 or a replica of it, else on the worktree's home. `--machine
desktop` runs it on the machine `desktop`. When setup fails on another
machine, the error names the command with that machine's `--machine`.

On a terminal or with `--wait`, `shoal start` waits for setup before
entering the worktree. If you interrupt the start before setup begins,
run `shoal setup 3` to prepare workspace 3 or `shoal rm 3` to remove it.

### Copy ignored files

Setup first copies the repository checkout's ignored files into the
workspace, such as `.env` or local signing settings. It clones them where the
filesystem can. The copy runs without a `setup.command` too, and its failure
fails setup. It prints how many files it copied, and nothing when it copied
none.
[`[setup] copy_ignored = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#setup)
turns it off.

The copy keeps the files the workspace already has, including the paths it
cloned from a warmed cache. It writes nothing through a symbolic link that leads
outside the workspace. A [copy](create.md#copies) of a workspace's current
files skips it, since it has that workspace's ignored files.

What it copies:

- Without a `.worktreeinclude` in the checkout, it copies every ignored file,
  build caches included. With one, it copies only what the file's
  gitignore-style patterns match.
- It leaves out what the patterns of `[setup] copy_ignored_exclude` match.
- It never copies a directory that holds another worktree, or anything inside
  one.
- It leaves out the state directories of other version control systems and
  worktree tools, such as `.jj`, `.svn` and `.worktrees`, wherever Git lists
  them as ignored. Inside an ignored directory, it leaves them out only where
  the patterns look into that directory. An ignored directory that Git lists
  whole is copied whole.

### Failed setup

Inspect the workspace before deciding whether to retry. On a terminal,
`shoal start` defaults to keeping it. You can retry, accept the failure
or delete the new workspace and branch. If setup never started, only
retry and keep are available. Noninteractive starts keep the workspace
and exit nonzero with setup output on stderr.

* Run `shoal setup 3` after fixing the cause. While setup already runs, it
  follows that run, and interrupting it stops the setup. A failed post-setup hook
  leaves the workspace ready but the agent waiting.
* Use `shoal setup 3 --skip` to keep partial results and accept the failure.
  Scoped callers need [admin access](modes.md#permitted-actions).
* Use `shoal queue cancel 3` to cancel the waiting launch. Otherwise the
  agent keeps its task and permissions and starts once preparation succeeds.

Removing a workspace during preparation ends the preparation. A command
waiting for it exits nonzero, saying the workspace was removed, and the
coordinator gets no `preparation_failed` alert. When the removal fails and
keeps the workspace, a failed step is reported as above.

### Skip setup

`--skip-setup` on `shoal start` and `shoal worktree add` creates a worktree without
setup. Use it for a workspace that needs only a checkout, such as one a CI job
or a reviewer reads. It runs none of setup's steps. It also skips
`hooks.pre_remove` and `hooks.post_remove`, since they tear down what setup
made. The workspace still clones its [warmed caches](#warmed-caches), unless
its mode [only reads](#workspaces-that-only-read).

The workspace's overview shows `setup  skipped`, and `list --json` gives
`setup_skipped`. `shoal setup` runs the full setup later and clears the mark.
A removed workspace that skipped setup skips it again when it is restored.

## Hooks

[`[hooks]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hooks)
names executables that run at points of a space's life. A hook that runs while
the worktree exists uses it as its working directory. This section covers the
setup and removal hooks.
[Completion](completion.md) and [resources](resources.md#resource-hooks) cover
the others.

### Hook environment

Hooks run untracked, as your own processes, so whatever they leave running,
such as a tmux server, is no Shoal [execution](../design/execution.md). Each
hook gets:

- `SHOAL_HOOK`: the hook's name, such as `post_setup`;
- `SHOAL_SPACE`: the space's ID;
- `SHOAL_STATE_DIR`;
- for a space with a worktree, `SHOAL_WORKSPACE`, its `{worktree}`, and
  `SHOAL_WORKSPACE_PATH`.

Hooks get no scope token, port variables or `SHOAL_OUTPUT`. On Linux they
run at [work priority](load.md#priorities) even when the
[work slice](load.md#work-slice) is unavailable.

### Setup hooks

`hooks.pre_setup` runs in the daemon before `setup.command`, after the
ownership and execution checks. It has a 60-second limit. It runs without a
`setup.command` too. Lifecycle and permit changes are refused while it runs.
Its failure marks the workspace failed and skips the rest of setup;
`shoal setup` retries.

`hooks.post_setup` runs without a terminal, once `shoal start` or
`shoal setup` has a ready workspace and before any agent starts. A nonzero exit
keeps the workspace and fails the command, and the agent keeps waiting.

### Removal hooks

`hooks.pre_remove` runs in the daemon for `shoal rm`, `shoal repo rm` and
automatic cleanup. It runs after the removal checks pass and the managed
commands stop, without a terminal and with a 60-second limit. A nonzero exit or
a timeout keeps the workspace, with the hook's stderr as its error. The hook is
skipped when the worktree directory is already gone.

`hooks.post_remove` runs once removal succeeds, without a terminal and with a
60-second limit. Its working directory is the repository checkout, which must
hold its copy of the script. `SHOAL_WORKSPACE_PATH` still names the removed
worktree. Shoal selects the command before removal. Its failure cannot undo
the deletion: removal still succeeds, with a CLI warning, a `hook_error` in the
JSON and a `hook_failed` alert. It is skipped for a worktree that is already
missing, and a daemon restart does not replay it. Use `hooks.pre_remove` when
a failure must keep the workspace.

## Build tool presets

[`setup.presets`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#setup)
names the build tools a repository uses. Shoal sets each one up so that its
workspaces stop repeating the same work:

| Preset | Sets up |
|---|---|
| `cargo` | Two rustc wrappers, the [warmed](#warmed-caches) copy cache `preset.cargo-target` that keeps `target`, `CARGO_INCREMENTAL=1` for [runner](ci.md#runner) jobs, and nextest's test threads |
| `npm` | The warmed copy cache `preset.npm`, running `npm ci` and keeping `node_modules` |
| `pnpm` | The warmed copy cache `preset.pnpm`, running `pnpm install --frozen-lockfile` and keeping `node_modules` |
| `yarn` | The warmed copy cache `preset.yarn`, running `yarn install --frozen-lockfile` and keeping `node_modules` |
| `bun` | The warmed copy cache `preset.bun`, running `bun install --frozen-lockfile` and keeping `node_modules` |
| `go` | `GOFLAGS=-trimpath`, and the warmed shared cache `preset.go` as `GOCACHE`, running `go build ./...` |
| `xcode` | One compilation cache for every workspace's `xcodebuild`, shared Swift package checkouts, `xcodebuild`'s concurrency, and Xcode's MCP server, `xcrun mcpbridge`, for agents |
| `zig` | The warmed shared cache `preset.zig` as `ZIG_LOCAL_CACHE_DIR`, running `zig build` |
| `ccache` | ccache as the compiler launcher of CMake builds, with the workspace as its base directory |

### Go

The `go` preset's warming fills Go's build cache, the shared cache
`preset.go`, from the default branch. Every workspace of the repository
shares that cache. With `-trimpath`, binaries, panics and `runtime.Caller`
report module paths instead of file system paths.

### Cargo

The `cargo` preset warms `preset.cargo-target` with
`cargo build --all-targets`, `cargo test --no-run`,
`cargo check --all-targets` and `cargo clippy --all-targets`.

The Cargo wrappers remap workspace paths so builds can reuse warmed outputs
across worktrees. Debug info uses `.` for the working directory. Running
Cargo outside the preset environment can rebuild workspace crates.

The preset uses `RUSTC_WORKSPACE_WRAPPER` for workspace crates and
`RUSTC_WRAPPER` for Clippy. This can replace an inherited wrapper such as
sccache. Set either variable in `[env]` to override the preset. On stable
rustc, the wrapper allows the remapping flag for the crate while disabling
unstable language features. `RUSTC_BOOTSTRAP=-1` disables this workaround.

The warmed clippy results serve only clippy runs with the same lint
arguments, and the warming passes none after `--`. To fail on warnings, use Cargo's
`build.warnings` instead, as in
`CARGO_BUILD_WARNINGS=deny cargo clippy --all-targets`. When the clippy step
fails, such as without clippy installed or on a lint that denies by default,
the warming keeps the outputs of the other steps and notifies. New workspaces
then start without clippy's outputs. The cache warms again only once the
default branch or its settings change.

The warming first runs `cargo clean`, which deletes every output, when its
toolchain, as `rustc -vV` reports it in the cache's worktree, or its
[image](#warm-in-an-image) changed since the snapshot's warming, or the
snapshot is missing.

Otherwise it first runs `cargo clean --workspace` when any of these holds:

- its settings changed since the snapshot's warming;
- the snapshot's commit is gone;
- the new commit changes `Cargo.lock`, a `Cargo.toml`, `rust-toolchain`,
  `rust-toolchain.toml`, `.cargo/config` or `.cargo/config.toml`.

`cargo clean --workspace` deletes the workspace crates' outputs and keeps the
third-party ones. Other builds start from the outputs the cache has.

Cargo keeps separate builds of the workspace's crates for each wrapper. So a
Cargo command run without the preset's environment builds them from scratch,
such as one in a shell that `shoal internal env` did not set up.

A `shoal run` command that runs nextest gets `NEXTEST_TEST_THREADS`, set to
the jobs memory fits as it starts, as
[Concurrency at start](../design/queue.md#concurrency-at-start) says. Its own
`--test-threads`, or the variable set in its environment, wins. This holds
for `cargo nextest` in any repository, with or without the preset.

`CARGO_INCREMENTAL=1` turns incremental compilation on in every profile of a
runner job, `--release` included. `CARGO_INCREMENTAL` in the workflow's `env`
or in `[env]` replaces it, so `"0"` there turns it off.

A warming in an image and the `[shoal, docker]` jobs get `CARGO_HOME` set
to the shared cache `preset.cargo-home`, at one path. Their dependencies'
builds, which record their sources' absolute paths, then match, and they share
Cargo's downloads and its lock. Workspaces on the host keep their own
`CARGO_HOME`. A job of a fork's PR gets its own copy of `preset.cargo-home` in
its temporary directory, mounted at the same path whatever its `CARGO_HOME`,
so it never writes the sources the repository's own jobs read. A `CARGO_HOME`
in `[env]` replaces the preset's.

### ccache

The `ccache` preset needs ccache and CMake 3.17 or later. It applies when a
build directory is first configured. ccache takes the workspace as its base
directory and leaves its working directory out of the hash. So a compile that
another workspace ran hits the cache, and debug info records that workspace's
directory.

### Xcode

The `xcode` preset keeps an xcconfig and an `xcodebuild` wrapper in a
[shared cache](#shared-caches) named `preset.xcode-files`. It keeps Xcode's
compilation cache and Swift package checkouts in one named `preset.xcode`. It
sets `XCODE_XCCONFIG_FILE` to the xcconfig. It puts the wrapper first on the
`PATH` of every process Shoal starts in a workspace, and of
`shoal internal env`.

The xcconfig turns compilation caching on. It maps the workspace and its
DerivedData folder out of cache keys, so a workspace reuses what another
compiled. The mapping replaces the workspace path in `#filePath` and debug info
with `/^workspace`. Each workspace still keeps its own DerivedData, since Xcode
copies cached results into it.

The wrapper passes `-clonedSourcePackagesDirPath`, keyed by the content of the
`Package.resolved` of the project it builds, unless the command passes its
own. Workspaces with the same pins share one package checkout.

A `shoal run` command passes `xcodebuild` the jobs memory fits as it
starts, as [Concurrency at start](../design/queue.md#concurrency-at-start)
says: `-jobs N`, `-parallel-testing-worker-count N` and
`-maximum-concurrent-test-simulator-destinations 1`. The wrapper adds them
for every command of the repository, including one that runs `xcodebuild`
from a script, and a command that runs `xcodebuild` directly gets them in
any repository. A flag the command passes itself wins. The run's memory
includes the simulators it boots, which run outside its processes.

These do not use the preset:

- builds from the Xcode app;
- root-level Swift packages, whose package name is the folder name;
- a configured `XCODE_XCCONFIG_FILE`.

Removing a workspace deletes the DerivedData folder of every project inside
it. Shoal finds each folder by the `WorkspacePath` that its `info.plist`
records. It looks in Xcode's custom DerivedData location when that is absolute,
and in `~/Library/Developer/Xcode/DerivedData` otherwise. Removal also deletes
the package checkouts that no build used for a day and nothing pins: no
`Package.resolved` in the registered checkout, an existing worktree or the
default branch's tip.

### MCP servers

A preset's MCP server reaches every Claude Code and Codex agent of the
repository's spaces, as
[`[mcp.NAME]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#mcp-servers)
says. Claude Code receives the servers as one `--mcp-config`. Codex receives
one `-c mcp_servers.NAME` table per server, which replaces a server of the
same name in its own config whole.

## Warmed caches

A [named cache](#caches) with a `warm` command is filled once from the default
branch. Configure it under
[`[caches.NAME]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#caches),
or use a [preset](#build-tool-presets) that warms one. New worktrees start from
the presets' caches and those
[`setup.caches`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#setup)
names. Each warmed cache keeps its own worktree, build, snapshots and log, so
caches warm, fail and refresh apart from one another. To reset existing
worktrees to a cache's current snapshot, use [`shoal cleanup
outputs`](removal.md#build-outputs).

```toml
[caches.frontend]
access = "copy"
warm = ["npm", "ci"]
paths = ["node_modules"]

[setup]
caches = ["frontend"]
```

### Warming

For each warmed cache, the daemon keeps a locked, detached worktree at the
local default branch's tip, in the repository directory's
`.seed/caches/NAME`. It warms there when that branch or the cache's settings
change. The settings come from the repository's local config and its
registered checkout's file.

The daemon checks every minute, each repository apart from the others. It
retries a failed warming only after such a change or a daemon restart. A
cache that fails or refreshes leaves the other caches' snapshots in use.

A warming then waits in the [agent queue](queue.md#commands-and-seed-builds),
just ahead of the first entry that [waits for that cache](#cache-requirements),
or else after every other entry, until the memory its earlier warmings used
fits, as a `shoal run` command does. Each cache's warmings keep their own
memory estimate. Once admitted, it warms the latest tip or gives up its
turn if the cache already holds that build. If Git or a required snapshot
is busy, it releases its reservation before waiting and queues again when
the lock is free. Once the steps and cleanup finish, it releases memory
before publishing the snapshot.

Protection stops a warming after every other command, demo and agent,
and before any CI job. A stopped warming is no failure, and runs again at the next check once readings are
healthy.

The `warm` command runs as `setup.command` does. Preset commands run in the
worktree's root. The warming gets the repository's `[env]`, with placeholders
rendered for its worktree: a copy cache's `{cache.NAME}` names the warming's
own copy. It gets no inherited `SHOAL_*` variables and no agent secrets. It
has a two-hour limit. It writes each command's output to
`.seed/caches/NAME/build.log`, after a `$` line that names the command. When
a command exits, Shoal stops anything it left running in its process group.

A shared cache's warming fills the one directory every workspace uses, so a
new worktree takes nothing from it but waits, as below, for a warming that
brings its build inputs.

### Warm in an image

[`setup.image`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#setup)
warms the caches in that container image, for the repository's
[`[shoal, docker]` jobs](ci.md). It applies on a machine whose runner runs
those jobs: the repository's runner registered on a forge whose runner runs
container jobs, with `shoal` and `docker` among its
[labels](ci.md#labels), on Linux with a rootless Docker or Podman. Elsewhere
the caches warm on the host.

Each command runs in a container of the image, through the runtime's CLI,
with the mounts such a job gets: the cache's worktree, the repository's Git
directory and its shared caches, each at its host path, and the warming's
`[env]`. Its output goes to the cache's `build.log` as on the host. Each
warming removes the step's container before it checks the worktree out and
after each step, and tries a removal that fails again until the container is
gone. The warming records the runtime's API in `.seed/caches/NAME/container`
while a step's container may run. The daemon's first check of each
repository's caches after it starts removes the containers those records
name, as does removing the cache.
When a removal keeps failing, a `seed_failed` alert names the container and
the API. Until the container is gone, the cache warms nothing and its
repository can't be removed or moved. Remove the container through that
runtime. If the runtime has gone for good and no container of that name
runs, delete the cache's `container` file to give the container up.

The warming pulls the image when the runtime lacks it, and again every hour,
so a tag pushed again warms the caches again. When a later pull fails, the
warming uses the image the runtime has, such as one you built on the machine.
The snapshot records the image's ID.
A warming in an image of another ID, or after one on the host, runs a full
`cargo clean` first, as a toolchain update does.

A cache warmed in an image serves only `[shoal, docker]` jobs, while the
configured image's ID is the snapshot's. Workspaces on the host, agents' and
`shoal` jobs' alike, start without it. Shoal cannot see a job's own image
before the job starts, so a job in another image may start from outputs that
do not fit it. Shoal tells you of such a job with a `seed_image_differs`
alert, once for each pair of image names.

### Snapshots

A successful warming freezes a copy cache's outputs as a copy-on-write
snapshot: its `paths` in the worktree and its own copy of the cache. The
snapshot uses APFS clones on macOS and reflinks on Linux, never a full copy.
Until the new snapshot is complete, the last one stays in use, so a warming
that stops partway, or a daemon restart, leaves the cache usable.

On btrfs each output becomes a subvolume in the cache's worktree, once a
check shows that Shoal can remove the subvolumes it makes there. Freezes,
spares and new worktrees then take a snapshot of it, which takes the same
time for any number of files. Where that check or a snapshot fails, Shoal
clones the output with reflinks.

### Kept snapshots

Each cache keeps up to two older snapshots beside the current one, for
branches whose dependencies differ from the default branch's tip. It keeps an
older snapshot only while its commit differs from the newest in its preset's
build inputs:

| Preset | Build inputs |
| --- | --- |
| `cargo` | `Cargo.lock`, any `Cargo.toml`, `rust-toolchain`, `rust-toolchain.toml`, `.cargo/config`, `.cargo/config.toml` |
| `npm` | `package-lock.json`, any `package.json`, `.npmrc` |
| `pnpm` | `pnpm-lock.yaml`, `pnpm-workspace.yaml`, any `package.json`, `.npmrc` |
| `yarn` | `yarn.lock`, any `package.json`, `.yarnrc`, `.yarnrc.yml` |
| `bun` | `bun.lock`, `bun.lockb`, any `package.json`, `bunfig.toml` |

A configured `warm` command names none, so its cache keeps only the newest
snapshot.

### New workspaces

A new worktree clones the snapshot of each copy cache it starts from, before
setup, when its own settings for that cache match the snapshot's: the warm
command, the paths, `tracks_env` and the [image](#warm-in-an-image) it warmed
in, none on the host. Its `[env]` must match too, unless
[`tracks_env`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#caches)
is `true`. The cache itself still warms again after any `[env]` change.

Of the snapshots that match, the worktree takes the one whose commit has the
same build inputs as its files, unsaved ones included, then the one whose
commit differs from its files in the fewest paths, then the newest. The daemon
log names the commit it chose for each cache.

While a cache's warming that brings the worktree's build inputs waits or
runs, and no snapshot of that cache has them, the worktree waits for that
warming, unless its [patience](#cache-requirements) ends first. It waits for
all such warmings together, and the queue moves each of them ahead of the
worktree's agent. An agent started with `--now` or `--focus` does not wait.
Nor does a worktree once the daemon is about to stop or restart. It then takes
the best snapshot there is, or none, and may build more itself.
`shoal queue start` ends the wait of one that waits already. A CI job's
worktree takes the best snapshot there is too.

The worktree keeps any path that already exists. The daemon keeps one spare
clone of each cache's newest snapshot in `.seed/caches/NAME/snapshot`, which
a new worktree without any of the paths takes instead of cloning. The daemon
clones the next spare in the background while memory and disk space are clear
of their warning thresholds. A [copy](create.md#copies) of a workspace's
current files takes that workspace's outputs instead.

When the worktree clones at least one path, Shoal gives the snapshot's
modification time to every tracked file whose content matches the snapshot's
commit. It does the same for every directory that holds tracked files in which
no path changed. With several caches, each file takes the earliest time of the
snapshots that cloned into the worktree. Its other tracked and untracked files,
such as the unsaved files of a restore or a copy, and the directories that hold
a changed or deleted path, get the current time. So tools that compare
modification times, such as Cargo and make, rebuild only changed files. Ignored
files keep their own times, so a build does not see an ignored input that
differs from the snapshot's as changed. A worktree whose symlinks, submodules
or nested repositories differ from a snapshot's commit does not take that
snapshot.

Cloned files share disk blocks with the snapshot until rewritten. An output
that records an absolute path, such as the path a test binary was compiled
with, names the cache's worktree until it is rebuilt. That worktree moves on
with the default branch, so read such paths at run time.

A failed warming or clone records a `seed_failed` alert, and the workspace
starts without that cache's outputs, with the other caches' outputs.

With the `cargo` preset, a new workspace's first build reuses the snapshot's
dependency builds as they are and the incremental state of the workspace's
own crates. It recompiles only the code its branch changed and what depends
on that code. Without the preset's [wrapper](#cargo), the workspace's own
crates build from scratch.

### Cache requirements

Work names the caches it needs in `caches`: new worktrees in
[`setup.caches`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#setup),
a configured [command](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#commands)
in its entry, and a warming in its cache's `warm` table. The `patience` of
each says how long the work waits for a warming that would bring it build
inputs no snapshot has.

```toml
[commands]
test = { cmd = ["npm", "test"], caches = [{ name = "frontend", patience = "30s" }] }

[caches.site]
access = "copy"
warm = { cmd = ["npm", "run", "build"], caches = ["frontend"] }
paths = ["dist"]
```

| `patience` | The work waits |
|---|---|
| `"always"` | until the warming ends; the default for new worktrees and warmings |
| `"never"` | not at all; the default for commands |
| a length of time, such as `"30s"` | at most that long, counted from when it queued, or for a new worktree from when its preparation begins to wait |

Work waits for all its caches at once, and each wait ends on its own. Nothing
waits for a cache that has what it needs, whose worktree has outputs of its
own, or that no warming is about to fill. A failed warming ends the wait too,
and the work goes on with the latest snapshot that suits it, or cold. CI jobs
wait for no warming.

A command that starts in a worktree without a copy cache's outputs takes a
clone of the snapshot a [new workspace](#new-workspaces) would start from. It
leaves outputs that exist as they are, and takes nothing while another command
runs in the worktree. Where the worktree holds any other file Git does not
track, its files keep their times, so a tool that compares times may rebuild
what the command took.

A warming that needs a copy cache starts from that cache's newest snapshot
each time, and first deletes the outputs of its own last run. It waits for
every warming it needs that is about to run, and runs again once a cache it
needs has a newer snapshot than it started from. The warmings of
caches may not need each other.

### Workspaces that only read

A new workspace whose mode sets
[`builds = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
takes no warmed cache's outputs. Its agents neither build nor run tests, so
it clones no snapshot, even a current one, and never waits for a warming.
Placement on the network gives no weight to how warm each machine's caches
are, and its launch neither requests nor speeds up a warming. The built-in
`review`, `audit` and `plan` modes start this way. A workspace that skips
setup or works at a commit still clones the snapshots when its mode builds.

Everything else stays as it is: the workspace checks out the commit it was
asked for, runs setup unless skipped and uses its shared caches, and its
launch waits for the queue's limits as any other. A space with
[read access](workspaces.md#give-a-space-access-to-a-worktree) to another
worktree leaves that worktree's outputs as they are.

### Outputs outside the worktree

Point the outputs that a tool keeps outside the worktree at a path inside it,
such as `xcodebuild -derivedDataPath build/DerivedData`, or at a copy cache's
`{cache.NAME}`. Workspace removal then deletes them too.

### Remove a warmed cache

Removing the repository, or the cache's `warm` command, stops a running
warming. It deletes the cache's worktree, snapshots, copy and log, and keeps
anything else in `.seed`. Shoal marks `.seed` and each cache's worktree's Git
metadata with the repository. It neither warms in nor deletes a cache whose
marks are missing.

Releases before named caches kept one seed directly in `.seed`. Shoal deletes
that seed's worktree, snapshots and log, and warms each cache anew.

## Caches

Each [`[caches.NAME]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#caches) is a directory that `{cache.NAME}` names
in `[env]`, so every process Shoal starts in a workspace uses it, and so does
each warming.

### Exclusive caches

Give a cache `access = "wait"` or `access = "none"` when its tool neither
locks its directory nor shares it. One command or warming at a time holds the
cache, and `{cache.NAME}` is unset for all work that does not name it in
`caches`:

```toml
[env]
RELEASE_DIR = "{cache.release}"

[caches.release]
access = "wait"

[commands]
release = { cmd = ["./release.sh"], caches = ["release"] }
```

| `access` | While another holds the cache, a command |
|---|---|
| `"wait"` | waits in the [queue](queue.md) until the holder ends, whatever its `patience` and with `--now` too |
| `"none"` | runs at once in an empty directory of its own, which Shoal deletes once the command ended |

The cache is a directory in the repository directory's `.caches/exclusive`. A
workspace whose config still shares the cache keeps to `.caches/shared`, so it
never writes the directory a command holds.

A command takes every exclusive cache it needs as it starts, and holds none
while it waits. It keeps them until all its processes are gone, also when it
is cancelled or the daemon restarts. Commands of higher rank go first, and
ahead of a warming that nothing waits for. A running warming of the cache
finishes first, at the rank of the command that waits for it. Warmings always
wait for the caches they need.

A `shoal run` inside another shares the caches of the outer one, so name them
there. New worktrees and CI jobs cannot name an exclusive cache: a workspace's
agent and terminals would hold it for as long as the workspace lasts. Name it
in the entry of the command that needs it instead.

### Shared caches

A cache with `access = "shared"`, the default, is a directory in the
repository directory's `.caches/shared`, which every workspace of the
repository uses at once.

The [CI cache](ci.md#cache) keeps its entries in the shared cache
`runner.actions`.

`shoal cleanup caches` and [disk space](load.md#disk-cleanup) cleanup empty a
repository's shared and exclusive caches, configured or not. They do so only while none of
its tracked executions and no warming of it runs. They keep `preset.cargo` and
`preset.xcode-files`, which hold only the [presets'](#build-tool-presets) own
files. Disk space cleanup records a `caches_emptied` alert. Processes started
with an exported environment are not tracked, so they do not keep a cache from
being emptied.

### Private copies

A cache with `access = "copy"` gives each worktree its own directory in
`.caches/private`, named by the worktree's ID. With `warm`, a new worktree's
copy starts as a clone of the cache's snapshot; without it, it starts empty.
A [copy](create.md#copies) of a live workspace clones that workspace's copies
instead, and clones them again when `shoal refresh` copies its files again.
What the worktree's commands write stays in its copy, which they keep until
the worktree goes. A space without a worktree has no worktree, so it leaves a
variable that names a copy cache unset.

Removing a worktree deletes its copies. Cleanup deletes the copies that
belong to no worktree of the repository.

The daemon creates each directory when it starts a process or exports the
environment. It marks `.caches` with the repository. It refuses to start a
process while an unmarked `.caches` is in the way.

Removing the repository deletes `.caches`.

## Temporary directories

Every space has its own directory for temporary files, in the repository
directory's `.tmp`, named by the space's ID. Each of these gets it as
`TMPDIR`, so their scratch files stay out of the shared `/tmp`:

- every process Shoal starts in a workspace;
- its hooks, other than `hooks.post_remove`;
- `shoal internal env`;
- a space's agent.

A `TMPDIR` in `[env]` replaces it.

The daemon creates the directory when it starts a process in the workspace,
exports its environment or records the space. Only you can read it. For a
registration without a repository directory, the daemon reserves one. It marks
`.tmp` with the repository, and refuses to start the process or space while an
unmarked `.tmp` is in the way.

A space without a repository has its directory in the `.tmp` of the `root_dir`
it started in. It stays there when `root_dir` changes, until
[`repo move`](repo.md#move-repositories-to-a-new-root) takes it along. The
daemon marks that `.tmp` with its state directory. A daemon with another state
directory that shares `root_dir` neither uses nor deletes it, and starts no
space without a repository there.

Shoal keeps nothing in it. Removing the space deletes the directory without a
checkpoint. Cleanup deletes the directories that belong to no space of the
repository, or to no space without a repository. Removing the repository
deletes `.tmp`.
