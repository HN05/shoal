# CI

For a failing run, follow [the contributor guide](../AGENTS.md#ci).
For commands and runner setup, see [CI reference](reference/ci.md).

## Required checks

[ci.yml](../.forgejo/workflows/ci.yml) checks ready PRs, the
[merge queue](design/links.md#the-merge-queue)'s candidates on
`shoal/queue/main` and pushes to main. Drafts wait until ready.
[Release bumps](design/distribution.md#checks) follow a separate validation
path.

| Job | What to check when changing it |
| --- | --- |
| rust | Format, lint, nextest and doctests. PRs select affected packages and skip an [attested](#attested-checks) head. Candidates and main run the full suite. |
| scripts | Python tests and source checks run even for changes outside Rust packages. |
| musl-tests | Ownership and allocator tests execute on Linux. [Selection](../scripts/crates_checks.py) depends on the code under test and, for candidates and main, workspace dependencies. PRs skip an [attested](#attested-checks) head. |
| spec (quint) | [The specs](#the-specs) a change reaches. |
| macos | Main and manual dispatch only. [Selection](../scripts/macos_checks.py) covers platform builds, linking, tests and Python compatibility. A run either checks or builds, never both, and its log gives each step's time. Releases wait for this job too. |

To select what to check, a PR compares with its base and a push to main
with main's previous head. A candidate compares with main's head, which it
builds on, and checks everything once main has moved past it. The `tested` job skips the gate on a push to main
whose commit already has passing `(push)` statuses of rust, scripts,
musl-tests and spec (quint), as a candidate the queue landed does, so that
commit runs only macos. A commit that reached main another way, such as
through the forge's merge button, runs every job, so
[release.py](../scripts/release.py) finds the statuses it waits for.

For an unattested musl check, the Docker gate runs the same selector as
[the Linux job](../.forgejo/scripts/musl-tests.sh). An empty selection
reports success on Docker under the same required name. Otherwise the
Linux job selects its tests against the base the gate checked. A dispatch,
a missing base or a failed selection runs every musl test on Linux.

The macos job builds with the features the tests' dependencies enable too. A
release is the first to compile macOS code without them, so code that needs
such a feature fails there. To find that earlier, dispatch
[release-build.yml](#other-workflows).

A batch of the queue can hold several PRs, so a macos failure on main opens
or comments on the `main-broken` issue titled `macos fails on main`.

A library without doc tests sets `doctest = false` under `[lib]`, so the doc
test step starts rustdoc only for those that have some. `cargo test --doc`,
which `shoal run doctest` runs, ignores the setting.
[check_doctests.py](../scripts/check_doctests.py) refuses the setting where it
would skip a doc test.

Run `shoal run rust` to reproduce PR selection. Keep inputs in
the package that uses them or its dependencies so
[affected_packages.py](../scripts/affected_packages.py) finds consumers.
The root depends on every crate. Update
[integration_tests.toml](../scripts/integration_tests.toml) when a listed
crate needs another integration module. A missing comparison base forces
full checks.

#### Overlapping test runs

`test-affected`, [repeat_tests.py](../scripts/repeat_tests.py) and
`flaky_rounds.py` can run at the same time in one workspace, and beside other
Cargo builds. Do not remove the target directory under them, as `cargo clean`
does. Each run gets a private target directory in
`target/private-outputs`, through
[private_outputs.py](../scripts/private_outputs.py). It holds hard links to the
final files. The usual build directory keeps the compiled units, which all runs
share. A forwarded `--target-dir` gets the private directory below it.

A bare `cargo` command and `shoal run test` use `target/debug/shoal`. Do not
overlap two of those. A build of other packages, such as with `-p shoal`, can
resolve other features. Cargo then points that path at another binary, even
when nothing needs compiling. Tests still running fail with "the shoal
executable this process runs … is gone". `test` stays a bare `cargo nextest`
command because `shoal run` limits the threads only of
[a command that runs nextest itself](reference/setup.md#cargo).

A killed run's directory stays, with the old binaries in it, until the next
run starts.

For offline Rex tests, point `SHOAL_TEST_REX_ARCHIVE` at the pinned Linux
archive or macOS disk image. CI sets it to `download`. Without a value,
tests can use a local installation and skip incompatible clients.

### Attested checks

`shoal run rust` and `shoal run musl-tests` run the scripts that the `rust`
and `musl-tests` jobs run, [ci_rust.py](../scripts/ci_rust.py) and
[musl-tests.sh](../.forgejo/scripts/musl-tests.sh). Under `[ci.attest]` in
[.shoal.toml](../.shoal.toml), a pass at a committed head
[attests](reference/run.md#attest-a-ci-check) the check on that commit.
`shoal run musl-tests` fails off Linux, which cannot run the musl binaries.

On a PR's run, the gate looks for `shoal/attest/rust` and
`shoal/attest/musl-tests` on the head with
[the attested action](reference/ci.md#attested-checks). Each attested job
then runs on the runner that ci.yml's `ATTESTED_RUNNER` labels, where its
steps skip and it passes under its own name. A missing attestation or a failed
lookup leaves the usual test selection in place. The gate reads the statuses
when the run starts, so an attesting run that finishes after the push comes
too late. scripts and spec (quint) always run. Candidates, pushes to main
and dispatches never use attestations.

The action takes any successful status of the context on the exact commit.
Shoal posts it as the agent account, only for a run of the whole command that
started and ended at a clean committed head. Anyone else who may post a
commit status could post one too; they could also change ci.yml. A fork's PR
cannot post one.

### Source checks and exceptions

Use the failing step in the workflow to find its check. Keep exceptions
narrow and remove them with the last matching use. The checks reject
stale entries.

| Boundary | File under [scripts](../scripts) |
| --- | --- |
| Crate dependencies and record ownership | `crate_dependencies.toml`, `record_writers.toml` |
| CLI access to config resolution, storage or Git | `cli_decisions.toml` |
| Mutable globals and environment access outside startup | `process_globals.toml` |
| Fixed numbers in [scheduling by measurements](design/queue.md#feedback) | `scheduling_constants.toml` |
| Direct libc use, including tests | `libc_uses.toml` |
| Readings of the machine, with what tests get instead | `host_readings.toml` |
| Plain time limits on waits in tests | `hang_guards.toml` |

For API changes, check the [protocol version and generated contract](design/apps.md#the-committed-contract).

### The specs

`spec (quint)` checks the [specs](design/states.md#the-spec), corpora and
importers a change reaches, or every spec on a dispatch. Nightly
[specs.yml](../.forgejo/workflows/specs.yml) checks every spec and replays
fresh random traces of each spec with a corpus. Each of its two jobs opens or
comments on an issue of its own when it fails. Dispatch it with
`shoal ci run specs.yml --branch main`.

A changed spec is simulated with 20,000 random traces, and a change of the
check itself simulates every other spec with 2,000. The nightly run, a
dispatch of `ci.yml` and `python3 scripts/check_specs.py` simulate every spec
in full.

## The merge queue

PRs land through the merge queue that [.shoal.toml](../.shoal.toml) turns
on. The owner queues a PR with `shoal merge`, which labels it `merge`. A
candidate lands once its rust, scripts, musl-tests and spec (quint) statuses
pass, as `[merge.queue] checks` names them. No agent watches main's runs:
macos and the [nightly workflows](#other-workflows) open issues for the
failures they find.

The queue reads `checks` from main, so a candidate that renames a gating
check posts a status the queue never sees, and waits forever. Land such a
rename, with its change to `checks`, through the forge's merge button.
[test_merge_queue_checks.py](../scripts/test_merge_queue_checks.py) keeps
the names in step.

## Shoal runners

Enable [the runner](reference/ci.md#runner) on trusted Linux or macOS hosts.
Use `shoal` for host builds, `[shoal, linux]` to execute musl binaries and
`[shoal, macos]` for macOS CI. Release signing also needs the
[Mac runner](#the-mac-runner).

The test fixtures' daemons commit SQLite with fsync under `TMPDIR`, which Shoal
puts in the repository directory. Where that disk stalls on fsync, the
machine's local config sets `TMPDIR` in `[env]` to a tmpfs.

A stalled disk or memory pressure can hold every process on a runner for
minutes. A time limit that counted that time would fail a healthy test, and a
wait without one would hang until nextest kills the test, with a log that
names no cause. So every wait in a test that only guards against a hang goes
through `shoal-core`'s `test_support::stalls`: `guard` takes what the test
waits for and the future, `receive` a channel, `wait_while` a `Condvar`, and
`HangGuard` bounds a polling loop. They leave the time the machine stalls
out, which a probe under `TMPDIR` measures, and a test that hangs while the
machine keeps up fails after a minute with a panic that names the wait and
its caller. A wait on a child process that runs guarded waits of its own
takes a longer limit through `guard_within` or `receive_within`. Such a child
can name its own hang: `test_support::steps` prints the step it has reached,
from a thread that a blocked runtime does not hold. The time limit of the daemon's [file access
checks](design/repositories.md#stalled-directories) leaves stalls out the same
way in test builds.

A test of a time limit itself pauses Tokio's clock, which `guard` and
`HangGuard` count on, while `receive` and `wait_while` block the thread and
count on the system's clock. A paused clock skips ahead while the test waits
on blocking work, so a `guard` would run out at once, and a helper that
paused tests call waits without one. `scripts/check_hang_guards.py` refuses a
`timeout`, `recv_timeout`, `wait_timeout`, `Instant` deadline, bound on
`elapsed()` or race with `sleep` in test code outside a paused clock, unless
`scripts/hang_guards.toml` lists its function with the reason.

Each job runs in a workspace at its commit, with no checkout step. A release
job whose release commit differs from the workspace's checks that commit out
in the workspace.

### Jobs that start from the seed

Rust, macOS and flaky-test jobs reuse main's Cargo outputs. Preserve
`CARGO_INCREMENTAL=1` under CI and avoid changing fingerprint inputs or
the whole `preset.cargo-target` cache warms again. On the host, install Rust at the workspace's
`rust-version`, Clippy, rustfmt, cargo-nextest and the test tools listed
in the [Containerfile](../.forgejo/ci-image/Containerfile).

### Jobs that build in target directory slots

For other targets, profiles or feature sets (releases, isolated crates,
musl tests and fresh traces), use [ci-toolchain.sh](../.forgejo/scripts/ci-toolchain.sh).
It installs tools and shares Cargo downloads under `~/ci/shoal`. Provide
Python 3, curl, Git and a Linux C toolchain or Xcode.

#### Target directory slots

Take a `CI_TARGET_DIR` slot with [lock-target-dir.sh](../.forgejo/scripts/lock-target-dir.sh)
in the **same shell** that builds. The lock ends when that shell exits.
Keep incremental compilation and debug info off across users of the slot.
Use content fingerprints throughout so switching worktrees reuses units.
Switching back to mtimes invalidates them.

Checksum freshness is unstable. The lock script sets Cargo's channel to
nightly to enable it. The [rustc wrapper](../.forgejo/scripts/rustc-checksums.sh)
allows the checksum flag while blocking nightly language features, so the
code still builds on stable. Build scripts still use mtimes
for `rerun-if-changed`, one reason to avoid them here.

## Docker runner

Use `runs-on: docker` for checks and publication steps that need no host
workspace. In particular the release publisher pushes to the forge, which
a Shoal workspace job cannot do through Shoal. Keep tools in the
[image](../.forgejo/ci-image/Containerfile) and avoid host mounts so both
standalone and [Shoal container runners](reference/ci.md#container-jobs)
can take the job.

### Publish the CI image

[`ci-image.yml`](../.forgejo/workflows/ci-image.yml) builds on pushes to
`main` that change the image directory or publisher workflow.
It runs directly on a Linux x86_64 Shoal host with Docker and Buildx.
The job archives the tracked image directory from the commit.
Shoal may schedule a seed build first.
It needs neither a previous CI image nor Cargo build outputs.

Create a Forgejo access token for `hn05` with only `write:package` under
**User Settings → Applications**. Store it as `CI_IMAGE_TOKEN` under
**Repository Settings → Actions → Secrets**. Only the push step receives
the secret. It writes Docker authentication in a private temporary directory
and removes the directory on exit. This workflow has no pull request trigger.
Restrict workflow edits to trusted contributors who may use repository secrets.

To bootstrap or refresh the registry, run **Publish Shoal CI image** from
Actions on `main`. The job tags the image with the Containerfile's Rust version.
With `force_pull: false`, runners reuse local tags. After a same-tag update,
pull the published tag into each other runner's image store before rerunning
jobs. The build updates the publishing host's Docker tag directly.

For a Rust upgrade, merge the Containerfile change first. Wait for the
publisher to succeed and verify that runners can pull the new tag. Then
update the workspace Rust version, host toolchains and workflow image tags.
Ordinary CI runs independently and may start before publishing finishes.
The publisher refuses to tag a stale build if the host's local `origin/main`
already has newer image inputs. Run it again on current `main` if needed.

### Publish from another repository

On Forgejo 17 or later, adapt [the caller workflow](../.forgejo/workflows/ci-image.yml).
Replace the local [publisher](../.forgejo/workflows/publish-ci-image.yml)
path with the following line, substituting a reviewed full Shoal commit ID.

```yaml
uses: HN05/shoal/.forgejo/workflows/publish-ci-image.yml@COMMIT
```

Configure the same host tools and labels
and a package token for the caller's owner. Include every build input in
the push filter. Set `image` and, if needed, `containerfile` and `tag`
(defaults to `ARG RUST`). Give one nonsecret `KEY=value` per line in
`build_args`. Omit `paths` for a full archive or list tracked paths one
per line.

## Where each platform builds

`release.yml` builds the Linux targets on any Shoal runner, Linux or Mac,
statically against musl with Zig. It builds the macOS targets on the
[Mac runner](#the-mac-runner) with Apple's toolchain, which also signs them,
since linking for macOS needs Apple's SDK. `.forgejo/scripts/build-release.sh`
refuses a macOS target off a Mac, and a binary that kept its symbols, since
rustc only warns when it cannot strip one.

## The Mac runner

The release's macOS jobs run with `runs-on: macos` on the Mac's Forgejo
runner, which other repositories share. It runs jobs on its host, as its user,
with that user's Xcode. A job that needs it waits while the Mac is offline.
While the Mac's Shoal has `runner.enabled` for this repository, its Shoal
runner, which registers `macos`, also takes these jobs.

These jobs build with the toolchain that `.forgejo/scripts/ci-toolchain.sh`
installs, as [jobs that build in target directory
slots](#jobs-that-build-in-target-directory-slots) do. They run outside a Shoal
workspace, so their slots are in `~/ci/shoal/target`. The Mac needs Xcode, and
the tools the tests spawn.

## The flaky-test hunt

Nightly [flaky.yml](../.forgejo/workflows/flaky.yml) repeats the whole suite
on Linux and on macOS. Each platform's job opens a new issue when a test
failed or a round broke. The run log holds each failure's output.
[flaky_rounds.py](../scripts/flaky_rounds.py) runs half the rounds without
load and half beside one busy loop per CPU, since many tests fail only when
they get too little CPU time. On Linux, the tests and the loops of a loaded
round share half the CPUs, so the runner's other work keeps the rest. macOS
cannot limit a process to some CPUs.

The next night cancels a job that still waits for a Mac.

To hunt on a branch, dispatch it with `--input rounds=1`. Only a run on main
opens issues. To repeat single tests, use
[repeat_tests.py](../scripts/repeat_tests.py).

## Other workflows

Dispatch with `shoal ci run release-build.yml --branch main`, substituting
the workflow and branch you need.

- `release-build.yml` checks all release targets without publishing.
- Weekly `deps.yml` updates the tracking issue. Tool failures fail the job.
  Audit findings go in the report.
- Nightly `flaky.yml` [hunts flaky tests](#the-flaky-test-hunt).
- Nightly `crates.yml` checks packages alone on musl, with and without tests,
  so feature unification cannot mask a missing dependency. It also checks
  opted-in Wasm crates. Each failed run opens a new issue. Treat it as an
  ordinary bug.
- Nightly `specs.yml` checks [the specs](#the-specs).
