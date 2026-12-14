# CI

This file covers the machines and images Shoal's CI runs on and the workflows
in `.forgejo/workflows/`. AGENTS.md says what to do when a check fails.

## Required checks

`ci.yml` runs on pull requests and pushes to `main`. Its required checks are
these jobs:

- `rust` runs `cargo fmt --check`, Clippy, `cargo nextest run` with the `ci`
  profile and `cargo test --doc`.
- `scripts` runs the Python scripts' tests, the Python package's tests and
  the checks below that read only the manifests and sources, whatever the
  change affects.
- `crates` checks that each package builds alone for the host's musl target,
  with cargo-zigbuild, which also checks the shipped code against musl's libc
  types. It checks that each crate whose manifest sets `wasm32 = true` under
  `[package.metadata.shoal]` builds for `wasm32-unknown-unknown`, as a browser
  runs it. It runs the ownership module's tests and each binary's allocator
  tests on musl.

`crates` runs only what a change needs, which `scripts/crates_checks.py`
decides. A PR checks alone only the packages whose own build it changes: those
whose files outside their tests it changes. It leaves out the dependents'
musl builds alone, which a dependency's change can break through the features
they enable. A dependency's change can also break a wasm build, such as with
code only Unix builds, which no musl check sees, so a PR checks for wasm every
marked package whose build it changes or that depends on one. A change to the dependencies checks every package. A change to
`Cargo.lock` counts only when its external packages change, since an edit that
only records a member's path dependencies comes with that member's manifest.
A musl test runs when a change touches the code it tests, and on `main` also
when it changes the dependencies. A change to the job itself runs everything.

`ci.yml`'s `macos` job checks macOS code on a [Shoal runner](#shoal-runners)
on a Mac, through its `shoal-macos-arm64` label. It runs on pushes to `main`
and on dispatches, never on PRs, so a PR never waits for a Mac. The release waits for its status on
`main`, so a macOS build or link failure shows before a release does.

A push runs only what its changes need, which `scripts/macos_checks.py`
decides. A change that can affect a package with macOS code gets `cargo
check`, which compiles the code only macOS builds. One that changes the
dependencies or macOS code also links the binary, and runs the tests of the
packages whose macOS code it changes. A change to the Python package runs its
tests, on the Python 3.9 that macOS ships, the oldest it supports. A dispatch
runs everything.

