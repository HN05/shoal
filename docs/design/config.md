# Configuration

This file covers how Shoal reads, layers, writes and shares its config files.
The [configuration reference][reference] lists the files in their order and
describes every option.

[reference]: ../../crates/shoal-cli/src/cli/commands/configuration/reference.md#files-and-layers

## One schema for every file

Every config file follows the repository schema. The global and shared files
add `[machine]`, the settings that describe this machine. Nothing is thus
declared twice, and a setting copies from one file to another. Every option
outside `[machine]` may be set in any file.

Label arrays on repositories, machines, agent profiles and resources form
a union. Shoal keeps each source of a label for discovery. Labels on a
profile stay with that profile even when another profile uses its launcher.
A layer that adds only labels to a resource leaves its lease policy intact,
even when the layer changes another member of the same pool.
The lease service compares policies independently of these labels.

Each other option resolves on its own, from the highest layer that sets it. One
declaration of each option, the schema field with its kind, generates its
built-in default, its merge, its resolved form and its provenance. A reported
layer is therefore the one whose value is in use.

A repository has two writable files in its directory outside Git.
`.shoal/config.toml` supplies machine-local settings over
`.shoal/shared.toml`. Both override the committed file, which overrides
the machine's global and shared global settings.

The daemon resolves a workspace's settings once per request. Every use site
reads those settings and never layers files on its own. Before a workspace
exists, the registered checkout's file stands in for the worktree's.

The strict parser rejects unknown, misplaced and retired settings with source
positions and migration hints. It reads `[machine]` and the repository schema
separately, since `serde(flatten)` would accept unknown keys.

Runtime readers use that parser and the same validators to recover usable
settings. They skip an invalid field, or its enclosing section when the error
cannot be isolated further. Malformed TOML makes the whole file absent. Each
skipped value is absent in that layer, so the next layer or the built-in
default applies. Permissions follow this rule even when the fallback grants
more access. Recovery changes only an in-memory copy.

Validation errors identify the setting that owns them. Runtime recovery
removes that setting and checks again. References and combinations are checked
after layering. Decode errors in merged machine settings also identify the
owning setting, so recovery can remove the highest layer's value and retry.
Diagnostics retain the original file, setting, source
position when available, reason and migration hint.

`shoal-core` parses and resolves config files, so the daemon and the processes
Shoal starts read them alike. The protocol carries a target's repository layers
as JSON that the caller reads. Those layers retain values whose dependencies
may differ in the caller's current global snapshot. Each reader recovers the
combination against the same global snapshot it uses to resolve settings.
The daemon resolves what a launch needs.

Within `shoal-core`, `config` assembles. Each module that a section
configures, such as `secrets`, `triggers` or `proxy`, owns that section's types
and validation, and never reads `config`. `config` declares their fields,
calls their validation and resolves their values. A check that combines
sections, such as which secrets agents receive, lives in `config`.

