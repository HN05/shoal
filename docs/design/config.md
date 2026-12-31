# Configuration

Use the [configuration reference][reference] for file precedence and option
defaults and the [command guide](../reference/config.md) for edits and repair.

[reference]: ../../crates/shoal-cli/src/cli/commands/configuration/reference.md#files-and-layers

## One schema for every file

Users can move repository settings between files. Only the global and shared
global files can set `[machine]`, so a repository cannot widen machine policy.
Those two tables merge key by key. The shared file excludes the connection
settings needed to reach the hub before the first sync.

In `shoal-core`, each subsystem owns its section's types and validation.
`config` assembles the sections and checks relationships between them.
Declare an option once in the schema so its default, merge, effective value
and reported source agree. Keep the machine and repository parsers separate
because flattening them with Serde would let unknown keys through.

### Resolving a stack

The highest layer that sets an option wins. Named entries such as ports
replace whole entries. [Agent profiles](agents.md#launch-profiles) merge
field by field. Generate their shared and named fields together. Supply a
built-in launcher only if neither a base profile nor a shared command provides
one, or it would mask the user's command.

Keep `same_as` references with their source layers until the stack is merged.
They follow the target's final value. If a referenced section fails validation,
recovery must drop the owning reference.

[Labels][labels] accumulate across layers. Keep every source for discovery,
but keep profile labels separate from launcher inheritance. Adding only a
resource label must preserve the lease policy, even when the same edit
changes another pool member. Global pools span repositories and repository
pools span worktrees. See [lease retention](leases.md#resource-permits).

[labels]: ../../crates/shoal-cli/src/cli/commands/configuration/reference.md#labels

## Who reads and writes

The daemon loads global files at startup and reload. Resolve repository
settings once per request, using the worktree or, before it exists, the
registered checkout. Use one global snapshot for both definitions and
resolved values. A reload leaves running agents and leases alone.

Background passes read every repository's settings many times a minute, and
resolving them costs far more than reading their files. Keep a registered
checkout's layers and settings while its files hold the same text and the
global snapshot is the same. Compare text, since modification times can miss
an edit. Never keep layers that fail to load or resolve.

The daemon decides what to launch. A client that needs settings itself,
such as a wrapper at startup, receives repository layers over the protocol.
Preserve dependencies in those layers so the reader can validate the
combination against its own global snapshot. Keep file reads and large
intermediate values on the blocking pool to protect async worker stacks.

Key edits lock the file, preserve comments and unrelated keys, validate the
whole edit once and back up the previous file. This lets dependent settings
change together. The CLI asks the daemon to reload after global edits.
The daemon serializes repository edits with moves and removals because the
files live in the registration directory and go with it.

## Validation and recovery

Checks and explicit edits are strict. Runtime reads use the same parser and
validators but can recover in memory. Identify the owning setting in every
error so recovery can remove the offending value from its layer and retry,
including after merging machine settings or checking references.

Skip the smallest identifiable field or section. Malformed TOML drops the
file from the stack. An unreadable file still fails the request. Never keep
a stale value on reload. **Fallback can grant more access** when a lower
layer or default is more permissive.

### Config diagnostics

Keep the original file, key, location, reason and migration hint. Redact
credentials from every contributing layer, including rejected entries,
before storing reasons. Omit excerpts when malformed TOML makes masking
unreliable.

Deduplicate alerts by file and setting until a successful read clears the
error. Include worktree context for combination errors because another
worktree can resolve the same file differently. Always return current
diagnostics on reload, even after the user has read an alert.

Signing-secret discovery retains names from the original TOML before recovery
can discard a trigger. Unreadable trigger declarations withhold the affected
scope's secrets. Global failures withhold all agent secrets; repository failures
withhold local secrets. Webhook signing-secret discovery also checks the
checkout file strictly, including for workspaces whose file lacks that trigger.
These exclusions apply to spaces until the files are repaired.

## Sharing across a hub

Shoal syncs the original files, including invalid edits and repairs. Each machine
resolves paths and recovers settings locally. Scoped processes cannot edit
shared files. See [network configuration](../reference/network.md#shared-config).

### Edits and copies

Each machine records, for every item, the copy it last agreed on with the hub,
sent or received. It sends the hub each item that differs from that copy once
the item can be read. A copy the hub wrote therefore never goes back.

The last edit to reach the hub wins. The hub numbers copies so late
deliveries cannot undo newer ones. Other machines write the new copy and
reload.

When its link opens, a machine first sends its edits of items it agreed on
before, such as an offline edit. It then takes the hub's copies. An item it
never agreed on, as on joining, gives way to the hub's copy. A copy that
replaces an edit the hub never got leaves that edit as a `.backup` file, with
one alert. A local edit is thus either on the hub or in that backup.

### Shared repositories

Shoal tracks registrations by origin. A machine adopts a matching registration
under its existing name or clones directly from the origin. The hub carries
no Git data. The machine acknowledges the copy only after registration succeeds.
A failed clone alerts with `shoal repo add <url> --shared`. Shoal retries
on reconnect (on the hub, daemon restart) to avoid repeated alerts.

Unsharing or removing a shared registration ends sharing without deleting
other machines' registrations. For an explicit remote removal the owning
daemon handles both preview and removal. Removal fails while it is offline because
a delayed deletion could destroy work created after confirmation.

### Shared repository settings

Shoal syncs settings by origin independently of registrations. A machine without
a matching registration retains the agreed copy until one appears. Sharing
settings alone must never trigger a clone. A missing file takes the agreed
copy again, so clearing settings requires unsetting keys.

### Upgrades

Shoal moves the old shared global file to `shared/config.toml` but keeps
its `shared.toml` sync key to preserve offline edits. For shared registrations,
Shoal moves the synchronized `.shoal/config.toml` to `.shoal/shared.toml`
once. It preserves both files if both exist and leaves unshared registrations
alone.

## Environment

The repository [`[env]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#environment)
table renders a space's identity and reserved ports into variables the user
names. Shoal does not manage the tool that reads them.

`[env]` layers by variable name. Shoal renders it once, when an execution or
hook starts. A space without a worktree leaves unset a variable that names a
field the space lacks, such as `{workspace}`, instead of keeping the
placeholder, which would give every space the same value.
