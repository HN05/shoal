# Distribution

This file covers how Shoal is released, signed and installed, how running
agents reach a moved installation, and how agents keep macOS privacy grants.
[Installation](../reference/install.md) says how to install and update Shoal,
and [releases](../releases.md) how to make a release.

## Packages

Each release holds prebuilt binaries for Linux and macOS, on x86_64 and arm64:
`shoal`, and `quay`, [Quay](quay.md)'s terminal client, which speaks only its
own release's protocol and so shares Shoal's version and tag. It publishes
each platform's binaries bare, since a single file needs no archive. On macOS,
a signed `Shoal.app` bundle also holds the `shoal` binary. A bundle is a
directory, so it travels as an archive.

One table of release targets drives the builds, the asset names and the
Homebrew formula's platform selectors. A new target thus needs one entry.

The macOS binaries build on a Mac, and the Linux binaries on Linux or a Mac,
as [CI](../ci.md#where-each-platform-builds) says. The macOS binaries thus link
Apple's frameworks from Apple's SDK, like any other library. Shoal calls them
through the `objc2` crates, whose bindings are generated from Apple's
headers, and declares no framework function itself.

## The Linux allocator

The Linux binaries link musl statically and allocate through mimalloc. The
libc they link is Zig's, whose `malloc` never returns memory to the system.
It keeps a freed block on the freelist of the thread that freed it, where
other threads seldom reuse it, and rounds each block up to a power of two. A
process that frees and allocates on many threads, as the daemon's SQLite does
and as a place watcher's polls do, then keeps its peak and grows past it.

mimalloc replaces that `malloc` too, so C code such as SQLite and zstd
allocates where Rust code does. mimalloc runs on normal pages, since huge
pages give each idle process megabytes it never uses.

For both Linux release targets, Cargo sets `MI_ENABLE_LARGE_PAGES=0` when
compiling mimalloc. This controls how mimalloc groups blocks independently
of the kernel's huge pages. Each allocation above 64 KiB gets its own
allocator page. A long-lived block can otherwise keep up to 4 MiB resident
after neighboring blocks return to the free list. Separate pages cost more
bookkeeping and can leave unused space in the last 64 KiB arena slice.

CI's `musl-tests` job checks that both musl binaries allocate through mimalloc,
including C's `malloc` in `shoal`. Tests also bound memory growth during host
polling and [retention after freeing large blocks](../profiling.md#sparse-allocations).

## Package managers

Shoal generates its Homebrew formula, which lives in the shared HN05 tap. The
formula installs the bare binary on Linux and `Shoal.app` on macOS. It has no
head channel, so every Homebrew installation runs a release that CI signed.

The formula links `bin/shoal` to the executable itself, so Homebrew launches
the binary directly, without a shell.

`shoal update` replaces a downloaded binary or bundle with a GitHub release. It
leaves a Homebrew installation to Homebrew, so one package manager owns each
installation. On the hub or a machine joined to it, the hub rolls the release
out to the network instead, as [the hub](hub.md#rollouts) describes, since
the hub refuses a member of another release.

## Automatic updates

A downloaded installation updates itself, unless `[machine] auto_update` is
off. The machine's role decides the release it installs:

- A machine on its own installs the latest release. Its managed daemon looks
  for one when it starts and every hour after, and installs a newer one at
  once, through `shoal update`'s checks. The daemon's restart on the replaced
  binary carries its agents through.
- The hub looks for the latest release the same way, and rolls a newer one
  out to the network, as [the hub](hub.md#rollouts) describes, which stages
  it on each of them before it installs it.
- A joined machine stages and installs the hub's release, as
  [the hub](hub.md#versions) describes. It never installs the latest release
  on its own, which would keep it off the hub.

Only a managed daemon looks for the latest release, since only a managed
daemon restarts on it. A foreground daemon would leave the new release's
commands failing until someone restarts it. A daemon that waits to restart
on a replaced binary looks no further, since it still reports the release it
runs. A rollout's stage holds that restart while it runs, so a machine whose
binary `brew upgrade` replaced switches with the rest of its hub.

The daemon holds back new work while it waits to restart on the replaced
binary, as [Updates](daemon.md#updates) describes, so a busy machine still
switches releases when the rest of its hub does.

Homebrew installations update through Homebrew, since one package manager owns
each installation. Development builds never update themselves.

The daemon's log records each update. A failure raises one alert per release
while the daemon runs, rather than one each hour. The daemon keeps no record
of it across a restart, as it keeps none for its other repeated failures,
such as a repository's sync.

A machine may join a hub while a release downloads. The daemon therefore
decides again once the release is staged, and installs it only when it
still would. It holds off joining and leaving the hub from that decision
until the release is in place, so a join under way ends first.
`crates/shoal-daemon/specs/updates.qnt` models how the update, joins, the
daemon's operations and its restart interleave, as [the spec](states.md#the-spec) describes for
specs.

## Moving an installation

An installation can move, such as from Homebrew to `~/.local/bin`, while
agents run. Each start of the daemon points the link `<state>/bin/shoal` at
the path it started through. The commands an agent's environment keeps for
its whole run, such as its Git credential helper, its push helper and its
secret tool launchers, run Shoal through that link. They thus reach the
moved installation once the daemon runs from it, without restarting the
agent.

## Development builds

A debug build is a development build. It shares the user's home with the
installed Shoal, so it leaves the user's own files to that Shoal:

- It refuses the user's state directory, however that is selected, since its
  daemon serves every running agent.
- It refuses to write the global config and the files beside it in the user's
  config directory, since running agents read their settings there.
- It changes no other user-level files outside its state directory, such as
  installed skills.

Tests in a temporary home set `SHOAL_DEV_USER_FILES=1` to lift these limits.
Unit tests refuse the user's config directory whatever they inherit. The
password database names the user's home, so a temporary `HOME` neither hides
nor imitates it. [Development](../../README.md#development) says how to run a
development build.

## The installed config

Shoal embeds its configuration templates in the binary at build time.
Installing thus needs no source checkout or network access.

The global config that installing writes sets nothing. It shows every setting
commented out with its default. An installed file never changes, so a live
value would pin the default of the release that wrote it. A later release that
renamed or removed that key would then break the file. `shoal config set` adds
a setting above the comments, which stay as its reference.

## Releases

One Forgejo Actions workflow makes a release, from the version bump to the
Homebrew taps.

### Versions and tags

The workflow bumps the version in a PR and merges it under normal branch
protection. It tags the exact merged commit, and attaches the
binaries built from that tag. It never tags a later commit, downgrades or
force-merges. Selecting the version `main` holds resumes from its tag, or from
its version commit when no tag followed the merge, so an interrupted release
finishes without another version.

### Checks

A release runs no tests of its own. Its version commit changes only versions,
so the workflow accepts it once `ci.yml`'s required checks passed on the
`main` commit below it. Before it opens the PR, it checks that the version
change is formatted and that `Cargo.lock` matches it, which builds nothing:
the version change cannot alter what Clippy found on that `main` commit. CI runs no checks on the release PR or on its version commit
on `main`.

Checking waits for `main`'s CI, and `main` often moves on meanwhile. The
workflow then rebuilds the version commit on the new `main` and checks it
again, until `main` stays put. Its merge thus keeps the checked tree, and the
tag follows it with no wait in between. Only when `main` moves in the moment
before the merge does the workflow check the merged tree again.

### Release notes

The notes list the PRs merged since the nearest earlier published release the
tag contains, leaving out release preparation, and link their issues. They link
the runtime dependencies in the tagged README on each host.

The workflow recreates the release on GitHub from the tag, with a comparison
link. The GitHub notes leave out Forgejo's PR and issue references, since Git
mirrors do not carry them. A rerun brings the notes up to date and keeps an
asset set that is complete.

### Taps

The workflow updates both taps from each host's published checksums. A tap
update retries on the tap's latest `main` and never force-pushes.

## macOS signing

macOS keeps privacy grants, such as Removable Volumes, for an app bundle by its
identifier and designated requirement, wherever the bundle is installed. For a
bare executable, it keeps them by path. Homebrew installs each version at its
own path, so a bare executable would ask again after each upgrade. An ad-hoc
signature's requirement is its hash, so each release would need a new grant.

The release job therefore signs each macOS binary on the Mac that builds it,
with `rcodesign` as `com.shoal.cli` and a project-owned self-signed
certificate. `rcodesign` signs with the certificate's PEM file, so the job
leaves the Mac's keychains alone. It packages a
copy as `Shoal.app` and signs the bundle too. It fails unless both signatures
carry the expected designated requirement. The formula links `bin/shoal` to the
bundle's executable, so the daemon, the execution wrappers and every command
share the bundle's grant.

Grants need only a stable requirement, not Gatekeeper's trust. Shoal therefore
has no Developer ID and is not notarized. A new certificate changes the
requirement, so every user grants access again.

Nothing goes beside or inside the bundle, since a file added inside it breaks
its signature. The skills Shoal installs come from its binary.

## Privacy grants of agents

### Responsibility

macOS asks the process responsible for an access for its grant, such as for a
removable volume. A process inherits its responsible process from whatever
started it. A zmx session's processes inherit one that has exited. macOS then
judges each new program by itself, so a restarted agent asks for its own
grant, such as Claude Code's.

An execution wrapper started in a place that a host or the daemon opened
therefore claims responsibility. At startup, it replaces itself with its own
release, started with responsibility disclaimed. While the wrapper runs, the
agent and everything it starts use Shoal's grant, whatever started the wrapper.

Only certificate-signed builds claim. An ad-hoc build's grant lasts one build,
so test builds would prompt. A process that replaces itself with another
program, such as `shoal internal launch`, never claims, since that program would
take the responsibility over.

### Release copies

A wrapper replaces itself with a copy of its bundle, not the bundle itself.
Homebrew removes the previous version seconds after an upgrade. macOS then
denies the accesses of the agents whose wrappers still run it.

The copy lives at `<state>/releases/<version>-<hash>/`, cloned where the
filesystem allows. `<hash>` comes from the main program's SHA-256, so two
builds of one version never share a copy. Grants follow the bundle's
identifier and requirement, so the copy uses the existing grant.

A copy that fails leaves the wrapper running its release, with a warning. A
bare binary, whose grants follow its path, runs as it is.

### Removing copies

Each wrapper holds a shared lock on its copy's `lock` file, beside the bundle.
The cleanup sweep removes a copy it can lock exclusively, except in these
cases:

- It keeps the copy of the release the daemon was started through, which the
  next wrapper runs. The current release thus keeps one copy instead of a new
  one after each idle spell.
- It keeps a copy that a process runs a program in, such as one a wrapper
  started from its copy.

### Upgrades

The wrapper hands the copy the path it was started through and that file's
identity. The copy thus still finds the installed release and sees an upgrade.

The agent's hooks run Shoal through that path, even after an upgrade replaced
the file there. They thus reach the release the daemon restarts into. This
holds too for an agent restored in place while the daemon still ran the
earlier release.

A wrapper running a copy can continue from the installed release after an
upgrade, as an in-place restore does. It then replaces itself with a copy of
that release. It keeps the lock on the copy it started from, since macOS may
go on judging the process by the program it started with.
