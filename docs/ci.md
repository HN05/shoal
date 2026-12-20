# CI

This file covers the machines and images Shoal's CI runs on and the workflows
in `.forgejo/workflows/`. AGENTS.md says what to do when a check fails.

## Required checks

`ci.yml` runs on pull requests and pushes to `main`. Its required checks are
these jobs:

- `rust` runs `cargo fmt --check`, Clippy, `cargo nextest run` with the `ci`
  profile and `cargo test --doc`. It also checks that the committed
  [generated files](design/apps.md#the-committed-contract) match the source.
- `scripts` runs the Python scripts' tests, the Python package's tests and
  the checks below that read only the manifests and sources, whatever the
  change affects.
- `crates` uses cargo-zigbuild to check each package alone for the musl
  target of the runner's architecture, on Linux or macOS. It runs `cargo
  check` and `cargo check --tests` separately so a package's dev-dependencies
  cannot mask missing production features and other packages cannot supply
  features its tests need. It checks that each crate whose manifest sets
  `wasm32 = true` under `[package.metadata.shoal]` builds for
  `wasm32-unknown-unknown`, as a browser runs it.
- `musl-tests` runs the ownership module's tests and each binary's allocator
  tests on musl. It asks for `[shoal, linux]`, since only Linux runs the musl
  binaries the tests build.

`crates` and `musl-tests` run only what a change needs, which
`scripts/crates_checks.py` decides. A PR checks the tests of each package it
changes. For packages where the PR changes files outside the tests, it also
checks the production build and any marked wasm builds that depend on that
code. A push to `main` checks every package to catch failures specific to a
dependent's feature set.

A change to the workspace dependencies checks every package. A change to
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

The `rust` and macOS jobs set `SHOAL_TEST_REX_ARCHIVE=download`, so the
`shoal-terminal` tests of the dedicated Rex server and its native client run
against the pinned release on Linux and macOS. Each test installs the pinned
archive or disk image in a temporary directory and launches the server. The
disposable server test also checks the macOS bundle with `codesign --verify
--strict`. For an offline run, set the variable to the path of the pinned disk
image or Linux archive. With the variable unset, the tests copy a local Rex
installation if available, and the client test skips a release that speaks
another API revision.

`ci.yml`'s `spec (quint)` job is not required. It checks the Quint specs, as
[space states](design/states.md#the-spec) describes, on a
[Docker runner](#docker-runner), whose image carries Bun and Quint. A PR
checks the specs it changes, those whose corpus of traces it changes, and
those that import them, in parallel; pushes to `main` and dispatches check
every spec. The `spec (fresh traces)` job, also not required, replays traces
of new random seeds on pushes to `main`, as [replay](design/states.md#replay)
describes. It runs on a [Shoal runner](#shoal-runners), with the image's
version of Quint.

The `scripts` job runs `scripts/check_record_writers.py`. It refuses the
public writer of a core record kind made outside the crate that
`scripts/record_writers.toml` names as its owner and `shoal-store`'s
test-support seeds, a public writer the listing does not name, and an entry
that no kind declares or whose owner is no crate, as
[record kinds](design/daemon.md#record-kinds) say.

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

It also runs `scripts/check_rpc_contract.py` on a PR. It refuses a change to
the public API's contract since the merge base that does not raise the
protocol above the base branch's, as the
[committed contract](design/apps.md#the-committed-contract) says, and names
each changed method, notification or schema.

It also runs `scripts/check_spec_imports.py`. It refuses a Quint file or an
import that [space states](design/states.md#the-spec) rules out, and names each
file.

A PR's `rust` job builds, lints and tests only when it changes a package or a
file every package's build reads. It runs the tests of the packages
`scripts/affected_packages.py` names: those the PR changes and the packages
that depend on them. It runs the doc tests only when one of those packages
holds a doc test, since rustdoc takes seconds over each package even
without one.

The root package depends on every crate, so its integration tests would run on
every PR. A PR that changes only crates `scripts/integration_tests.toml` lists
runs only the modules it names for them, with those of the integration test
files the PR changes.

`shoal run test-affected` runs the same selection of tests locally.

On `main`, `rust` and `crates` run everything. `musl-tests` compares a push
with the previous `main` head to choose its tests. A dispatch, a new or
force-pushed branch, and a base a job cannot fetch run everything.

A draft PR runs no checks. Taking it out of draft starts one run: `shoal ready`
does this by removing the `WIP:` title prefix.

The release workflow's PR and version commit skip the checks, as
[distribution](design/distribution.md#checks) explains.
[releases.md](releases.md) says how to make a release.

## Shoal runners

Every job that builds the workspace runs on Shoal runners, except the
release's macOS jobs on [the Mac runner](#the-mac-runner). A Shoal runner is
any Linux or macOS machine whose Shoal has `runner.enabled` for this
repository, such as `desktop`, `devmini` or `laptop`. No such job asks for
Docker or a particular machine. Only `musl-tests` asks for Linux, and the
`macos` job for macOS.

The test fixtures' daemons commit SQLite with fsync under `TMPDIR`, which Shoal
puts in the repository directory. Where that disk stalls on fsync, the
machine's local config sets `TMPDIR` in `[env]` to a tmpfs.

A stalled disk or memory pressure can hold every process on a runner for
minutes. The integration tests' and the daemon tests' shared hang guards leave
that time out, so a stall delays them but fails no test. `shoal-core`'s
`test_support::stalls` detects stalls with a probe under `TMPDIR`. A test that
hangs while the machine keeps up still fails at its guard's limit.

Each job runs in a workspace at its commit, with no checkout step. A release
job whose release commit differs from the workspace's checks that commit out
in the workspace.

### Jobs that start from the seed

The `rust` job and `flaky.yml`'s job run with `runs-on: shoal`, and the `macos`
job with `runs-on: [shoal, macos]`, because they gain from the `cargo`
preset's seed build of `main`. Their workspace starts from it and rebuilds
only what its commit changed. Keep settings that change Cargo's fingerprints
out of these workflows. The runner sets `CI`, under which Cargo turns
incremental compilation off, so these jobs set `CARGO_INCREMENTAL=1` to build
as the seed did.

They build with the machine's own Rust, which needs:

- Rust at `rust-version`, with Clippy, rustfmt and cargo-nextest. The jobs
  check each of these.
- The tools the tests spawn, installed on the host. They are the tools
  `.forgejo/ci-image/Containerfile` installs for the tests.

### Jobs that build in target directory slots

`ci.yml`'s `crates`, `musl-tests` and `spec (fresh traces)` jobs,
`release.yml`'s `linux-binaries` job and `release-build.yml`'s `linux` job
build with feature sets, targets or profiles the seed lacks. They
build with the toolchain that `.forgejo/scripts/ci-toolchain.sh` installs in
`~/ci/shoal` on a job's first use, apart from the machine's own Rust:

- Rust at `rust-version`, with Clippy, rustfmt, the Linux musl targets of
  `.forgejo/scripts/release-targets.txt`, `wasm32-unknown-unknown` and, on a
  Mac, the macOS targets;
- Zig and cargo-zigbuild;
- for `spec (fresh traces)`, Bun, Quint and Quint's evaluator at the
  Containerfile's versions;
- on a Mac, rcodesign.

The machine needs Python 3, curl and Git, and on Linux a C toolchain. Cargo's
registry and Git caches are in `~/ci/shoal/cargo`, which every such job on the
machine shares.

#### Target directory slots

These jobs build in the shared cache `ci-target`, which `.shoal.toml` passes
to every job as `CI_TARGET_DIR` through `[env]`.
`.forgejo/scripts/lock-target-dir.sh` takes the first free slot there and
holds it until the step's shell exits, so the step that builds also takes the
slot. Cargo fingerprints a slot's units by their files' contents, so a job
rebuilds only the units its change alters, whichever branch or workspace
built the slot last. Every job that builds in a slot fingerprints that way,
since switching between mtime and content fingerprints rebuilds every unit.
Content fingerprints are unstable: the lock script runs cargo as nightly, and
lets rustc take only the checksum flag, so the code still builds as on stable.
A build script's `rerun-if-changed` still goes by mtime, so the workspace's
packages have no build scripts. These jobs also turn incremental compilation
and debuginfo off alike, so their units match.

## Docker runner

Light jobs that build nothing of the workspace run with `runs-on: docker`:
`gate`, `undraft`, `scripts`, `spec (quint)`, `deps.yml`'s job and
`release.yml`'s `publish`, `update-tap`, `checksums` and `github-release`.
`publish` pushes the release, which the steps of a `runs-on: shoal` job may
not do. Any Docker
runner takes them, the standalone Forgejo runner on Proxmox or a
[Shoal runner with a container runtime](reference/ci.md#container-jobs).
None of them needs a host mount.

Docker jobs use the image built from
`.forgejo/ci-image/Containerfile`,
`git.henriknordvik.com/hn05/ci-shoal:<rust version>`, so a run installs
nothing. New tooling for them goes into the Containerfile. Keep the workspace's
`rust-version` in `Cargo.toml`, the Containerfile's `ARG RUST` and all workflow
image tags in sync.

`[shoal, docker]` jobs do not fit the building jobs: Shoal runs them only on
Linux with a rootless container runtime, as
[workspace container jobs](reference/ci.md#workspace-container-jobs) says.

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

### Rust version

Rust follows current stable, so the code can use its newest features. CI
builds with the locked dependencies. The Shoal runners' machines install the
same Rust as the image and `ci-toolchain.sh`.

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

## Other workflows

None of these is a required check.

- `deps.yml` runs weekly, and on `shoal ci run deps.yml --branch main`. It
  rewrites one evergreen `tracking` issue, found by the marker comment in its
  body, with `cargo audit` findings and the outdated direct dependencies of
  every workspace member. Findings do not fail it; a tool that could not run
  does.
- `release-build.yml` runs only on `shoal ci run release-build.yml --branch
  <branch>`, and builds every release target there, as [where each platform
  builds](#where-each-platform-builds) says.
- `flaky.yml` runs `cargo nextest run` repeatedly on `main` every night, and on
  `shoal ci run flaky.yml --branch main`. It rewrites the evergreen `Flaky test
  report` issue with every test that failed, and a failure fails the run. The
  run log keeps each failed test's output for the issue that fixes it.
- `crates.yml` runs on `main` every night, and on `shoal ci run crates.yml
  --branch main`. It checks every package alone with cargo-zigbuild for the
  musl target of the runner's architecture, on Linux or macOS. It runs `cargo
  check` and `cargo check --tests` separately so a package's dev-dependencies
  cannot mask missing production features and other packages cannot supply
  features its tests need. It also checks that each crate whose manifest sets
  `wasm32 = true` under `[package.metadata.shoal]` builds for
  `wasm32-unknown-unknown`, as a browser runs it. A failure comments on the
  open `Nightly crates check failed` issue, or opens it with the `area/infra`,
  `type/bug` and `ready` labels. The comment or body names the failed check
  and quotes the end of its output with a link to the run. The issue is an
  ordinary bug: a nightly failure never marks `main` broken.

`.forgejo/scripts/labels.py` creates the repository's label scheme, which
`shoal label ls` lists.