`ci.yml`'s `spec (quint)` job is not required. It checks the Quint specs, as
[space states](design/states.md#the-spec) describes, on the Docker runner,
whose image carries Bun and Quint. A PR checks the specs it changes, those
whose corpus of traces it changes, and those that import them, in parallel;
pushes to `main` and dispatches check every spec. The
`spec (fresh traces)` job, also not required, replays traces of new random
seeds on pushes to `main`, as [replay](design/states.md#replay) describes.
It limits Cargo to one build job to reduce peak memory use when other
builds share the Docker runner.

The `scripts` job runs `scripts/check_stored_json.py`. It refuses the SQL that
[stored JSON](design/daemon.md#stored-json) rules out, in the SQL files and
Rust string literals of every package's `src/` and `tests/`, and names each
one's file, line and function.

It also runs `scripts/check_transitions.py`. It refuses a write to a lifecycle
column outside its declared transition, and a `state`, `status` or `phase`
column of the schema declared neither as a lifecycle nor as an observation, as
[transactions](design/daemon.md#transactions) say. It skips the columns
`scripts/state_columns.toml` lists.

It also runs `scripts/check_typed_columns.py`. It refuses a column of a
generated schema that is neither a record nor one SQL or a declared
[reference to a record](design/daemon.md#references-across-the-boundary)
enforces, as [stored JSON](design/daemon.md#stored-json) says, and names
each one's schema and table. It skips the columns
`scripts/typed_columns.toml` lists, refuses an entry there that names no
such column, and on a PR one that the base's list lacks.

It also runs `scripts/check_table_owners.py`. It refuses a write to a store
table from production code of a crate other than its owner, a table
`scripts/table_owners.toml` does not name once, and an exception there that
matches no write, as [table owners](design/daemon.md#table-owners) say. It
also refuses the public writer of a core record kind made outside its owner
and `shoal-store`'s test-support seeds, a public writer that the listing's
`[writers]` does not name, and an entry there that no kind declares or whose
owner is no crate, as [live state](design/daemon.md#live-state) says.

It also runs `scripts/check_triggers.py`. It refuses a trigger of a generated
schema whose body does more than call the journal's functions, as the
[journal](design/daemon.md#journal) says, and names each one's schema and line.

It also runs `scripts/check_assert_messages.py`. It refuses an `assert!` over
`.contains(` that passes no message, in every package's `src/` and `tests/`,
and names each one's file and line.

It also runs `scripts/check_cli_decisions.py`. It refuses `shoal-cli`
production code that names config resolution, the store or `shoal-git`, as
AGENTS.md's [Crates](../AGENTS.md#crates) rules say, and names each file and
line. It skips the files `scripts/cli_decisions.toml` lists, and refuses an
entry there whose file names none of these.

It also runs `scripts/check_process_globals.py`. It refuses production code
that keeps process-global state, as AGENTS.md's [Code](../AGENTS.md#code) rules
say: a static that holds what can change, a read of the environment outside a
startup module, and a change to the environment. It names each one's file and
line. It skips what `scripts/process_globals.toml` lists, and refuses an entry
there that matches nothing.

It also runs `scripts/check_libc.py`. It refuses each `libc` item, a call,
type or constant, that a Rust file of the repository names, tests included, as
AGENTS.md's [Code](../AGENTS.md#code) rules say. It names each one's file, line
and item. It also refuses a glob import of `libc` and another name for it,
which would hide those items. It skips what `scripts/libc_uses.toml` lists, and
refuses an entry there that matches nothing.

It also runs `scripts/check_spec_imports.py`. It refuses a Quint file or an
import that [space states](design/states.md#the-spec) rules out, and names each
file.

A PR's `rust` job builds, lints and tests only when it changes a package or a
file every package's build reads. It runs the tests of the packages
`scripts/affected_packages.py` names: those the PR changes and the packages
that depend on them.

The root package depends on every crate, so its integration tests would run on
every PR. A PR that changes only crates `scripts/integration_tests.toml` lists
runs only the modules it names for them, with those of the integration test
files the PR changes.

`shoal run test-affected` runs the same selection of tests locally.

On `main`, `crates` checks every package, since it guards the shipped binary,
and `rust` runs everything. `crates` compares a push with the previous `main`
head only to choose its musl tests. A dispatch, a new or force-pushed branch,
and a base a job cannot fetch run everything.

A draft PR runs no checks. Taking it out of draft starts one run: `shoal ready`
does this by removing the `WIP:` title prefix.

The release workflow's PR and version commit skip the checks, as
[distribution](design/distribution.md#checks) explains.
[releases.md](releases.md) says how to make a release.

## Shoal runners

The `rust` job and `flaky.yml`'s job run with `runs-on: shoal` on Shoal
runners, and the `macos` job on those of Macs, because they gain from the seed
build below. A Shoal runner is any
Linux or macOS machine whose Shoal has `runner.enabled` for this repository.
It needs:

- Rust at `rust-version`, with Clippy, rustfmt and cargo-nextest. The jobs
  check each of these.
- The tools the tests spawn, installed on the host. They are the tools
  `.forgejo/ci-image/Containerfile` installs for the tests. Shoal runners need
  no Zig, cargo-zigbuild or musl targets.

The test fixtures' daemons commit SQLite with fsync under `TMPDIR`, which Shoal
puts in the repository directory. Where that disk stalls on fsync, the
machine's local config sets `TMPDIR` in `[env]` to a tmpfs.

Each job runs in a workspace at its commit that starts from the `cargo`
preset's seed build of `main`. It has no checkout step and rebuilds only what
its commit changed. Keep settings that change Cargo's fingerprints out of the
workflows. The runner sets `CI`, under which Cargo turns incremental
compilation off, so those jobs set `CARGO_INCREMENTAL=1` to build as the seed
did.

## Docker runner

Jobs that gain nothing from the seed build run on the Docker runner. Examples
are jobs that only query the forge, build nothing, or build with feature sets
the seed lacks. The `crates` job also needs the image's Zig and musl targets.

Jobs with `runs-on: docker` can run on the standalone Forgejo runner on
Proxmox or on any [Shoal runner with a container runtime](reference/ci.md#container-jobs).
Jobs that need host mounts use `runs-on: [docker, linux-amd64]`. Only the
Proxmox runner advertises both labels. It mounts the Cargo caches for jobs
that build in `/ci-target` and allows the review bot to mount its authentication
directories. Shoal uses `linux-x86_64` on x86 Linux hosts.

Except for the review bot, Docker jobs use the image built from
`.forgejo/ci-image/Containerfile`,
`git.henriknordvik.com/hn05/ci-shoal:<rust version>`, so a run installs
nothing. New tooling for them goes into the Containerfile. Keep the workspace's
`rust-version` in `Cargo.toml`, the Containerfile's `ARG RUST` and all workflow
image tags in sync.

### Publish the CI image

[`ci-image.yml`](../.forgejo/workflows/ci-image.yml) builds on pushes to
`main` that change the image directory, release targets or publisher workflow.
It runs directly on a Linux x86_64 Shoal host with Docker and Buildx.
The job archives the tracked image directory and release target list from
the commit. Shoal may schedule a seed build first.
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

[Forgejo 17](https://forgejo.org/docs/v17.0/user/actions/reference/#jobsjob_iduses)
supports calls to workflows in public repositories. Register a Shoal runner
with the same host tools and labels, and set the caller's repository secret
for its owner. Save this example as `.forgejo/workflows/ci-image.yml`,
replace `COMMIT` with the full reviewed Shoal commit ID and include all
build inputs in the push filter.

```yaml
on:
  push:
    branches: [main]
    paths:
      - .forgejo/ci-image/**
      - .forgejo/workflows/ci-image.yml
      - '**/package.json'
      - pnpm-lock.yaml
      - pnpm-workspace.yaml
      - patches/**
  workflow_dispatch:

concurrency:
  group: publish-ci-quay
  cancel-in-progress: false

jobs:
  publish:
    if: github.ref == 'refs/heads/main'
    uses: HN05/shoal/.forgejo/workflows/publish-ci-image.yml@COMMIT
    with:
      image: ci-quay
      tag: node26.12.1-rust1.99
      build_args: PNPM=12.14.0
    secrets:
      CI_IMAGE_TOKEN: ${{ secrets.CI_IMAGE_TOKEN }}
```

The [publisher](../.forgejo/workflows/publish-ci-image.yml) pushes under
the caller's owner on `git.henriknordvik.com`. It defaults to
`.forgejo/ci-image/Containerfile` and its `ARG RUST` tag. Set `containerfile`
to override the path. List one nonsecret `KEY=value` per line in `build_args`.
Keep Quay's PNPM version in sync with `package.json`. Quay copies the entire
workspace, so the example omits `with.paths` to archive the full commit.
For a smaller context, pass one tracked path per line as Shoal does.

### Rust and Cargo caches

Rust follows current stable, so the code can use its newest features. CI
builds with the locked dependencies.

The Shoal runners' machines install the same Rust.

The Docker jobs' Cargo builds share the runner-mounted `/ci-target` through
`.forgejo/scripts/lock-target-dir.sh`, as the Containerfile describes. They
also share the runner's Cargo registry and Git caches, and the image keeps
Cargo's lock on them in the shared registry, so jobs take turns to unpack a
crate. Cargo fingerprints a slot's units by their files' contents, so a job
rebuilds only the units its change alters, whichever branch built the slot
last. Every job that builds in a slot fingerprints that way, since switching
between mtime and content fingerprints rebuilds every unit. Content fingerprints are
unstable: the lock script runs cargo as nightly, and lets rustc take only the
checksum flag, so the code still builds as on stable. A build script's
`rerun-if-changed` still goes by mtime, so the workspace's packages have no
build scripts.

## Where each platform builds

Each platform's release binaries build on that platform. `release.yml` builds
the Linux targets on the Docker runner, statically against musl with Zig, and
the macOS targets on the Mac runner with Apple's toolchain, which also signs
them. `.forgejo/scripts/build-release.sh` refuses a target on any other
platform, and a binary that kept its symbols, since rustc only warns when it
cannot strip one.

## The Mac runner

The release's macOS jobs run with `runs-on: macos` on the Mac's Forgejo
runner, which other repositories share. It runs jobs on its host, as its user,
with that user's Xcode. A job that needs it waits while the Mac is offline.
While the Mac's Shoal has `runner.enabled` for this repository, its Shoal
runner, which registers `macos`, also takes these jobs.

`.forgejo/scripts/macos-toolchain.sh` installs the Rust toolchain at
`rust-version`, cargo-nextest and rcodesign in `~/ci/shoal`, apart from any
Rust of the Mac's user, and the jobs build in target directory slots there.
The Mac needs Xcode, and the tools the tests spawn.

## Other workflows

None of these is a required check.

- `deps.yml` runs weekly, and on `shoal ci run deps.yml --branch main`. It
  rewrites one evergreen `tracking` issue, found by the marker comment in its
  body, with `cargo audit` findings and the outdated direct dependencies of
  every workspace member. Findings do not fail it; a tool that could not run
  does.
- `release-build.yml` runs only on `shoal ci run release-build.yml --branch
  <branch>`, and builds every release target there, each on its own
  platform.
- `flaky.yml` runs `cargo nextest run` repeatedly on `main` every night, and on
  `shoal ci run flaky.yml --branch main`. It rewrites the evergreen `Flaky test
  report` issue with every test that failed, and a failure fails the run. The
  run log keeps each failed test's output for the issue that fixes it.
- `review.yml` posts an advisory review-bot review, with `.review/review.md`
  as its project brief. AGENTS.md says when a PR gets one, and a release PR
  gets none. `review/default` runs the reviewer the `REVIEW_AGENT` variable
  names, else Codex, and `review/claude` and `review/codex` combine. A run removes its request label
  as it starts, while `review/none` stays. Claude and Codex use independent
  queues, so one review of each can run at once.

The review workflow follows review-bot's latest `main` commit.

`.forgejo/scripts/labels.py` creates the repository's label scheme, which
`shoal repo labels` lists.