The [agent profile](agents.md#launch-profiles) fields in `ai` generate both
the named profile schema and the shared fields under `[agents]`. Both use
strict deserialization so a misspelled key keeps its source position. The
stack supplies a built-in launcher only when the agent inherits no launcher
from a base or shared command. This keeps the built-in layer from masking
a shared command in either launches or `config show`.

### References between options

A layer's `same_as` references travel with the layer. Shoal takes them out of
the file before it reads the options, and follows them once every layer is
merged. An option thus takes the other option's final value.
If validation rejects a child of a referenced section, runtime recovery skips
the owning reference.

## Machine policy

Repository config cannot widen machine policy. Only the global and shared
files set `[machine]`. `[machine]` has no provenance to report, so its tables
merge key by key across those two files.

Global resource definitions stay global. A global pool spans repositories, and
a repository's pool spans that repository's worktrees.

## Global config

`shoal daemon install` writes the global file from its stated defaults when the
file is absent. A key edit keeps unrelated settings and comments. It validates
the result once per command, so keys that depend on each other change
together. Every write keeps the previous file as a backup.

`shoal config check` and explicit key edits keep validation strict.
A check uses the runtime reader's parser and validators without recovery. It
reads each file on its own and reports each error, then the files' combination
once each reads. It writes nothing, so a
file in an older format stays as it is. The CLI runs it without a daemon,
which says only where a target's repository files live.

The daemon reads the global files at startup and on reload. A CLI write asks a
running daemon to reload. Startup and reload apply the usable values from the
files as they stand. A reload does not retain a previous value for a skipped
setting. Running agents and leases stay as they are. An operation that combines
global definitions with resolved settings reads both from one snapshot.

A process Shoal starts, such as an agent's wrapper, reads the global files when
it starts and asks the daemon for a target's repository layers. The CLI asks the
daemon what a target's settings decide for its command, such as the command a
name runs, an agent's abilities, the configured demos and every setting with
its layer. It reads settings itself only for what its terminal needs, such as
completion and its terminal host, as `scripts/cli_decisions.toml` lists.

## Repository config

Shoal reads repository config on each request. A change therefore needs no
restart and leaves existing leases alone. Repository readers load and resolve
owned config snapshots on the blocking pool. File reads and the large
intermediate values therefore stay off the asynchronous workers' stacks.
Effective settings and resolution futures keep their large values on the heap,
including during recursive workspace removal.

### Local config

The local config is a file in the repository's own directory, beside its
workspaces and `.checkout`:

- It lies outside every Git tree, so nothing has to ignore it.
- Shoal reads it in place on every request, so an edit reaches every workspace
  without a copy or a restart.
- The user edits it with any tool, backs it up and keeps its scripts beside
  it. A relative hook or setup path names a script there, and Shoal makes it
  absolute when the file loads.

Key edits of the local config run in the daemon, one at a time with the
repository's moves and removals. They take the file's lock, keep a backup and
save only a valid result, as global edits do. The file moves with the repository's
directory and goes when the repository's registration does.

### Config diagnostics

The daemon alerts the user about skipped settings on startup, reload and
repository reads. Alerts identify the affected machine through their source,
and name the repository or worktree, file, setting, position when available
and reason. They explain fallback and repair. `shoal config show` includes
the diagnostics in its warnings. The reload reply carries the current
diagnostics independently of alert suppression. On every reload, the CLI
prints source excerpts and error reasons, followed by repair guidance once.
Alerts and config warnings use the same diagnostic text and repair guidance.
Diagnostics mask credential values in excerpts. Before retaining reasons,
they redact credential values from every contributing layer, including
rejected credential entries.
Malformed TOML omits the excerpt when Shoal cannot identify credentials safely.

The daemon remembers intrinsic file errors by file and setting across all
workspaces that read that file. Errors from layered combinations retain their
worktree context, since another worktree can resolve the same file differently.
Repeated reads and sync passes do not alert again, including after the user
reads an alert.
A successful read clears that error, so a later occurrence alerts again.
Repair global and shared files, check them with `shoal config check`, then
run `shoal config reload`. Repository and worktree repairs apply on the next
read. A file Shoal cannot read still fails the request.

Signing-secret discovery retains names from the original TOML before recovery
can discard a trigger. Unreadable trigger declarations withhold the affected
scope's secrets. Global failures withhold all agent secrets; repository failures
withhold local secrets. Webhook signing-secret discovery also checks the
checkout file strictly, including for workspaces whose file lacks that trigger.
These exclusions apply to workspaces and chats until the files are repaired.

Resource hooks follow the [lease retention rules](leases.md#resource-permits).

## Shared config

The shared config holds what the user's machines share. It sits below the
global file, so a machine's own file overrides any of its keys.

Shoal moves `shared.toml` to `shared/config.toml` before loading, editing
or synchronizing shared settings. The hub and each machine keep the
`shared.toml` key for the agreed copy so the move preserves offline edits.

- It takes every global key except the `[machine.hub]` settings a machine
  reaches the hub with, since the machine needs them before it can have the
  file.
- A strict check validates it alone. Runtime readers recover its usable
  settings with each machine's other layers.
- Its paths and commands resolve on each machine as the global file's would.
  Nothing checks them for portability: what cannot be the same everywhere
  belongs in a machine's own file.
- Scoped processes never write it.

## Sharing across a hub

The machines of a network, the hub's own included, share items of several kinds,
each under keys of its own: the shared files, repositories and shared
repository settings. The
[network reference](../reference/network.md#shared-config) says when an edit goes and
what the user sees.

### Edits and copies

Each machine records, for every item, the copy it last agreed on with the hub,
sent or received. It sends the hub each item that differs from that copy once
the item can be read. A copy the hub wrote therefore never goes back.

The hub keeps whichever edit reached it last, with no revision check and no
conflict state. It numbers its copies, so a late copy never undoes a newer one.
It sends each new copy to every other machine, which writes it through
`config_file` and reloads. File validity gates neither publication nor
receipt; each machine recovers usable settings and reports errors locally.

When its link opens, a machine first sends its edits of items it agreed on
before, such as an offline edit. It then takes the hub's copies. An item it
never agreed on, as on joining, gives way to the hub's copy. A copy that
replaces an edit the hub never got leaves that edit as a `.backup` file, with
one alert. A local edit is thus either on the hub or in that backup.

### Shared repositories

A repository is shared under its origin's URL, which the store records. A
machine's items are its shared registrations, by origin. Each holds the URL and
name of the copy it agreed on, so a name or URL of the machine's own is no
edit.

A machine takes a shared copy in one of two ways:

- It shares its registration of that origin, whatever its name.
- It registers a clone of the URL under its own `root_dir`, in the background.

Shoal has no registered-but-uncloned state and no setting for it. The machine
agrees on the copy once the clone is registered. A failed clone alerts, naming
`shoal repo add <url> --shared`. It is tried again when the link next opens, or
on the hub's own machine when its daemon restarts. Trying every round would
alert every time the machine looks.

A copy without a value, from `shoal repo unshare` or a removal on any machine,
leaves every registration in place, no longer shared. Machines clone from the
origin, and the hub carries no Git data.

### Repositories of other machines

Each machine reports every registration it has to the hub, with its ID there,
whenever they change. The hub's view serves the other machines'
registrations: `shoal repo ls` lists them, and `shoal repo rm` finds a
repository registered only elsewhere.

The CLI resolves where `shoal repo rm` acts from that view, as it resolves a
named space. Each daemon answers a removal and its preview for its own
registrations. It forwards one that names another machine, which fails at once
while that machine is offline: a removal the hub held would later delete work
that nobody had confirmed by then.

### Shared repository settings

`shoal config set --repo r12 --shared` and `unset` edit
`.shoal/shared.toml` beside the repository's machine-local config.
Only the user can edit this layer. Without `--shared`, edits stay on this machine.

On upgrade, Shoal moves a shared registration's synchronized
`.shoal/config.toml` to `.shoal/shared.toml` once. If both files already
exist, Shoal preserves both. Unshared registrations keep their local settings.

The hub synchronizes the shared file by origin across existing registrations.
Sharing settings never requests a clone. Machines keep the agreed copy even
without a registration and apply it when one appears. A machine preserves a
replaced edit in `shared.toml.backup`. To clear settings everywhere, unset
their keys. A missing file takes the agreed copy again.

## Environment

The repository [`[env]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#environment)
table renders a space's identity and reserved ports into variables the user
names. Shoal does not manage the tool that reads them.

`[env]` layers by variable name. Shoal renders it once, when an execution or
hook starts. A chat leaves unset a variable that names a field the chat lacks,
such as `{workspace}`, instead of keeping the placeholder, which would give
every chat the same value.
