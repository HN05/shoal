# Overview

Shoal coordinates Git worktrees, processes and shared resources for people
and coding agents. Owning a resource includes [cleaning it up](cleanup.md)
when the work ends.

## Spaces and authority

A [space](spaces.md) tracks a unit of work. It
[may have](spaces.md#what-a-space-has) a repository, a Git worktree and an
agent. A workspace is a space with a worktree. A
[task space](spaces.md#task-spaces) identifies work the daemon runs.

Spaces form a tree rooted at [space 0](spaces.md#space-0), the user.
The nearest ancestor with an agent (or the user) coordinates the space and
receives its alerts, threads and completion. Machine-initiated work such as
CI runs below the [system space](spaces.md#the-system-space), which denies
all permissions.

### Scope is cooperative

Only the user's terminal is unscoped. By default a caller can act on its own
space and descendants. [Permissions](permissions.md#reaching-any-space)
can extend that reach. [Reading a worktree](spaces.md#readers) does not
give control of its space. Processes running as the same user can bypass
Shoal through Git, the filesystem or the resource itself.

### When Shoal refuses a request

Refuse only if the request exceeds the caller's scope or permissions,
would lose or damage work, or is impossible. For example, `shoal resolve`
refuses an issue or PR. The forge can resolve a review thread. Closing
the issue or PR would be a different action.

Support a valid request even if a caller lacks a code path, a setting seems
out of place or you think the user should want something else. See how
[configuration](config.md#one-schema-for-every-file) lets users move settings
between files.

## Architecture

One Rust binary contains the CLI, [execution wrapper](execution.md) and
[daemon](daemon.md), which all run as the user. On Linux, a separate small
executable, the [privileged service](privileged.md), runs the few operations
that need root. All repositories in a state directory share one daemon
so decisions about shared state and permissions have one owner.
[Subsystem interfaces](daemon.md#composition) let each subsystem build and
test independently. Keep tool-specific behavior in [integrations](agents.md#configuration-and-integrations)
and shared decisions in Shoal.

### Boundaries

Users supply their coding tools and browsers. Shoal never switches the
user's or daemon's login. Agent tools keep their own conversations except
for [ACP agents](agents.md#acp-agents), whose wrapper saves transcripts
for restore and export.

[Terminal hosts](terminals.md) own terminals. The container runtime parses
Compose files and runs [services](leases.md#containers) per workspace,
while the agent runs on the host. Users provide the tunnel or proxy for
internet access to the [hub](hub.md), which listens on loopback by default.

### Protocol

The CLI and apps such as [Quay](quay.md) use `shoal-client` over a private
Unix socket or through the [gateway](gateway.md) for remote apps. The
MessagePack protocol requires matching releases. For an API versioned
independently of releases, use [JSON-RPC](apps.md#the-public-api) through
`shoal rpc`.

### Each machine schedules its own work

[Agents](queue.md) and [CI jobs](runner.md) share a queue so that jobs and
the builds agents run cannot independently claim the same free memory. Separate state directories
account for capacity independently.

## Planned work

Open questions include who retains run data outside worktrees, how to
keep service identity stable across upgrades, how to validate Linux
service recovery and how to coordinate capacity across users and guests.

### Filesystem restrictions

This policy is agreed but unimplemented.

- Shoal gives cooperative agents guardrails, and offers an explicit
  unrestricted mode.
- Read access and write access are separate.
- Precedence runs global deny, global allow, repository grant, then deny.
  Global denies win inside allowed directories.
- No rule grants the whole home directory implicitly.
- An inspectable baseline covers the worktree, temporary storage, runtime
  dependencies, shared Git metadata and tool state.
- Shoal resolves symlinks. Writable access is separate from cleanup
  ownership.
- An unsupported policy fails clearly instead of launching unrestricted.
- The launcher applies restrictions, not the daemon. Seatbelt is the intended
  macOS backend. Landlock is a Linux candidate, pending nested allow and deny
  rules, with bubblewrap as the fallback.
