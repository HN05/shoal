# Distribution

[Install or update Shoal](../reference/install.md) or
[publish a release](../releases.md).

## Packages

Ship Shoal and [Quay](quay.md) from the same tag. Each client speaks only
its own release's protocol. Keep builds, asset names and Homebrew platform
selectors in sync through the shared release target table.

The [privileged service](privileged.md) is an executable of its own for the
Linux targets. It has Shoal's version, and the two work together only at the
same one.

Ship single executables directly. Archive the signed macOS app as a unit
because changing its contents invalidates its signature. Build it on a
[Mac](../ci.md#where-each-platform-builds) for Apple's SDK and use the
generated objc2 bindings for framework calls.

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

`shoal-privileged` keeps the default allocator. It serves a few short requests
and exits once idle, so it has no peak to give back, and less code runs as root.

A command's runtime has two worker threads, whatever the machine's cores, since
each thread keeps a stack and allocator pages. A machine runs several `shoal`
processes for every open agent, and they mostly wait. The daemon's runtime has
a worker for each core.

CI's `musl-tests` job checks that both musl binaries allocate through mimalloc,
including C's `malloc` in `shoal`. Tests also bound memory growth during host
polling and [retention after freeing large blocks](../profiling.md#sparse-allocations).

## Package managers

Give each installation one owner. The Homebrew formula installs releases
only and links directly to the executable inside the macOS bundle or to
the Linux binary. Homebrew handles upgrades. For direct downloads,
[shoal update](../reference/install.md#update-a-downloaded-binary) verifies
and replaces the binary or the entire bundle.

## Automatic updates

Only a managed daemon checks for the latest release. A foreground daemon
cannot restart itself and would strand clients on an incompatible version.
Skip development builds, Homebrew and machines already waiting to restart.
[Update settings](../reference/install.md#automatic-updates) control polling.

A joined machine follows its hub because different releases cannot connect.
During a [rollout](hub.md#rollouts), staging holds even a restart prompted by
Homebrew so members switch together. Once a restart is due, [hold new
work](daemon.md#updates) so a busy machine can drain.

Recheck network membership after staging. A machine can join a hub
during download. Wait for any pending join and prevent joins and leaves
between the final decision and installation. The [update model](../../crates/shoal-daemon/specs/updates.qnt)
covers these races.

## Moving an installation

An installation can move, such as from Homebrew to `~/.local/bin`, while
agents run. Each start of the daemon points the link `<state>/bin/shoal` at
the path it started through. The commands an agent's environment keeps for
its whole run, such as its Git credential helper, its push helper and its
secret tool launchers, run Shoal through that link. They thus reach the
moved installation once the daemon runs from it, without restarting the
agent.

## Development builds

Run development builds only with a temporary `--state-dir`. A second daemon
using the real state could disrupt every running agent. A separate state
directory alone still leaves the build sharing the user's home.

Keep these checks on every new path that can write user files.

- [refuse_user_state](../../crates/shoal-core/src/paths.rs) checks the
  selected state directory regardless of how the caller supplied it.
- [refuse_user_config](../../crates/shoal-core/src/config_file/user_config.rs)
  protects the global config and its neighbors. Unit tests and builds with
  `test-support` enforce this even if the environment allows user writes.
- Use the [build checks](../../crates/shoal-core/src/build.rs) for other
  user files, as [skill installation](../../crates/shoal-skills/src/reach.rs)
  does. Debug assertions turn off user writes by default. The account
  database identifies the real home even when a test changes `HOME`.

Only set `SHOAL_DEV_USER_FILES=1` for a test process with an isolated home,
config and state. It lifts the debug safeguards. Release builds write user
files by design because they manage the installation. See [Development](../../README.md#development).

## The installed config

Embed config templates so installation can write them offline. Comment
out defaults to avoid pinning them across upgrades. Otherwise a removed
key could break an untouched installation. `shoal config set` writes
explicit settings above the comments.

## Releases

### Checks

The [release script](../../scripts/release.py) relies on CI for the parent
of the version commit. This is safe only while the PR changes versions alone.
Check formatting and lockfile consistency before opening it. CI skips the
release PR and version commit, so expand validation if the bump ever changes
code.

If main advances during checks, rebuild the bump on the new tip and check
again. If it advances at merge time, recheck the merged tree. Respect branch
protection and tag the exact merge. Never move the tag to retry publication.

### Publication

Generate notes from merged PRs since the nearest earlier published release
in the tag's history. Omit release preparation and drop forge-specific
references on GitHub because the mirror carries only Git data. Build both
tap updates from their respective hosts' checksums. Retry on the tap's
latest main without force-pushing.

## Signed Linux releases

`SHA256SUMS` comes from the same server as the files it lists, so it only
catches a damaged download. The privileged service will replace an executable
that runs as root and needs evidence that no server, hub or user can forge.

The verifier and signing script exist, but releases are not signed yet and no
key is trusted. [#6751](https://git.henriknordvik.com/HN05/shoal/issues/6751)
tracks the publication and where the signing keys live.

A signed release carries `release-manifest.json`, which names the component,
target, version, size and digest of each Linux `shoal` and `shoal-privileged`,
and `release-manifest.sig`, its Ed25519 signatures.
[release_signing.py](../../scripts/release_signing.py) writes both. It signs
only a manifest that covers exactly the release's executables, so signing
needs no build output but the manifest.

[shoal-release](../../crates/shoal-release/src/lib.rs) verifies them. It
is a small crate so that the root-owned service can link it. Callers name the
version, component and target they expect, so a genuine file in the wrong
place fails too. They verify while copying the file to where only they can
write, then make that copy executable. Checking the original would let its
owner swap it afterwards.

An older release stays validly signed. Verification answers whether a
release is official, and the updater decides whether to accept a downgrade.

### Trust

The trusted keys are compiled into each executable from
[trusted-keys.txt](../../crates/shoal-release/trusted-keys.txt). The initial
trust is thus the installation the administrator approved. Afterwards the
root-owned executable's own keys judge its replacement. No request, download
or setting can add a key. A build without keys refuses every release.

A manifest carries one signature per key and one trusted signature suffices.
Each names its public key, so a retired key can keep signing after new builds
stop trusting it. A machine that skipped the releases in between then still
moves to the new key.

Treat a stolen key the same way, but drop it from the trusted keys at once.
Withholding its signature would not stop the thief. It would only keep a
machine that trusts no other key from installing the release that drops it.
A lost key cannot sign that release, so trust a standby key from the start.

Verifiers ignore fields and components they do not know, because an installed
one must read later manifests. Raise the format only to make installed
verifiers refuse a release.

## macOS signing

macOS keeps privacy grants, such as Removable Volumes, for an app bundle by its
identifier and designated requirement, wherever the bundle is installed. For a
bare executable, it keeps them by path. Homebrew installs each version at its
own path, so a bare executable would ask again after each upgrade. An ad-hoc
signature's requirement is its hash, so each release would need a new grant.

The release job therefore signs each macOS `shoal` binary on the Mac that builds it,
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

## Privacy grants of agents and the daemon

macOS normally attributes access to the process responsible for starting
the program. In a zmx session that process may already have exited, leaving
each restarted agent to request its own grant.

A certificate-signed execution wrapper relaunches with inherited
responsibility disclaimed so its descendants use Shoal's grant. Skip ad-hoc
builds, which would prompt on every rebuild, and launchers that immediately
replace themselves with another program, which would inherit responsibility.

Homebrew can remove the old bundle while agents still need its grant.
Run the wrapper from a copy under `<state>/releases/<version>-<hash>/`.
Hash the executable so distinct builds of one version cannot collide.
On copy failure warn and use the original. Leave bare binaries in place
because their grants follow the path.

The managed daemon relaunches the same way. macOS refuses a process access to
external volumes from the moment an update replaces the bundle it runs from,
while the daemon may still wait for work that needs them. The daemon it restarts
into claims its access anew, from a copy of the installed release.

Preserve the installed path and file identity across relaunch. Hooks need
to reach the updated daemon, and the daemon and wrappers need to detect a
replacement. Updates install over the installed path, never over a copy.
A worker that the daemon starts from its copy after an update reads the
installed path from the state directory's `bin/shoal` link.
Keep the original copy's shared lock even across an in-place upgrade to
another copy. macOS can still attribute access to the original program.

Cleanup needs an exclusive lock beside the bundle. Even then, retain the
daemon's current copy for reuse and any copy still running a program.
