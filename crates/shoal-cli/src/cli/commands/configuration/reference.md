# Shoal configuration

This document describes each configuration option, its values and its
default. The [command reference](../../../../../../docs/reference/) says what
Shoal does with them, and the [usage guide](../../../../../../README.md) how to
start.

## Files and layers

Shoal reads TOML from these files, highest first. It resolves each option on
its own, from the first file that sets it, except for [labels](#labels).

1. A repository's **local config**: `.shoal/config.toml` in the repository's
   own directory, beside its workspaces and `.checkout`, such as
   `~/shoal/my-project/.shoal/config.toml`. It lies outside every Git tree.
   Use it for a repository that won't accept a committed file, or for
   settings only you want. Shoal reads it in place on every request, so an
   edit applies to every workspace on this machine at once.
2. The **shared repository config** in `.shoal/shared.toml` beside the local
   config. Use `shoal config set --repo r12 --shared` to edit it across
   registrations of the same origin without cloning the repository.
3. The **repository file** in a workspace's worktree: `.shoal.toml` or
   `.shoal/config.toml`, never both. Where no workspace applies, such as for
   warming a cache, the registered checkout's file applies.
4. The **global config**: `~/.config/shoal/config.toml`, or
   `$XDG_CONFIG_HOME/shoal/config.toml`. `shoal daemon install` creates it
   from [default.toml](../../../../../shoal-core/configs/default.toml).
5. The **shared config**: `shared/config.toml` under the global config directory,
   for the settings you want on every machine. It takes every key the global config
   takes, except `enabled`, `listen`, `url` and `connect` under
   `[machine.hub]`. A strict check validates it on its own. Paths, hooks and `{ cmd }`
   values in it resolve on each machine, except a `{ cmd }` whose `on` names
   the machine that runs it. The machines of a
   [network](../../../../../../docs/reference/network.md#shared-config) keep it, and
   its mode and rule files in `shared/`, the same on each.
6. The **built-in default**.

The `[machine]` table holds the settings that describe this machine. Only the
global and shared configs set it, and their tables merge key by key. Every
other option follows the repository schema in every file, so a setting copies
between files.

Runtime reads skip an invalid field, or its section when the error cannot be
isolated further. Malformed TOML makes the file absent. Valid siblings and
other layers still apply. A skipped setting falls back to the next layer or
the built-in default, including permissions whose fallback grants more
access. Startup, reload and repository reads use the same recovery. Reload
applies the files as they stand and retains no previous value for an invalid
setting. Shoal leaves the file intact.

The daemon alerts you about each skipped setting with its file, field or
section, position when available, reason and any migration hint. It reports an
unresolved error once while it runs, and reports a new occurrence after a
fix. `shoal config show` includes the diagnostics. `shoal config reload`
prints the current errors on every call, even when an alert already reported
them. Run `shoal config check`, repair the file, then reload global files with
`shoal config reload`.
Repository and worktree repairs apply on the next read. Config checks and
explicit key edits stay strict: invalid config fails validation.

A named entry, such as `[ports.web]` or `[secrets.TOKEN]`, replaces the entry
of the same name below it as a whole. Each option of `[agents.profiles.<name>]` merges
on its own. An empty list in a higher layer replaces a lower layer's list,
which turns inherited entries off.

In the local config, a relative hook path or `setup.command` names a script in
its `.shoal` directory. A cache's `warm` command stays relative to the worktree.

The [`config` commands](../../../../../../docs/reference/config.md) show every
effective option with the layer that set it, edit each file and print this
document. The CLI reads agent settings on each command, and repository files
apply on the next request.

### Labels

Set `labels` at the top level for repositories, in `[machine]` for this
machine, in `[agents.profiles.NAME]` for an agent profile, in
`[resources.NAME]` for a resource or in `[resource_pools.POOL.resources.NAME]`
for a pool member. Each value is an array of strings.

```toml
labels = ["ios", "mobile"]

[machine]
labels = ["xcode", "location=home"]
```

Shoal takes the union across layers and keeps all sources of each label.
Removing one source leaves the others in effect. Use
[`shoal view labels`](../../../../../../docs/reference/workspaces.md#labels)
to see which labels are in use.

### Values

An option that takes a secret, such as a token or key, takes one of these
values:

- the secret as written;
- `{ env = "<variable>" }`, read from the environment of the process that uses
  it;
- `{ cmd = [...] }`, an argument array run without input, whose output is the
  value;
- `{ cmd = [...], on = "<machine>" }`, run on the machine of the
  [network](../../../../../../docs/reference/network.md#settings-from-another-machine)
  that `on` names, by its current name or its ID. A secret set up there then
  serves every machine. After `shoal network rename`, an `on` that gives the old
  name no longer resolves.

Shoal stores a secret written in `shared/config.toml` on every machine.

A path that starts with `~/` names a path under the home directory.

Any option may instead take `{ same_as = "<key>" }`, which names another key
of the same table, such as `end = { same_as = "start" }` under `[ports]`. The
option takes that key's value after every layer, unless a higher layer sets
the option itself. Both keys take the same type, and the other key must have a
value. A cycle, a key without a value or a value of another type is an error
that names both keys.

## Machine

```toml
git_profile = "work"     # Top level: a Git profile for new worktrees; no default

[machine]
root_dir = "~/shoal"     # Parent of every repository's workspaces and URL clones
auto_update = true       # The default
max_heavy_agents = "dynamic" # Or a number from 0
max_jobs = "dynamic"     # Or a number from 0
load = "balanced"        # "light", "balanced" or "full"
memory_limit = "24GiB"   # Or a share of RAM, such as "75%", or "none"; on Linux, load sets it
keep_awake = "handover"  # "off", "handover", "finish", "work" or "always"
availability = "auto"    # "auto", "always_on" or "intermittent"
takeover_after_minutes = 15 # How long the hub waits for this machine once it is gone
```

`root_dir` is the directory that holds every repository's directory. It is
absolute or starts with `~/`. It lies outside Shoal's state directory, every
checkout and every repository directory. A change applies to new
registrations; [`repo move`](../../../../../../docs/reference/repo.md#move-repositories-to-a-new-root)
moves existing ones.

`auto_update` has a downloaded Shoal install releases on its own. Its daemon
installs the latest release once it is newer, the hub rolls it out to the
network, and a machine joined to a hub stages and installs the hub's release
instead. Off, the installed release stays until
`shoal update`. See
[automatic updates](../../../../../../docs/reference/install.md#automatic-updates).

`max_heavy_agents` limits how many agents of
[`heavy` modes](#modes-and-rules) run at once on the machine. `max_jobs`
limits the [CI jobs](../../../../../../docs/reference/ci.md#runner). For both,
a number caps the count, 0 starts none and `dynamic` sets no cap. Under every
value, an agent starts whatever memory is left, unless memory is critical or
unread or disk is past its warning. A job starts only while memory is healthy,
past no warning and below its [recovery thresholds](#overload), where the
memory left fits it and disk stays above its warning. Under a
`max_heavy_agents` of 0,
`shoal start` refuses a heavy agent unless `--now` starts it, and a heavy
launch already waiting fails.
See the [agent queue](../../../../../../docs/reference/queue.md).

`load` says how responsive the machine stays to you:

- `light`: a machine you work at, such as a work laptop. It keeps the machine
  responsive for you.
- `balanced`: a machine that runs other things too, such as a hosted website.
  Shoal may take most of it, and leaves room and latency for the other
  services.
- `full`: a machine given entirely to Shoal, for the most work done.

It sets each CPU and memory percentage under
[`[machine.overload]`](#overload) that the file leaves out, and on Linux
`memory_limit` when the file leaves it out.

`memory_limit` caps the memory that Shoal's
[work](../../../../../../docs/reference/load.md#work-slice) holds together. It
takes a size in `B`, `KiB`, `MiB`, `GiB` or `TiB`, a percentage of RAM, or
`"none"`, under which work may use the whole machine. On Linux the kernel
enforces it, and where the file leaves it out, `load` sets it: 60% of RAM
under `light`, 75% under `balanced` and 85% under `full`. Elsewhere only
[memory protection](#overload) enforces it, and it has no default.
Protection reads the work's memory, swap included, against the limit with the
memory levels. Past the stop level the work stops at once, unless the
[overrun's margin](#overload) holds back the stop. See
[the daemon's status](../../../../../../docs/reference/daemon.md#daemon-status) for the
limit in effect.

`keep_awake` picks what the machine does once you walk away from it:

- `off`: it sleeps as usual.
- `handover`: it admits nothing new, hands work over to other machines of the
  network, then sleeps.
- `finish`: it admits nothing new, lets running turns end, then sleeps.
- `work`: it carries on, and stays awake while an agent works on a turn, or
  is idle or asleep while it waits on a watched PR not yet seen merged or
  closed.
- `always`: it carries on, and stays awake whatever the agents do.

See [keeping the machine awake](../../../../../../docs/reference/machine.md#keeping-the-machine-awake).
[`shoal caffeinate`](../../../../../../docs/reference/machine.md#caffeinating-a-machine)
puts one of these levels in effect for a while, whatever this says.

`availability` tells the
[hub](../../../../../../docs/reference/network.md#availability) whether this
machine stays reachable: `always_on`, `intermittent`, or `auto` for the hub's
guess. It does nothing without a hub.

`takeover_after_minutes` is how long the hub waits for this machine to come
back once it [went dark](../../../../../../docs/reference/network.md#takeover-after-going-dark),
as by a sleep or a shutdown, before it continues this machine's spaces with
something to do on other machines. The hub goes by the value the machine last told it, and waits 15
minutes for a machine that never told one.

`git_profile`, at the top level of any file, names the
[Git profile](#git-profiles) new worktrees get. `shoal start --git-profile`
overrides it for one creation.

### Overload

```toml
[machine.overload]
poll_seconds = 2
cooldown_seconds = 5

[machine.overload.memory]
enabled = true                 # Opt out with false
used_percent = 95              # RAM in use; Linux only; 50–99
stall_percent = 7              # Full memory stall; Linux only; 1–99
sustained_seconds = 10         # How long the stall must hold
overrun_gib = 4                # How far memory may run past the plan; Linux
overrun_minutes = 2            # How long it may; Linux

[machine.overload.cpu]
enabled = false                # Opt in to CPU warnings with true

[machine.overload.disk]
enabled = true                 # Opt out with false
reset_free_gib = 48            # Reset build outputs below this (cleanup_free_gib to 1048576)
cleanup_free_gib = 5           # Run full cleanup below this and restore agents at this level
stop_free_gib = 2              # Stop executions below this; 1 to cleanup_free_gib

[machine.overload.warning]
enabled = true                 # Message running agents before a stop
memory_used_percent = 85       # Admission fills RAM to it; warns on Linux
memory_stall_percent = 3       # Full memory stall; Linux; at most the stop's
cpu_used_percent = 80
cpu_sustained_seconds = 60
disk_free_gib = 32

[machine.overload.recovery]
enabled = true                 # Applies only with a configured resume command
memory_used_percent = 80       # Linux; macOS requires normal pressure
memory_stall_percent = 1       # Some memory stall over a minute; Linux
sustained_seconds = 60
```

The percentages above are those of `load = "balanced"`. Each `load` sets these
levels:

| `load` | CPU warning | Memory used warning / stop / recovery | Memory stall warning / stop / recovery |
|---|---|---|---|
| `light` | 60 | 75 / 90 / 70 | 1 / 3 / 1 |
| `balanced` | 80 | 85 / 95 / 80 | 3 / 7 / 1 |
| `full` | 95 | 95 / 98 / 90 | 5 / 10 / 2 |

Stall does not grow laxer with the load. A thrashing machine finishes less
work, so `full` stops admitting where throughput starts to fall; what it gives
Shoal is more memory and CPU.

Admission starts CI jobs, commands and seed builds only while memory reads
healthy: past no memory warning, and below both memory recovery levels. Past
a memory warning, it starts none until then. Agents start until memory
passes a stop level.

Admission keeps the margins of the running builds' estimates free below the
memory warning, as a reserve for mispredictions. Under `balanced` and `full`,
free swap on disk holds that reserve instead, up to what is free. Under
`light`, beside zram and without swap, it stays in RAM.

`load` also sets how far memory may run past admission's plan before
protection pauses or stops work, and for how long: the overrun's margin. A run
predicted to free enough within it is left to end. A run with no predicted
end, or one past it, holds back no stop, except where the kernel throttles
Shoal's work at `memory_limit`, the machine swaps without zram, and only that
work passed its stop level. What the work holds past the limit then goes to
swap rather than RAM, so it may fill the margin's bytes for as long as full
stall stays below its stop level, without the margin's time. It keeps as much
swap on disk free as the stop level keeps free of the limit. Under `light` there is
none. Under `balanced` it is half the free swap on disk for two minutes, and
under `full` all of it for ten. Zram holds its pages in RAM, so it gives
none, and neither does a machine without swap on disk. `overrun_gib` and
`overrun_minutes` set either part instead, and 0 turns the margin off. Under
`full` without `overrun_minutes`, the ten minutes stand still while sharing
memory through swap gets more done. Full stall past its stop level ends any overrun. See
[overruns](../../../../../../docs/reference/load.md#overruns).

Memory percentages decide pressure on Linux; macOS uses its native pressure
levels. On both, admission fills RAM only up to the memory used warning.

- Memory used is the share of RAM in use, counting reclaimable cache as free.
  On macOS it is what Activity Monitor counts as used: app memory, wired
  memory and the compressor's pages.
  Swap never counts as room for new work, however large it is, and no level
  reads it.
- Memory stall is the share of time tasks wait for memory, from the kernel's
  pressure stall information (`/proc/pressure/memory`). The warning and the
  stop read full stall, the time every task waited, over ten seconds.
  Recovery reads some stall, the time any task waited, over a minute. Stall
  counts only while
  [memory is short](../../../../../../docs/reference/load.md#memory-pressure). A kernel
  without it is measured by memory used alone.
- CPU usage is busy time across all cores, without I/O wait and niced time.
  Job admission counts niced time, in which jobs run, as busy. CPU use only
  warns agents and holds back CI jobs: Shoal stops no work for it.

Durations are seconds, at most one day. Polling, cooldown, and the CPU warning
and recovery durations must be positive. Each recovery threshold must be
positive and below its stop threshold. The memory stall warning must be at
most its stop. [Overload protection](../../../../../../docs/reference/load.md)
says what each threshold measures and does.

### Git profiles

```toml
[machine.git_profiles.work]
user.name = "Your Name"
user.email = "you@company.example"
user.signingKey = "your-key"
commit.gpgsign = true
```

A profile names Git settings: strings, booleans or integers. Omitted keys keep
Git's normal inheritance. A profile cannot set repository layout or
extensions. The top-level `git_profile` selects one for new worktrees, and
`agents.git_profile` one for agents' Git commands. See
[Git profiles](../../../../../../docs/reference/repo.md#git-profiles).

### Forges

```toml
[machine.forges."git.example.com"]
type = "forgejo"   # "github", "gitlab", "forgejo" (also Gitea) or "bitbucket"
user_token = { cmd = ["security", "find-generic-password", "-s", "forgejo", "-w"] }
agent_token = { cmd = ["op", "read", "op://dev/agent/token"] }
review_token = { cmd = ["op", "read", "op://dev/reviewer/token"] }

[machine.forges."bitbucket.org"]
user_token = { cmd = ["security", "find-generic-password", "-s", "bitbucket", "-w"] }
user_email = "you@example.com"   # An Atlassian API token's account; omit for an access token
```

`type` sets the API a host serves. Without it, Shoal asks each host once,
except `github.com`, `gitlab.com` and `bitbucket.org`.

Each token takes the [value forms](#values) of a secret:

- `user_token` is your login on the host. Without a token, only public
  repositories are readable.
- `agent_token` is the
  [agent account](../../../../../../docs/reference/agents.md#agent-accounts)'s
  login, which agents' changes need. `{ same_as = "user_token" }` makes them
  with your login.
- `review_token` is the login agents approve and request changes on PRs
  with, as their [`pr_review` permission](#permissions) allows. It must not be
  the account that opened the PR, which forges refuse, so
  `{ same_as = "agent_token" }` suits only PRs agents did not open.

A token's `{ cmd }` runs at most once per operation that needs the token, for
at most a minute, and Shoal never stores its output. A command that fails or
prints nothing fails the request. An `{ env }` token that the daemon reads, such
as for PR watches, comes from the daemon's own environment. A service does not
take that from your shell, so set the variable where the daemon runs, or use
`{ cmd }`. Shoal drops a token the
forge refuses, instead of keeping it while the machine `on` names is away.
`user_email`,
`agent_email` and `review_email` apply only to Bitbucket. See
[forges](../../../../../../docs/reference/issues.md#forges).

### Content sources

```toml
[machine.sources.anthropic]
url = "https://github.com/anthropics/skills"  # A Git repository
branch = "main"            # Default: the remote's default branch
fetch_minutes = 10         # How often the daemon fetches it; default 10
[machine.sources.anthropic.skills]
path = "skills"            # Relative to the source; default: its root
skills = ["pdf", "xlsx"]   # Default: every skill found

[machine.sources.personal]
url = "https://example.com/me/rules"
[machine.sources.personal.instructions]
path = "instructions"      # Relative to the source; default: its root

[machine.sources.mac]
path = "~/mac-skills"      # A local directory, read in place
[machine.sources.mac.skills]

[machine.sources.team]
enabled = false            # Turns a shared source off on this machine

[machine.skills]
default_source = "mac"     # What shoal skill add and rm change; no default
```

A source is one location: a Git repository (`url`) or a local directory
(`path`, absolute or starting with `~/`), never both. `branch` and
`fetch_minutes` apply only to a `url`. A table under the source names each kind
of content it supplies, and a source without one is refused. `enabled = false`
leaves a source out, so a machine's own file can turn off a source the shared
config adds.

`[machine.sources.<name>.skills]` supplies skills: each `<path>/*/SKILL.md` is
one skill, named by its folder. See
[skill sources](../../../../../../docs/reference/install.md#skill-sources).

`[machine.sources.<name>.instructions]` supplies the user's instructions:
the `.md` files in `<path>` that Shoal writes into each AI tool's user
instruction file. Only a source with this table gives instructions, so a
repository's own `CLAUDE.md` never reaches yours. See
[user instructions](../../../../../../docs/reference/install.md#user-instructions).

`[machine.skills] default_source` names the source with a `skills` table that
`shoal skill add` and `rm` change where several could take the change and
`--source` names none.

### Proxies

```toml
[machine.proxies.cliproxy]
upstream = "http://127.0.0.1:8317"   # A gateway's server root; optional
key = { env = "CLIPROXY_API_KEY" }   # Optional; needs an upstream
```

A proxy is Shoal's retrying proxy for an agent's API requests. The built-in
`retry` is a proxy without an upstream, and `none` names no proxy, so no entry
takes either name.

- `upstream` is where it forwards them: a gateway's server root, which Claude
  Code and Codex share. Without it, requests go where they would without the
  proxy. For a Codex tool, `upstream` must not end in `/v1` or be on
  `chatgpt.com`.
- `key` is sent to the upstream as `Authorization: Bearer`, in place of the
  agent's own credentials. An `{ env }` reads the environment the agent runs
  with. A `key` needs an `upstream`.

See the [proxy](../../../../../../docs/reference/agents.md#retrying-proxy).

### Simulators

```toml
[machine.simulators]
max_booted = 2
max_devices = 4
idle_seconds = 120
allow_any = false       # true permits unconfigured --device requests with a --reason
default = "phone"       # Must name a profile; no default

[machine.simulators.profiles.phone]
device = "iPhone 17"
runtime = "iOS 26.5"    # Optional pin; otherwise the latest compatible installed runtime
requires_approval = false
approval_lifetime = "lease"
```

See [simulators](../../../../../../docs/reference/resources.md#simulators),
[simulator preferences](#simulator-preferences) and [approvals](#approvals).

### Webhooks

```toml
[machine.webhooks]
listen = "127.0.0.1:7473"   # No listener without it
```

`listen` is the address on which the daemon serves the routes of
[webhook triggers](#triggers). Shoal does not expose it to the internet: put a
tunnel or reverse proxy in front of it, such as Tailscale Funnel, cloudflared
or Caddy. See [webhooks](../../../../../../docs/reference/triggers.md#webhooks).

### Hub

```toml
[machine.hub]
enabled = true                           # This daemon takes the hub role
listen = "127.0.0.1:7474"                # The default
url = "https://shoal.example.ts.net"     # Default: http:// and the listen address
connect = ["ssh", "desk", "shoal", "daemon", "connect"]   # Overrides a joined machine's route
escalate_after_minutes = 30              # The default
placement = "balanced"                   # The default; or "local" or "external"

[machine.hub.forward]
"/quay/" = "127.0.0.1:8080"              # A path prefix and the local server it reaches
```

These options configure the [hub](../../../../../../docs/reference/network.md).

- `enabled` makes this daemon the hub that your other machines join.
- `listen` is the address the hub serves HTTP and WebSocket on. Shoal handles
  no TLS. On loopback, the default, nothing reaches the hub until a tunnel or
  reverse proxy is in front of it, such as Tailscale Serve, cloudflared or
  Caddy.
- `url` is the address members reach the hub at.
- `connect`, on a joined machine, is a command whose standard input and
  output link the daemon to the hub. It replaces the URL the machine paired
  at. The command ends in `shoal daemon connect` on the hub, such as over
  `ssh` or `docker exec`.
- `escalate_after_minutes` is how long a thread or approval request waits for
  a coordinator whose machine is offline. Then it passes to the next party
  above with an agent on a connected machine, or else to you.
- `placement`, on the hub, picks where a start that names no machine goes, as
  described below.
- `forward` maps path prefixes, each starting and ending with `/`, to local
  addresses, such as an app's own server. See
  [path forwarding](../../../../../../docs/reference/network.md#path-forwarding).

A start is placed whether its agent runs detached or in your terminal, unless
it needs its machine, as
[placement](../../../../../../docs/reference/network.md#placement) lists.
`--machine` always picks the machine.
`placement` takes these values:

- `local` keeps every start on the machine it was made on. A space a machine
  hands over goes to the hub's own machine, when that machine can launch its
  agent.
- `balanced` sends lasting work to a machine with room that is not at risk,
  whatever its availability, and disposable work, a start with
  `--disposable`, to any machine with room, `intermittent` ones first. The machine the start was made on comes next,
  then the machine with the most room for the start's weight. The machine
  must have the start's repository registered, matched by origin, and launch
  its agent there. Without such a machine, the start stays where it was made.
  Placement never clones a repository; the start reports the machines it
  skipped and why. [Placement](../../../../../../docs/reference/network.md#placement)
  gives the rules in full.
- `external` asks the app registered as the placer. It falls back to
  `balanced` when no app is registered, or the app does not answer within two
  seconds.

### Gateway

```toml
[machine.gateway]
enabled = true                               # This machine runs a gateway
listen = "127.0.0.1:7475"                    # The default
url = "https://shoal-api.example.ts.net"     # Default: http:// and the listen address
accounts = ["HN05"]                          # The provider's usernames that may sign in

[machine.gateway.provider]
issuer = "https://git.example.com"           # Default: the registered repositories' forge host
client_id = "…"
client_secret = { cmd = ["pass", "shoal/gateway-oidc"] }
```

These options configure the [gateway](../../../../../../docs/design/gateway.md),
through which apps without a daemon, such as a web app or a phone's, reach
Shoal.

- `enabled` has the daemon run the gateway and restart it when it exits.
- `listen` is the address the gateway serves HTTP and WebSocket on. Shoal
  handles no TLS. On loopback, the default, nothing reaches the gateway until
  a tunnel or reverse proxy is in front of it.
- `url` is the address apps and the provider reach the gateway at. Register
  `<url>/callback` as the redirect URI of the gateway's client with the
  provider.
- `accounts` lists the provider's usernames, its `preferred_username`, that
  may sign in. An empty list refuses everyone.
- `provider` names the OpenID Connect provider, such as Forgejo, that the
  gateway signs people in with. `issuer` defaults to `https://` and the forge
  host of the registered repositories, when they share one. `client_id` and
  `client_secret`, which takes the [value forms](#values) of a secret, are
  those of the gateway's OAuth application there.

`shoal config reload` applies a change by restarting the gateway.

### App store

```toml
[machine.app_store]
max_entry_mib = 16    # The default; at most 128
max_app_mib = 256     # The default
```

These are the limits of the [app store](../../../../../../docs/reference/apps.md)
this daemon keeps. `max_entry_mib` limits one entry, and `max_app_mib` all of
one app's entries together. Shoal refuses a write past either. On a joined
machine, the limits cover only its own entries; the hub's limits cover the
shared ones.

### Container runtime

```toml
[machine.containers]
runtime = "docker"      # Or "podman"; default: the first of them on PATH
```

`runtime` is the engine whose `compose` runs every workspace's
[containers](#containers), and the engine that runs the runner's
[`docker` jobs](../../../../../../docs/reference/ci.md#container-jobs).

### Daemon log

```toml
[machine.log]
level = "info"          # Shoal's own events: "off", "error", "warn", "info", "debug" or "trace"
dependencies = "warn"   # The events of the libraries Shoal uses, at the same levels
```

The daemon writes each event at or above the level to its
[log](../../../../../../docs/reference/daemon.md#the-log). `level` covers
Shoal's own events, and `dependencies` those of the libraries it uses, such as
its HTTP client. `shoal config reload` applies a change.

## Agents

### Agent

```toml
[agents]
default = "codex"        # Use Codex when the caller omits --agent and no ranking is set
ranking = [["claude-work", "codex"], "sonnet"] # Tiers of profiles, best first
switch = "any"           # Or "harness" or "off"
switch_after_minutes = 30
effort = "high"          # Share across agents that accept effort
retry = true
dirs = ["/tmp"]          # Directories every agent may read without a prompt
max_heavy_running = "dynamic" # Or a positive number, or "none"
git_profile = "agent"    # A Git profile for agents' Git commands; no default
```

- `default` selects a built-in AI tool or a named profile. Changing it leaves
  every profile's model and effort unchanged. Without a `ranking`, it is the
  one tier.
- `ranking` lists tiers of profiles, best first. A tier is a profile or a list
  of equal profiles. A launch without `--agent` takes the highest tier with an
  available profile, and within it the profile with the fewest running agents
  on this machine. A profile is unavailable while its last launch failed or a
  usage limit holds its key. A profile outside the tiers starts only through
  `--agent`. See
  [agent tiers](../../../../../../docs/reference/agents.md#agent-tiers).
- `switch` decides which profiles an agent whose profile runs out of usage
  may continue on: `any` profile of the tiers, only those of its own
  `harness`, or none with `off`, so it waits for the limit to lift.
- `switch_after_minutes` is how far off a limit's reset must be before an
  agent leaves its harness or its tier for another profile.
- `dirs` entries are absolute or start with `~/`. An empty list gives none.
- `max_heavy_running` limits one repository's heavy agents, within
  `machine.max_heavy_agents`. Set globally, it applies to each repository that
  sets none. `dynamic` adds no repository limit.
- `git_profile` names a [Git profile](#git-profiles) for tracked agents' Git
  commands, over every Git config file. See
  [agent accounts](../../../../../../docs/reference/agents.md#agent-accounts).

Set any [profile option](#ai-tools) under `[agents]` to share it. Only
`default`, `dirs`, `max_heavy_running`, `git_profile`, `ranking`, `switch` and
`switch_after_minutes` belong exclusively to the collection.

### AI tools

A `[agents.profiles.<name>]` table changes one of the
[AI tools Shoal includes](../../../../../../docs/reference/agents.md#ai-tools), or adds
another. A tool is an agent when it is built in or has a `command` or `base`.
It may share a name with a [command](#commands). A tool's name takes ASCII
letters, digits, `-` and `_` and starts with a letter or digit. No tool is
named `all`, which names every tool's
[instructions](../../../../../../docs/reference/install.md#user-instructions). An agent's name takes no uppercase letters and
starts with a lowercase one.

```toml
[agents.profiles.claude]
command = ["claude"]
model = "opus"
effort = "xhigh"
proxy = "cliproxy"      # A [machine.proxies] entry its agents go through

[agents.profiles.codex]
command = ["codex", "{args}"]
model = "gpt-5.5"

[agents.profiles.droid]
command = ["droid", "{args}"]
resume_command = ["droid", "--continue"]             # Optional
instructions = ["--system-prompt", "{instructions}"] # Optional
resume = ["--resume", "{session}"]                    # Optional
resume_latest = ["--continue"]                        # Optional
fork = ["--resume", "{session}", "--fork-session"]    # Optional
add_dir = ["--add-dir", "{directory}"]                # Optional
model_args = ["--model", "{model}"]                   # Optional
effort_args = ["--reasoning-effort", "{effort}"]      # Optional
gate = ["exec", "--allow", "shoal", "--schema", "{schema}", "{prompt}"] # Optional
gate_resume = ["exec", "--resume", "{session}", "--allow", "shoal", "--schema", "{schema}", "{prompt}"] # Optional
skill_dir = "~/.factory/skills"                       # Optional
instructions_file = "~/.factory/AGENTS.md"            # Optional

[agents.profiles.notes]
skill_dir = "/srv/notes/skills"   # A tool Shoal never launches

[agents.profiles.pi]
command = ["pi-acp"]
transport = "acp"       # "terminal" (default) or "acp"

[agents.profiles.claude-direct]
base = "claude"
env = { CLAUDE_CONFIG_DIR = "~/.claude-direct" }
env_remove = ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"]
proxy = "retry"         # Shoal's retries without claude's gateway

[agents.profiles.sonnet]
base = "claude"
family = "claude"       # The profiles you count as the same agent; default: its harness

[agents.profiles.happy]
enabled = false         # Offer happy-claude and happy-codex
```

Shoal merges each option at each path across layers. For each launch option,
an explicit request wins, then the profile, its nearest base that sets the
option, the shared value in `[agents]`, and finally the built-in or tool
default. For example, a shared `command` replaces built-in launchers. Choose
a command compatible with the argument templates of each affected tool.
Shoal substitutes placeholders once and keeps user arguments literal.

- `command` is the launcher: an argument array resolved through `PATH`, with
  the placeholders of [`[commands]`](#commands). `{prompt}` takes the system
  text and the first message, separated by a blank line. Without `{prompt}`,
  nonempty text becomes the first forwarded argument.
- `transport = "acp"` launches the tool over the
  [Agent Client Protocol](../../../../../../docs/reference/agents.md#acp-agents),
  detached from any terminal. Its `command` then serves ACP on its standard
  streams. `"terminal"` launches it in a terminal. `opencode` and `grok`
  default to `"acp"`, every other tool to `"terminal"`. A profile takes the
  nearest `transport` along its bases.
- `resume_command` restores a stopped agent's session without repeating its
  first prompt. `{prompt}` gives it what the restored agent is told. An
  argument that is exactly `{prompt}` is left out when the agent is told
  nothing.
- `resume` restores session `{session}`, and `resume_latest` the latest
  session in the workspace, when there is no `resume_command`. Both are built
  in for Claude Code and Codex. A tool without any of the three cannot be
  resumed.
- `instructions` passes the system text apart from the first message, as
  `{instructions}`, or `{instructions_toml}` for a TOML string literal.
- `fork` starts a new session from a copy of session `{session}`.
  `{directory}` names the workspace it works in.
- `add_dir` gives an agent another working directory, `{directory}`, for each
  `agents.dirs` entry and each directory Shoal adds. An empty list gives none.
- `model` and `effort` choose the model and reasoning effort. `model_args` and
  `effort_args` pass them, naming `{model}` and `{effort}`. Shoal skips each
  shared value whose template the launcher lacks. A missing template for a
  value set by the profile, a base, `--model` or `--effort` prevents the launch.
- `gate` runs the [gate](../../../../../../docs/reference/approvals.md#the-gate)
  once. Its arguments follow the launcher's words before `{args}`, or all of
  them, and name the prompt `{prompt}` and the schema of its result, as a
  file, `{schema}`, or as text, `{schema_json}`. `{output}` names a file for
  the result instead of standard output. The run is read-only but can run
  `shoal`. A tool without `gate` cannot be the gate.
- `gate_resume` runs the gate again in session `{session}`, which an earlier
  run reported.
- A tool without `gate_resume`, or whose runs report no session, starts a new
  session each time.
- `family` groups the profiles you count as the same agent, so a space that
  [avoids a family](../../../../../../docs/reference/agents.md#avoid-an-agent-family)
  avoids them all. It defaults to the nearest base's family, else to the
  profile's harness, the tool at the end of its bases. Only a profile takes it.
- `base` names another agent. A profile inherits its base's integration and
  options. Bases can have bases. Shoal rejects cycles and skips a shared
  `base` on its own target.
- `env` sets and `env_remove` removes variables for the tool's tracked agents
  and spaces without a worktree, after `[env]`, the agent account and secrets.
  Shoal merges `env` by variable. Each profile can remove a variable its base
  set or set one its base removed. A `CLAUDE_CONFIG_DIR` or `CODEX_HOME` set
  there is absolute or starts with `~/`, and cannot be removed.
- `enabled = false` turns a tool's agents off, as
  [AI tools](../../../../../../docs/reference/agents.md#ai-tools) describes.
  Happy is off until `agents.profiles.happy.enabled = true`.
- `retry` resends a turn that an API error ended. It defaults to `true` for
  Claude Code and its launch profiles, and `false` for other tools.
- `prompt_cache_minutes` sets how long the tool's prompt cache lives after its
  last request. Without it, Claude Code's comes from its environment and
  settings, Codex's is 45 minutes, and every other tool's is 30 minutes.
- `skill_dir` is where the daemon installs the
  [skill](../../../../../../docs/reference/install.md#agent-skill), absolute
  or starting with `~/`. Shoal creates it, for a tool with only a `skill_dir`
  too.
- `instructions_file` is the file the daemon writes the
  [user instructions](../../../../../../docs/reference/install.md#user-instructions)
  into, absolute or starting with `~/`. Shoal creates it, for a tool with
  only an `instructions_file` too.
- `proxy` names the [proxy](#proxies) the tool's agents send their API
  requests through: a `[machine.proxies]` entry, `retry` for the built-in
  proxy without an upstream, or `none`. It defaults to `retry` for Claude Code
  and its launch profiles, and `none` for other tools. Only Claude Code, Codex
  and their launch profiles take a proxy.

See [agents](../../../../../../docs/reference/agents.md#ai-tools).

### Desktop apps

```toml
[app]
default = "codex"   # "claude" (macOS), "codex" or "t3"; no default
```

`default` is the app `shoal open` opens without `--app`.

### Modes and rules

```toml
[modes.review-fixer]
implements = true
worktree = "agent"       # Or true or false; "agent" when unset, false without a repository
branch = true            # false: a workspace at a commit, without a branch or setup
repository = true        # false: a space without a repository
builds = true            # false: its agents only read, so new worktrees take no warmed outputs
rules = ["work", "worker"]
instructions = "Fix the findings of the latest review."
focus = true             # Over terminal.focus for its launches; unset follows it
idle_wake_minutes = 60   # Unset or 0 never wakes its agent
weight = "heavy"         # "light": no heavy slot; default "heavy", "light" for the built-in modes without a worktree
label = "needs-fixes"    # Default: unset

[modes.review-fixer.permissions]
push = "propose"

[modes.review-fixer.agents]
ranking = ["codex"]      # Over [agents] ranking for the mode's spaces
avoid_parent_family = true # Prefer another family than the parent's agent; default false

[rules.worker]
text = "Follow repository instructions in {worktree} at {path}."
```

A mode decides what an agent is told and what the space it starts has.
[Modes](../../../../../../docs/reference/modes.md#modes) lists the modes
and rules Shoal ships. `worker` always works in a worktree. The built-in `root`
and `system` modes cannot be configured, and of `review` only
`[modes.review.agents]` can.

- `implements` tells Shoal that the agent carries out its issue. Only
  `worker` and `coordinate` enable it by default.
- `worktree` decides whether the mode's agents work in a worktree, and who
  opens it:
  - `true`: the start opens it, for an issue on a branch named after the
    issue. A start on a task alone has no branch name, so its agent adds the
    worktree.
  - `"agent"`: a start on an issue or a task opens none. The agent reads its
    assignment, then
    [adds its worktree](../../../../../../docs/reference/workspaces.md#a-space-without-a-worktree-gets-one).
    A start that says where the worktree goes, such as `--branch`, `--pr` or
    `--copy`, still opens it.
  - `false`: the agent has none, and works in a space without a worktree.

  When no layer sets it, it is `"agent"` for a mode with a repository, and
  `false` for one without. `worker` takes `true` or `"agent"`, its default.
- `branch = false` starts a new workspace at a commit: at `--base`, else at
  the default branch's head, without a branch or setup, as a
  [workspace at a commit](../../../../../../docs/reference/create.md#workspaces-at-a-commit).
  A start in such a mode refuses what names or places a branch, such as
  `--branch`, an issue, `--pr` or `--copy`. The start opens the worktree, also
  with `worktree = "agent"`. `worker` always works on a branch.
- `repository = false` starts a space without a repository. Only the global
  config sets it. A `worktree` of `true` or `"agent"` beside it is refused.
- `builds = false` says the mode's agents neither build nor run tests. Its new
  worktrees start without warmed caches' outputs and never wait for a warming,
  as [workspaces that only read](../../../../../../docs/reference/setup.md#workspaces-that-only-read)
  describes. The built-in `review`, `audit` and `plan` modes set it.
- `rules` names the rules the agent's system text carries, in order. A mode
  that names a rule no layer defines is refused.
- `instructions` follow the agent's subject in its first message.
- `focus` decides whether the mode's launches take the terminal. A launch
  from a terminal that takes it also starts at once, past the limits. Set it
  for a mode whose agent needs your input to start, such as one without
  instructions.
- `idle_wake_minutes` is how long the agent may stay idle before Shoal wakes
  it.
- `weight` decides how the mode's agents take the machine's capacity, in a
  workspace or a space without a worktree. A `light` agent starts at once,
  holds no
  [heavy slot](../../../../../../docs/reference/queue.md#heavy-slots), and is
  never stopped for load or on idle. A `heavy` agent waits for a heavy slot.
  The built-in modes without a worktree are light, also when set to
  `worktree = true`. A space without a repository takes its mode's weight from
  the global config.
- `label` is a forge label. An issue or PR that carries it starts in this mode
  when its launch names none. No two modes may have the same label, and the
  built-in modes have none.
- `permissions` takes the keys of [`[permissions]`](#permissions).
- `agents` takes `ranking`, `switch` and `switch_after_minutes`, each over
  [`[agents]`](#agent)'s for the mode's spaces. A space's own `--agent-tier`
  and `--agent-switch` override the mode's. With `avoid_parent_family = true`,
  its agents avoid the [family](../../../../../../docs/reference/agents.md#avoid-an-agent-family)
  of the parent space's agent. Only the `review` mode sets it by default.

`[rules.<name>]` sets a rule's `text`, which any mode can list.

#### Text in Markdown files

A mode's instructions may also live in `modes/<name>.md`, and a rule's text in
`rules/<name>.md`. These directories go beside the global, shared or local
`config.toml`. They can also go in the
repository root or its `.shoal/` directory. A file adds its mode or rule when
no table declares it.

- A file in more than one of a layer's directories is an error that names
  both.
- Inline TOML wins over Markdown in each file's layer.
- The global config's text wins over the shared config's.
- A repository's text follows the global text, after a blank line. The local
  config's text wins over the worktree's.
- An empty repository value suppresses the repository's text, and an empty
  global value the built-in text.

Shoal reads the texts at launch.

#### Placeholders

Rules and instructions may use these placeholders. Unknown ones stay literal.

- `{worktree}`, `{branch}` and `{path}` of the space.
- `{head}`: what a workspace has checked out, such as `on branch fix` or
  `at commit 3f2a9c1 (pr8)`.
- `{pull}`: the number of the fork PR a workspace at a commit was made at;
  empty for any other.
- `{pr}`: that PR's selector, such as `pr8`; empty for any other.
- `{repo}`: the name of the space's repository, where it has one.
- `{updates}`: how the agent receives issue and PR activity.
- `{issue.number}`, `{issue.title}` and `{issue.url}` of the subject's issue.
- `{relabel}`: a sentence that has the agent swap its own mode's `label` for
  that of the mode that should carry out its plan, naming each mode with a
  label.

### Permissions

```toml
[permissions]
issue_open = "direct"                 # "deny", "propose", "gate" or "direct"
pr_open = "direct"                    # "deny", "propose", "gate" or "direct"
issue_other_repositories = "propose"  # "deny", "propose", "gate" or "direct"
merge = "propose"                     # "deny", "propose", "gate" or "direct"
push = "direct"                       # "deny", "propose", "gate" or "direct"
api_writes = "deny"                   # "deny", "propose" or "direct"
daemon = "deny"                       # "deny", "propose" or "direct"
admin = "propose"                     # "deny", "propose" or "direct"
skip_queue = "propose"                # "deny", "propose" or "direct"
notifications = "deny"                # "deny" or "direct"
decide = "deny"                       # "deny" or "direct"
ci_approve = "propose"                # "deny", "propose" or "direct"
pr_review = "propose"                 # "deny", "propose" or "direct"
triggers = "propose"                  # "deny", "propose" or "direct"
skills = "propose"                    # "deny", "propose" or "direct"
labels = "propose"                    # "deny", "propose" or "direct"
read_any_space = "direct"             # "deny", "propose" or "direct"
control_any_space = "deny"            # "deny", "propose" or "direct"
agent_tool_calls = "direct"           # "deny", "propose", "gate" or "direct"
read_store = "direct"                 # "deny", "propose" or "direct"
```

Permissions say what agents may do. From widest to narrowest:

- `"direct"`: at once.
- `"gate"`: after the [gate](#gate) allows it. No built-in mode sets it.
- `"propose"`: after an approval.
- `"deny"`: never.

Each key governs these actions:

- `issue_open` and `pr_open`: opening issues and PRs in the space's
  repository.
- `issue_other_repositories`: opening issues in other repositories.
- `merge`: `shoal merge` of a PR or a branch, its automatic merge, and
  `unmerge`.
- `push`: pushes to the repository's remotes, by `shoal pr open` or
  `git push`, and deleting branches on the forge with `shoal branch delete`.
- `api_writes`: `shoal forge api` requests other than reads.
- `daemon`: installing, starting, stopping and restarting the daemon, and
  `shoal update`.
- `skip_queue`: starting agents, commands and jobs ahead of the queue,
  regardless of `max_heavy_agents` and memory.
- `notifications`: reading your alerts and the inbox's daemon-wide problems.
- `decide`: deciding the approval requests of the spaces below, as you would.
- `ci_approve`: approving CI runs that wait for approval.
- `pr_review`: approving and requesting changes on PRs, as the host's
  [`review_token`](#forges).
- `triggers`: pausing, resuming and running [triggers](#triggers).
- `skills`: adding and removing skills in a
  [skill source](#content-sources) with `shoal skill add` and `rm`. Under
  `"propose"`, the request shows the skill's diff, and approval lets the
  same command, with the same files, proceed once.
- `labels`: creating, renaming, editing and deleting the repository's labels
  with `shoal label create`, `edit` and `delete`. Under `"propose"`, the
  command records a proposal, and approval makes the change. The approver may
  adjust a creation or edit, but not which label a deletion removes.
  Reading labels and putting existing ones on issues and PRs need none.
- `read_any_space`: reading spaces outside the agent's own space and those
  below it, as those below it. Under `"propose"`, a command that reads such a
  space asks once to read it. An agent that controls a space reads it too.
  It also covers Shoal's log, which holds every space's events.
- `control_any_space`: acting on spaces outside the agent's own space and
  those below it, as on those below it. Under `"propose"`, a command that
  names such a space asks once to reach it, and lists show only the agent's
  own subtree.
- `agent_tool_calls`: the tool calls an
  [ACP agent](../../../../../../docs/reference/agents.md#permission-requests)
  asks permission for, as its tool's own config decides.
- `read_store`: reading the store's change log and records, and copying the
  store, with
  [`shoal daemon dump`](../../../../../../docs/reference/daemon.md#the-change-log).
  The store holds every space's records and may hold credentials.
- `admin`: the rest of administering Shoal. That covers changing its config;
  registering, renaming and removing repositories, their local config and
  kept branches; `shoal cleanup` except `cleanup outputs`;
  `shoal setup --skip` and `shoal contribute`; adopting worktrees;
  restoring, copying and moving workspaces.

An agent sets a permission in config only to a value its space holds. It
changes a trigger only where its `triggers` is `"direct"`. Replacing the
config is yours.

`[permissions]` and `[modes.<name>.permissions]` take the same keys. A mode's
key resolves from the first of these that sets it:

1. the mode's `permissions`, in any layer;
2. `[permissions]`, in any layer;
3. the built-in mode's default;
4. the key's default above.

The built-in modes change these defaults:

- `chat`, `plan`, `coordinate` and `orchestrate` set
  `issue_other_repositories` to `"direct"`.
- `orchestrate` sets `merge`, `admin`, `skip_queue`, `notifications`,
  `decide`, `ci_approve`, `pr_review`, `labels` and `control_any_space` to
  `"direct"`, and `api_writes` and `daemon` to `"propose"`.
- `audit` sets `pr_open`, `merge` and `push` to `"deny"`.

See [mode permissions](../../../../../../docs/reference/modes.md#mode-permissions)
for how a space's permissions follow from its mode's.

### Gate

```toml
[gate]
agent = "claude"          # Default: the first profile of the tiers that can be the gate
ranking = ["codex"]       # The gate's own tiers; default: agents.ranking
instructions = "Follow CONTRIBUTING.md."
escalate = ["merging into a release branch"]

[gate.push]
instructions = "Tags are pushed only by the release workflow."
escalate = ["a push to a tag"]
```

The gate is the agent that decides a request under a permission of
`"gate"`. See [the gate](../../../../../../docs/reference/approvals.md#the-gate).
Shoal reads this table from the repository's checkout and the layers beside
it, never from the requesting workspace's worktree.

- `agent` is the AI tool that runs the gate. The next profile of the gate's
  tiers that can be the gate decides once more when the first fails.
- `ranking` gives the gate tiers of its own, as [`[agents] ranking`](#agent)
  does, over that key.
- `instructions` follow the gate's built-in instructions.
- `escalate` lists the cases the gate passes to you, each quoted word for word
  in its verdict. With none, the gate decides every request itself.

`[gate.<key>]` adds `instructions` and `escalate` for the requests one key
governs. It takes the keys that allow `"gate"`: `issue_open`, `pr_open`,
`issue_other_repositories`, `merge` and `push`.

### Secrets

```toml
[secrets.OPENAI_API_KEY]
value = { cmd = ["security", "find-generic-password", "-s", "shoal-agent-openai", "-w"] }

[secrets.AGENT_BROWSER_ENCRYPTION_KEY]
value = { cmd = ["op", "read", "op://Agents/agent-browser/key"] }
tools = ["agent-browser"]
requires_approval = false
approval_lifetime = "lease"   # Or "workspace"
```

Each entry is named after the variable that carries the value.

- `value` takes the [value forms](#values) of a secret. A `{ cmd }` value is
  its standard output, less one trailing line break.
- `tools` limits the secret to runs of those programs. Without it, the value
  joins every tracked agent's environment.
- `requires_approval` and `approval_lifetime` apply only to a secret with
  `tools`, as for a [protected resource](#approvals).

Shoal's state records where a value comes from, and a written value as its
digest, never the value itself. See
[agent secrets](../../../../../../docs/reference/agents.md#agent-secrets).

### Sleep

```toml
[sleep]
enabled = true          # Put idle agents to sleep once you are away from them
max_wait_minutes = 30   # The longest an idle agent you are engaged with waits for you
keep_leases_minutes = 30  # How long an asleep agent keeps its simulators and containers; 0 stops them as it sleeps
```

See [sleep](../../../../../../docs/reference/sleep.md) and
[leases while asleep](../../../../../../docs/reference/resources.md#leases-while-asleep).

### Alerts

```toml
[alerts]
settle_seconds = 5   # At most 60; 0 delivers each alert at once
```

`settle_seconds` holds an agent's unread alerts until none has arrived for
that long. See [settle alerts](../../../../../../docs/reference/alerts.md#settle-alerts).

### Triggers

```toml
[triggers.triage]
on = "timer"
at = "09:00"                      # Or ["09:00", "14:00"]; or every = "1h"
days = ["mon", "tue", "wed", "thu", "fri"]  # Every day when omitted
timezone = "Europe/Oslo"          # The local time zone when omitted
catch_up = "2h"                   # One interval for every, 24h for at
mode = "chat"
agent = "claude"
name = "Morning triage"
task = "Triage the issues opened since {{ previous_at }}."
overlap = "skip"                  # Or "queue" or "parallel"
filter = [{ path = "trigger", equals = "triage" }]
key = "{{ scheduled_at }}"
key_window = "10m"

[triggers.labelled]
on = "webhook"
secret = "FORGEJO_HOOK"           # A [secrets] entry; none accepts any request
signature = "forgejo"             # Or "github", or "hmac-sha256" with signature_header
issue = "{{ payload.issue.number }}"
filter = [
  { path = "headers.x-forgejo-event", equals = "issues" },
  { path = "payload.issue.labels[].name", equals = "agent" },
]

[triggers.review]
on = "webhook"
pr = "{{ payload.pull_request.html_url }}"
task = "Review the PR's new commits."
continue = true                   # Wake the agent this trigger started for the PR

[triggers.fix-main]
on = "unowned_issue"
label = "main-broken"             # Or blocking = true, or both
delay = "10m"
priority = "urgent"

[triggers.review-label]
on = "pull_request"
label = "review"                  # And or instead requested_reviewer = "login"
draft = false                     # Ready PRs only; true for drafts only
consume = true                    # Remove the label once a run starts
mode = "review"
```

A trigger starts an agent when its source fires, as `shoal start` would. See
[triggers](../../../../../../docs/reference/triggers.md).

A repository's trigger starts in that repository. A
[contribution](../../../../../../docs/reference/repo.md#contributions)'s
triggers come from its local config alone. A global trigger starts in the
registered repository its `repository` names. Without `repository`, it starts
in a space without a repository. Only the global file sets `repository`, and a
global `unowned_issue` or `pull_request` trigger needs one without lookups.

A higher layer's trigger replaces a lower layer's of the same name. The
global file's triggers never reach a repository's. Names follow port names.

#### Sources

`on` names the source.

- `timer` fires `every` interval after its last firing, or `at` each time of
  day, as `HH:MM`. `days` takes `mon` to `sun`.
- `webhook` fires for each request to its route on the
  [webhook listener](#webhooks).
- `unowned_issue` fires for each open issue of its repository that no space
  has worked on for `delay`, 10m by default. `label` matches an issue that
  carries the label, and `blocking = true` one that a space's blocker names.
  It needs one of them, and with both an issue must meet both. See
  [unowned issues](../../../../../../docs/reference/triggers.md#unowned-issues).
- `pull_request` fires for each open PR of its repository that meets its
  conditions: `label`, a label it carries; `requested_reviewer`, a login it
  requests a review from; `draft`, whether it is a draft. `consume = true`
  removes `label` from the PR once a run takes the request, and needs
  `label`. See
  [pull requests](../../../../../../docs/reference/triggers.md#pull-requests).

A timer's last firing outlives restarts. A time a daylight-saving change skips
fires at the next minute that exists, and a time it repeats fires once. Shoal
starts counting a trigger's times when it first reads the trigger, so a new
trigger never catches up on earlier times.

A webhook trigger's `secret` names a [secret](#secrets). A request must then
carry the HMAC-SHA256 of its body under that secret's value, in hex, where
`signature` says:

- `forgejo`: in `X-Forgejo-Signature`.
- `github`: in `X-Hub-Signature-256`, after `sha256=`.
- `hmac-sha256`: in the header `signature_header` names.

A repository's trigger takes its secret from that repository's local config,
and a global trigger from the global config. The secret reaches no agent.
Without `secret`, any process that reaches the listener fires the trigger,
this machine's agents included. Such a firing starts a space as you, whatever
that agent's own `triggers` permission.

An `unowned_issue` or `pull_request` trigger's firing also starts a space as
you. So whoever may label an issue or PR, block a space on an issue, or
request a review, can start an agent on it, agents included. A
`pull_request` trigger without `label` or `requested_reviewer` fires for
every open PR, so anyone who may open a PR, such as from a fork of a public
repository, starts an agent on their own code. Give such a repository's
trigger a label or a requested reviewer that only its maintainers set.

Lengths of time, such as `every`, `catch_up` and `key_window`, are whole
numbers each followed by `s`, `m`, `h`, `d` or `w`, largest first, as in
`1h30m`.

`catch_up` covers the times a timer missed while the daemon was stopped or the
machine slept. On its return, the newest missed time fires once when it is at
most `catch_up` old. The times before it, or every missed time when the newest
is older, are recorded as one skipped run.

#### The launch

The launch takes the keys of `shoal start`'s flags: `agent`, `mode`, `model`,
`effort`, `branch`, `base`, `issue`, `pr` (a PR URL), `name`, `priority`,
`permission` (a table of `KEY = VALUE`, as `--permission` gives them) and `in`
(a workspace's ID). `task` is the text after `--`.

Each of these keys, and `key`, is a template. `{{ path }}` looks up a value of
the firing's input document, such as `{{ payload.labels.0.name }}`. A string
or number becomes text, and an object or array JSON.

A timer's input has:

- `scheduled_at` and `fired_at`;
- `previous_at`: the last firing, or before the first, when Shoal first read
  the trigger;
- `trigger`: its name.

Times are RFC 3339, in the trigger's time zone.

A webhook's input has:

- `payload`: the JSON body, or a form-encoded body's fields;
- `body`: the body's text;
- `headers`, with lowercase names;
- `query`, `received_at` and `trigger`.

An unowned issue's input has:

- `issue`, with its `number`, `url`, `title` and `labels`;
- `unowned_since`: when it last became unowned;
- `blocked_spaces`: the IDs of the spaces whose blockers name it;
- `trigger`.

An `unowned_issue` trigger without `issue`, `pr` or `in` starts on the issue,
so a mode's `label` still picks its mode.

A PR's input has:

- `pull_request`, with its `number`, `url`, `title`, `labels`, `draft`,
  `head` and `base` branches, `head_sha`, `author` and
  `requested_reviewers`;
- `trigger`.

A `pull_request` trigger without `issue`, `pr` or `in` starts on the PR.

#### Runs

`overlap` decides a firing that would start a new space while the trigger is
busy. A trigger is busy while the agent of its last started run runs or is
queued, including a new space's launch that still waits in the agent queue,
and while a queued run of the trigger waits. A launch with `in` starts no new
space and never meets `overlap`:

- `skip` records the run as skipped.
- `queue` records the run as queued and launches it once that agent stops. It
  skips every further firing while one run waits.
- `parallel` launches at once. An `unowned_issue` or `pull_request`
  trigger's runs, one for each issue or PR, default to it, as do a
  `continue` trigger's.

`continue = true` keeps one space for each subject, the PR or issue that `pr`
or `issue` names, and sends a later firing's task to that space's agent. See
[continuing a subject's agent](../../../../../../docs/reference/triggers.md#continuing-a-subjects-agent).
It needs `pr` or `issue`, and refuses `in`.

`filter` lists conditions on the input. Each is a `path` with one of `equals`,
`not_equals`, `in`, `starts_with` or `exists`. `[]` after a key, as in
`payload.labels[].name`, matches when any element does.

`key` names what a firing is about. A run whose key matches that of a run the
trigger started within `key_window` is recorded as a duplicate. The keys
outlive restarts until their window ends. A webhook trigger without `key` takes
the request's `X-Forgejo-Delivery`, `X-Gitea-Delivery` or `X-GitHub-Delivery`
header. An `unowned_issue` trigger without one takes the issue's URL, and its
`key_window` is 24h unless it sets one. A `pull_request` trigger without one
takes the PR's URL and head commit, with a `key_window` of 30 days, and none
with `consume = true`. Any other trigger without one never drops a firing as
a duplicate.

## Terminal

```toml
[terminal]
focus = true             # Unset: focus only launches waiting for input
close_when_done = true
nested_zmx = false       # true runs agents and demos in zmx inside host places
default_host = "zmx"     # "zmx", "herdr", "rex", "tmux" or "zellij"
```

- `focus` decides whether the places `shoal start` opens take the terminal.
  Unset, a workspace shell or an agent waiting for its first prompt takes it,
  and an agent with input starts in the background. A launch from a terminal
  that takes it also starts at once, past the limits. A
  [mode's](#modes-and-rules) `focus` overrides it for its launches.
- `close_when_done` closes the place Shoal opened for a workspace once `done`
  keeps the workspace and the agent finishes its turn.
- `nested_zmx` runs agents and demos in a zmx session inside the host's pane,
  block or tab. `shoal attach` then reaches them from any other terminal. It
  needs zmx 1.0.1 or later.
- `default_host` is where launches run from a terminal no host serves: in
  detached zmx sessions, or as tabs, windows or sessions of the local Herdr,
  Rex, tmux or Zellij server. Turning that host off runs them in place.

Each host's table below overrides `close_when_done` and `nested_zmx` for its
own places. A host's `new_tab` or `new_window` set to `false` also keeps
queued starts out of it. See
[terminals](../../../../../../docs/reference/terminals.md).

### Herdr

```toml
[terminal.herdr]
enabled = true             # false treats a Herdr pane as a plain terminal
new_tab = true             # Open starts in a new tab inside Herdr
workspace_name = "{repo}"  # The workspace for tabs Shoal opens outside Herdr
tab_name = "{repo}#{issue_number} {name}"  # Optional
close_when_done = true     # Optional; over terminal.close_when_done
nested_zmx = true          # Optional; over terminal.nested_zmx
```

By default, Shoal labels tabs and windows with the space's name. Set
`tab_name` or `window_name` to a literal label or a template. Use `{name}`
for the space's name. Templates also accept `{repo}`, `{branch}`,
`{issue_number}` and `{issue_title}`. Issue fields are empty without an issue.
`{branch}` is the requested branch when the tab or window opens and the
allocated branch once the workspace exists. Shoal leaves unknown placeholders
literal and never expands placeholders inside inserted values.

`workspace_name` takes only `{repo}`. See
[Herdr](../../../../../../docs/reference/terminals.md#herdr).

### Rex

```toml
[terminal.rex]
enabled = true             # false treats a Rex terminal as a plain terminal
new_window = true          # Open windows beside the caller
placement = "window"       # "split" opens beside the caller's block instead
session_name = "{repo}"    # The session for windows Shoal opens outside one
window_name = "{repo}: {branch}"  # Optional; as tab_name
close_when_done = true     # Optional
nested_zmx = true          # Optional
inherit_config = false     # true loads your personal Rex config into Shoal's server
```

`session_name` takes only `{repo}`. Shoal's dedicated server ignores it and
opens each space's windows in the space's own session.

Shoal's dedicated Rex server loads Lua config over Shoal's defaults, each
later file over the earlier ones:

1. Your personal Rex config, only with `inherit_config = true`: the file
   `REX_CONFIG` names, else `rex/init.lua` in `$XDG_CONFIG_HOME` or
   `~/.config`. Only the global and shared configs set `inherit_config`.
2. `shared/rex.lua` beside the shared config, which every machine of a
   network shares.
3. `rex.lua` beside the global config, for this machine.

Each file is optional. See
[Rex](../../../../../../docs/reference/terminals.md#rex-config).

### tmux

```toml
[terminal.tmux]
enabled = true             # Unset: only when default_host = "tmux"
new_window = true          # Open windows beside the caller
placement = "window"       # "split" opens beside the caller's pane instead
session_name = "{repo}"    # The session for windows Shoal opens outside tmux
window_name = "{repo}: {branch}"  # Optional; as tab_name
close_when_done = true     # Optional
nested_zmx = true          # Optional
```

`session_name` takes only `{repo}`. See
[tmux](../../../../../../docs/reference/terminals.md#tmux).

### Zellij

```toml
[terminal.zellij]
enabled = true             # Unset: only when default_host = "zellij"
new_tab = true             # Open tabs beside the caller
placement = "tab"          # "split" opens beside the caller's pane instead
tab_name = "{repo}: {branch}"  # Optional
close_when_done = true     # Optional
nested_zmx = true          # Optional
```

See [Zellij](../../../../../../docs/reference/terminals.md#zellij).

## Workspaces

### Setup

```toml
[setup]
command = "scripts/setup.sh"             # Prepares a new worktree; must exit 0
copy_ignored = true                      # Copy the checkout's ignored files first
copy_ignored_exclude = ["node_modules/"] # Gitignore-style patterns not to copy; default []
presets = ["cargo", "bun"]               # Build tools to set up; default []
caches = ["frontend"]                    # Warmed caches new worktrees start from; default []
image = "rust:1.85"                      # Warm in this image, for [shoal, docker] jobs
```

- `command` is one executable path, relative to the worktree's root. Shoal
  runs it without shell parsing or `PATH` lookup. The workspace is ready only
  once it exits 0.
- `copy_ignored` copies the checkout's ignored files into a new worktree
  before `command` runs. A `.worktreeinclude` in the checkout limits what it
  copies.
- `copy_ignored_exclude` leaves out what its patterns match.
- `presets` names the build tools a repository uses: `cargo`, `npm`, `pnpm`,
  `yarn`, `bun`, `go`, `xcode`, `zig` and `ccache`. The global list applies
  to every repository that names none, and `presets = []` turns it off.
  A variable `[env]` sets wins over a preset's, and an
  [`[mcp]`](#mcp-servers) table over a preset's server.
- `caches` names the [caches](#caches) that each new worktree starts from,
  beside those its presets warm. Each listed cache must warm. An entry may be
  a table with a [`patience`](#caches), which defaults to `"always"` here.
- `image` warms the caches in that container image, with the mounts a
  `[shoal, docker]` job gets, so those jobs start from them. It applies on a
  machine whose runner runs the repository's `[shoal, docker]` jobs: Linux
  with a rootless Docker or Podman, and `runner.labels` that take them.
  Elsewhere the caches warm on the host. A cache warmed in an image serves
  only those jobs, and only while the image's ID, as the runtime has it, is
  the one it warmed in.

See [setup and hooks](../../../../../../docs/reference/setup.md),
[build tool presets](../../../../../../docs/reference/setup.md#build-tool-presets)
and [warmed caches](../../../../../../docs/reference/setup.md#warmed-caches).

### Hooks

```toml
[hooks]
pre_setup = "scripts/before.sh"       # Before tracked setup, without a terminal
post_setup = "scripts/attach.sh"      # After the workspace is ready
post_agent_exit = "scripts/exited.sh" # When a tracked agent exits
post_done = "scripts/done.sh"         # After assignment completion, before cleanup
post_ready = "scripts/ready.sh"       # After work is marked ready for review
pre_remove = "scripts/detach.sh"      # Before the worktree is removed
post_remove = "scripts/removed.sh"    # After removal, from the repository checkout
post_resource_acquire = "scripts/acquired.sh"  # After a permit is recorded
pre_resource_release = "scripts/release.sh"    # Before a permit is freed
```

Each value is one executable path, run without shell parsing or `PATH`
lookup. Give scripts a shebang, and put arguments and shell logic inside them.
A relative path resolves against the worktree's root, or for `post_remove`
against the repository checkout. A repository value replaces the global one.
See [setup and hooks](../../../../../../docs/reference/setup.md) and
[resource hooks](../../../../../../docs/reference/resources.md#resource-hooks).

### Environment

```toml
[env]
AGENT_BROWSER_SESSION = "{worktree}"
AGENT_BROWSER_PROFILE = "{worktree_path}/.agent-browser"
GOCACHE = "{cache.go}"
```

`[env]` adds variables to tracked executions, lifecycle hooks and exported
environments, of every space. A space without a repository takes the global
config's.

Values may use these placeholders, substituted once:

- `{worktree}`: the name of the workspace's directory;
- `{worktree_path}`;
- `{path}`: the directory the space works in;
- `{repo}` and `{branch}`;
- `{port.NAME}`: a reserved port;
- [`{cache.NAME}`](#caches): a shared cache's directory, or a workspace's
  private copy of a copy cache.

Unknown placeholders stay literal. Shoal never expands inserted values,
inherited variables or shell expressions. A space without a worktree leaves a
variable unset when its value uses a placeholder only a workspace has:
`{worktree}`, `{worktree_path}`, `{branch}` or a port. A space without a
worktree leaves one unset that uses a copy cache, which only a worktree has,
and a space without a repository also one that uses `{repo}` or any cache.

Names are ASCII identifiers, and `SHOAL_*` names are reserved. Values are
strings without NUL; an empty string sets an empty value. Reserved port
variables take precedence. See
[export a space's environment](../../../../../../docs/reference/modes.md#export-a-spaces-environment).

### Caches

```toml
[caches.go]               # Shared: one directory every workspace uses at once

[caches.frontend]
access = "copy"           # Each worktree gets a private copy; default "shared"
warm = ["npm", "ci"]      # Fills the cache in a worktree of the default branch
paths = ["node_modules"]  # Outputs in the worktree, relative to its root
tracks_env = false        # Whether the tool rebuilds what an [env] change affects
```

Each `[caches.NAME]` is a named cache, and `{cache.NAME}` names its directory
in `[env]`. Names are lowercase, like port names.

- `access = "shared"`, the default, gives every workspace of the repository
  the one directory at once. Use it only for tools that lock their entries or
  address them by content, never for build output.
- `access = "copy"` gives each worktree a private copy, which its commands
  keep until the worktree goes. With `warm`, each new worktree starts with a
  clone of the last completed warming, its private directory and `paths`
  both; what the worktree writes stays its own.
- `access = "wait"` and `access = "none"` give one command or warming at a time
  the one directory, for tools that neither lock nor share it. Only work that
  names the cache in its `caches` gets it. The rest waits its turn under
  `"wait"`, and gets an empty directory of its own under `"none"`, deleted once
  that work ends. `setup.caches` may not name such a cache, since the
  workspace's agent and terminals would keep it for as long as the workspace
  lasts.
- `warm` is the command and arguments that fill the cache, run in a worktree
  of the default branch without shell parsing. A first word with a `/` is a
  path relative to that worktree. It may be a table instead, with the command
  as `cmd` and the caches it needs as `caches`. The warmings of caches may not
  need each other. Each cache warms and keeps its snapshot on
  its own, so a failed or refreshing cache leaves the others' outputs usable.
  New worktrees start only from the caches [`setup.caches`](#setup) names.
- `paths` names the outputs a copy cache's warming leaves in the worktree.
  No two caches keep overlapping paths.
- `tracks_env = true` lets a new workspace start from a snapshot warmed under
  another `[env]`. Set it only when the tool rebuilds what an `[env]` change
  affects, as Cargo does. It defaults to `false` for a copy cache.

Whatever names caches, `setup.caches`, a command's `caches` or those of a
`warm` table, takes a name or `{ name = "frontend", patience = "30s" }`.
`patience` is how long that work waits for a warming that would bring it
useful outputs: `"always"`, `"never"` or a length of time. It defaults to
`"never"` for commands and to `"always"` elsewhere. See
[cache requirements](../../../../../../docs/reference/setup.md#cache-requirements).

See [warmed caches](../../../../../../docs/reference/setup.md#warmed-caches)
and [shared caches](../../../../../../docs/reference/setup.md#shared-caches).

### MCP servers

```toml
[mcp.docs]
command = "docs-mcp"         # The server's program; required for a new server
args = ["--stdio"]           # Its arguments; default []
env = { DOCS_TOKEN = "..." } # Variables it runs with
enabled = true               # Whether agents start it; default true

[mcp.xcode]
enabled = false              # Keeps the xcode preset's caches without its server
```

Each `[mcp.NAME]` is a stdio MCP server that the agents of the repository's
spaces start, beside their own. A space without a repository reads the global
config.

[Presets](#setup) bring servers of their own; `xcode` brings `xcode`, which
runs `xcrun mcpbridge`. A table with `command` defines its server whole and
replaces a preset's server of the same name. A table without `command` changes
the preset's `args`, `env` or `enabled`, and is refused when no preset brings
a server of that name.

Layers merge each server field by field, and `env` per variable. Names are
lowercase, like port names. See
[build tool presets](../../../../../../docs/reference/setup.md#build-tool-presets).

### Commands

```toml
[commands]
check = ["cargo", "test"]
edit = ["zed", "{path}"]
review = ["tuicr", "-r", "{diff_base}..HEAD"]
review-worktree = ["tuicr", "-w"]
deploy = { cmd = ["scripts/deploy.sh"], pause = false }
test = { cmd = ["npm", "test"], caches = ["frontend"] }
```

Each entry is a shortcut that `shoal run <name>` runs. It is an argument
array whose executable resolves through `PATH`. It runs in the workspace,
without shell expansion. A higher layer replaces the whole entry. Each run
waits until the memory the entry's earlier runs used is free, and a
workspace's agent is told to build and test through these entries; see
[waiting for memory](../../../../../../docs/reference/run.md#waiting-for-memory).

An entry may be a table instead, whose `cmd` is the argument array.
`pause = false` there says that its runs never pause: where higher-ranked
work or memory pressure would pause one, Shoal stops it and runs it again
once it fits. `caches` names the [caches](#caches) its runs need. Before a run
starts, its worktree takes the warmed outputs of each copy cache it has none
of.

These placeholders expand once: `{worktree}`, `{branch}`, `{path}`, and
`{diff_base}`, the fork point `shoal diff` compares against. A standalone
`{args}` inserts the forwarded arguments there; otherwise they are appended.

`edit` is what `shoal edit` runs, and `review` a review tool such as tuicr,
which `shoal run review` runs. An entry may share a name with an agent. See
[configured commands](../../../../../../docs/reference/run.md).

### Demos

```toml
[demos.tui]
cmd = ["cargo", "run", "--", "inbox"]  # Run in the workspace, restarted when it exits
open = ["scripts/open-demo.sh"]        # Optional: what `shoal demo open tui` runs instead

[demos.web]
preset = "web"                         # "server", "web" or "simulator"
cmd = ["npm", "run", "dev"]
scheme = "https"                       # Optional: the URL's scheme; http by default
ports = ["web"]                        # Optional: named ports reserved before it starts

[demos.app]
preset = "simulator"
cmd = ["scripts/run-app.sh"]
viewer = ["serve-sim", "--port", "{port}", "{udid}"]  # Optional: the default; false turns it off
```

Names follow port names.

- `preset` says how the demo reaches you. `ports` and `open` replace the
  preset's parts.
- `viewer`, for a simulator demo, shows its device on another machine. It
  starts when someone opens the demo there. `{udid}` is the device's UDID and
  `{port}` the port the viewer serves on.

See [demos](../../../../../../docs/reference/demos.md).

### Ports

```toml
[ports]
start = 49152           # The automatic range
end = 65535
on_conflict = "suggest" # Or "auto"

[ports.web]
port = 3000
env = "PORT"
reason = "Frontend dev server"
on_conflict = "auto"    # Optional; over the table's
requires_approval = false
approval_lifetime = "lease"
```

`start`, `end` and `on_conflict` are keys of the table itself, so no port can
take those names.

- `port` is the named port's preferred port.
- `env` names the variable that carries the port, in place of
  `SHOAL_PORT_<NAME>`.
- `on_conflict = "auto"` takes a free port instead of suggesting one.

See [ports](../../../../../../docs/reference/resources.md#ports)
and [approvals](#approvals).

## Issues, PRs and merges

### Issues

```toml
[issue]
required_labels = ["type/"]  # Default: []
assign = "agent"             # "agent", "user", "both" or "none"
area_prefix = "area/"        # Default: unset
```

- `required_labels` lists prefixes. Every new issue needs a label that starts
  with each of them, so `area/` takes any area label. An empty list in a
  higher layer turns inherited entries off. See
  [repository conventions](../../../../../../docs/reference/issues.md#repository-conventions).
- `assign` says whose accounts join the assignees of an issue a space links
  as assigned. `agent` adds the agent account while an agent works the issue,
  `user` adds your own login for every assigned link, `both` does both, and
  `none` adds no one.
  See [assignees on the forge](../../../../../../docs/reference/links.md#assignees-on-the-forge).
- `area_prefix` is the prefix of the labels that name an issue's areas. The
  [agent queue](../../../../../../docs/reference/queue.md#queue-order) starts
  new workspaces whose issues share fewer areas with existing workspaces
  first. Unset, areas order nothing.

```toml
[priority.labels]   # Default: none
urgent = 75
"low-priority" = 25
```

`[priority.labels]` gives forge labels a priority from 0 to 100. A space or
launch given no priority takes the highest that its issues' labels map to.
See [queue order](../../../../../../docs/reference/queue.md#queue-order).

### PRs

```toml
[pr]
draft = false                       # Open new PRs as drafts
required_labels = ["area/", "type/"] # Default: []
undraft_on_ready = true             # `shoal ready` takes a draft PR out of draft
draft_on_unready = false            # `shoal ready --undo` returns it to draft
progress = false                    # Show the space's progress in its draft PR bodies
watch_merge_runs = false            # After a PR merges or `shoal merge` pushes, watch the default branch's CI runs for its commit
```

- `required_labels` works as for issues.
- `progress` shows each agent's progress on its draft PRs, until they leave
  draft.
- `watch_merge_runs` links to a space the default branch's CI runs for each
  merge of its work, and reports how they end. That covers a PR it watches or
  opened that merges into the default branch, and a local `shoal merge` that
  pushes its branch. The runs' queued jobs rank with the space.

See [issue and PR actions](../../../../../../docs/reference/issues.md#issue-and-pr-actions),
[ready for review](../../../../../../docs/reference/completion.md#ready-for-review)
and [progress](../../../../../../docs/reference/progress.md).

### Reviews

```toml
[review]
require_for_pr = "off"     # A new PR needs a finished, resolved review of HEAD
require_for_ready = "off"  # `shoal ready` needs one too
require_for_merge = "off"  # `shoal merge` needs one of what merges, a PR or a branch
design_check_after = 3     # The review round from which the reviewer is asked about the design; 0 turns it off
unit = "pr"                # What one review covers: "pr", the whole change, or "commit", each commit
```

The `review` mode's agent tiers choose the reviewer. Set
`[modes.review.agents] ranking` to give it tiers of its own.

Each `require_for_` key takes `"off"`; `"agents"`, which holds agents and the
commands they run; or `"all"`, which also holds your own. A refused command
names `shoal review request`. See
[local reviews](../../../../../../docs/reference/reviews.md#local-reviews).

`design_check_after` takes a round, or `0`, which turns the question off. From
that round of reviews of the same work, the reviewer's request gives the round and the files the
earlier findings name most, and asks whether those findings are symptoms of
the design. See
[the design question](../../../../../../docs/reference/reviews.md#the-design-question).

`unit = "commit"` reviews a branch commit by commit, one review per commit,
and a head passes a gate once every commit of its series does. A new version
of the series goes back to the reviewer only where its commits changed. A
series of one commit, or one that holds a merge, is reviewed as a whole. See
[commit-by-commit reviews](../../../../../../docs/reference/reviews.md#commit-by-commit-reviews).

### Merges

```toml
[merge]
enabled = true    # false turns local merges off; PRs still merge
confirm = true    # Ask before a local merge that pushes
push = false      # Push the default branch after a local merge
method = "squash" # "merge", "rebase" or "squash"; no default
```

- `enabled = false` turns local merges off. It leaves PR merges and
  `shoal merge --into` alone.
- `method` sets how a local merge, a PR merge and `shoal merge --into` merge,
  unless `-X` says otherwise. Without it, a PR merges by the forge's default,
  and the others fast-forward or create a merge commit.

See [local merges](../../../../../../docs/reference/branches.md#local-merges).

#### The merge queue

```toml
[merge.queue]
enabled = true                                  # Default: false
label = "merge"                                 # The label that queues a PR
batch_size = 5                                  # The most PRs one batch tests
checks = ["ci / rust (fmt, clippy, test) (push)"] # Required with enabled = true
```

With `enabled = true`, PRs reach the default branch through a queue. A PR is
queued while it carries `label`, added by the user's login. Shoal replays up
to `batch_size` queued PRs onto the default branch's head by `[merge] method`,
which must then be `"rebase"` or `"squash"`, and pushes the result as the branch `shoal/queue/<default branch>`. Once every
commit status context that `checks` names has succeeded on that commit, the
default branch fast-forwards to it. A batch that fails is split in half, and
a PR whose own batch fails leaves the queue.

Shoal reads `[merge.queue]`, and the `[merge] method` the queue replays by,
only from the `.shoal.toml` committed to the default branch, as this machine
last fetched it, so every machine drives the queue alike.

With the queue on, `shoal merge` of a PR adds `label` with your login instead
of merging, and a local merge into the default branch is refused. See
[merges through the queue](../../../../../../docs/reference/issues.md#through-the-merge-queue).

The queue needs a forge that marks a PR merged at a commit and tells who
added a label and at which head, which Forgejo does, and the repository's
`allow_manual_merge` setting. A machine drives the queue with the user's
login for the forge. In a network, one such machine drives it, and another
takes over when it leaves a step undone for five minutes. See
[the merge queue](../../../../../../docs/design/links.md#the-merge-queue).

### Conflicts

```toml
[conflicts]
sensitive = ["src/version.rs", "migrations/**"] # Default: []
between_spaces = true # Default: false
```

`sensitive` lists the files that hold a number each change picks for itself,
such as a schema migration or a protocol version. It takes paths and globs
relative to the repository root. The merge queue reads the list committed
at the default branch's commit that a batch builds on. See
[files changed on both sides](../../../../../../docs/reference/branches.md#files-changed-on-both-sides).

`between_spaces = true` checks the branches of the repository's unfinished
workspaces against each other and tells their agents when two conflict. See
[conflicts between spaces](../../../../../../docs/reference/branches.md#conflicts-between-spaces).

### CI

```toml
[ci]
cancel_on_conflict = false  # Cancel a PR's CI once its head conflicts with its base
cancel_superseded = false   # Cancel default-branch CI once a newer default-branch head exists

[ci.attest]
test = "test"               # `shoal run test` attests the CI check `test`
```

- `cancel_on_conflict` cancels a PR's waiting and running CI runs at its head
  once Shoal reports that head's merge conflict with the PR's base. Only the
  daemon of the workspace that owns the PR cancels.
- `cancel_superseded` cancels, once the default branch moves, the waiting and
  running runs on its older commits of each workflow that has a run on the
  new head. A space following its merge's runs then takes the first later run
  that contains its merge.
- `attest` names, for a [command](#commands), the CI check its runs attest.
  A run of the command in full that succeeds at a committed HEAD posts the
  check's attestation, which Shoal's action lets the CI job skip its steps
  on. Names are lowercase, like command names. See
  [attested checks](../../../../../../docs/reference/ci.md#attested-checks).

On a forge that cannot cancel runs, Shoal logs the skipped cancel. See
[cancelled runs](../../../../../../docs/reference/ci.md#cancelled-runs).

### Runner

```toml
[runner]
enabled = false       # Run the repository's CI jobs on this machine
labels = ["shoal", "{os}", "{os}-{arch}", "docker"]
permit = "builds"     # Optional: a resource pool each job holds one permit from
default_image = "data.forgejo.org/oci/node:lts"
```

- `labels` names the `runs-on` labels the runner registers, which decide the
  jobs it takes. `{os}` stands for the host's system, `linux` or `macos`, and
  `{arch}` for its architecture, such as `x86_64` or `arm64`. The default
  registers the [host labels](../../../../../../docs/reference/ci.md#labels).
  A list replaces it: drop a label to stop taking its jobs, or add one, such
  as for hardware the host has. The runner registers `docker` only where a
  [container runtime](#container-runtime) serves its API on this machine.
- `default_image` is the image a `docker` job without a `container:` key
  runs in. JavaScript actions, such as `actions/checkout`, need its Node.
- `permit` names a [resource pool](#resource-pools). Each job waits for a free
  permit and holds one while it runs.

The daemon applies a change to `[runner]` in the local config at once, and in
the other files within a minute. See
[runner](../../../../../../docs/reference/ci.md#runner).

## Cleanup

```toml
[cleanup]
grace_minutes = 10   # 0 removes at once

[cleanup.auto]
enabled = true       # Remove idle, clean, pushed or merged workspaces
idle_minutes = 10

[cleanup.merged]
enabled = true       # Remove merged workspaces once unused, done or not
idle_minutes = 240

[cleanup.pr]
enabled = true       # Remove completed workspaces once every watched PR has merged

[cleanup.done]
enabled = true       # Clean up after `shoal done`; false keeps the space for review

[cleanup.restore]
retention_days = 30  # How long restores, checkpoints and alerts stay
archive_max_mb = 50  # Unsaved files an agent's exit or stop checkpoint keeps
```

- `grace_minutes` is how long every unattended removal waits, except one for
  low disk space.
- `retention_days` is how long Shoal keeps a removed space restorable, with
  its log and files. It is also how long Shoal keeps checkpoints, copies that
  `shoal files` fetched from another machine, and your alerts, read or not.
  The repository of the space each is about sets it; an alert about no space,
  or about a space without a repository, takes the global setting.

Global changes apply on reload, and repository ones on the next sweep. See
[automatic cleanup](../../../../../../docs/reference/removal.md#automatic-cleanup),
[assignment completion](../../../../../../docs/reference/completion.md#assignment-completion)
and [checkpoints and restore](../../../../../../docs/reference/removal.md#checkpoints-and-restore).

## Resources

### Resource pools

```toml
[resources.signing]            # Standalone mutex; raise capacity for a semaphore
capacity = 1
reason = "Signing service"
kind = "semaphore"             # Or "rwlock"
requires_approval = false
approval_lifetime = "lease"

[resource_pools.devices]
capacity = 2                   # Total permits across the pool

[resource_pools.devices.resources.alpha]
capacity = 1

[resource_pools.devices.resources.beta]
capacity = 2                   # Within the pool limit
```

Global resources are shared across repositories, and a repository's across
its workspaces. A repository cannot redefine a global name.

- `capacity` is 1–65535 and defaults to 1. A pool's defaults to its members'
  total. Every pool needs members.
- `kind = "rwlock"` allows shared readers or one writer, and needs capacity 1.

Names are lowercase letters, digits, `_` or `-`, start with a letter, and have
at most 64 characters. See
[resource pools](../../../../../../docs/reference/resources.md#resource-pools)
and [approvals](#approvals).

### Related repositories

```toml
[resources.server]
kind = "repo"
repo = "saldoir-server"        # Registered name or ID, or a remote URL
```

A resource of kind `repo` is a registered repository that a workspace may
read. Its capacity must be 1. See
[related repositories](../../../../../../docs/reference/resources.md#related-repositories).

### Simulator preferences

```toml
[simulators]
preferred = ["phone"]          # Profiles to try, in order
requires_approval = false
approval_lifetime = "lease"
```

`preferred` orders the [simulator profiles](#simulators) that
`shoal acquire sims` tries, globally or per repository. Flags override it.

### Containers

```toml
[containers]
compose = "compose.yaml"       # Relative to the worktree root
ports = ["db", "cache"]        # Named ports reserved before the project starts
start = "acquire"              # Or "setup"
```

- `compose` gives each workspace its own Compose project from that file.
  Without it, the repository's workspaces have no containers.
- `ports` lists named ports to reserve, as `shoal acquire ports/NAME` does, so their
  `[ports.<name>]` tables apply. The project reads each from its variable,
  such as `${SHOAL_PORT_DB}`.
- `start = "setup"` starts the project once setup readies the workspace,
  before its post-setup hook and agent. With `"acquire"`, it starts on
  `shoal acquire containers`.

See [containers](../../../../../../docs/reference/resources.md#containers).

### Approvals

`requires_approval = true` makes a scoped acquisition an approval request. It
applies to a resource, a named port, a simulator profile, `[simulators]` or a
secret with `tools`.

`approval_lifetime` says how long an approval lasts:

- `"lease"`, the default: until release.
- `"workspace"`: later acquisitions of the same member and settings need no
  new approval until the workspace is removed.

Repository defaults cannot relax a protected machine profile. See
[resource approvals](../../../../../../docs/reference/approvals.md#resource-approvals).

## Apps

```toml
[apps.quay]
board = "main"
[apps.quay.columns]
todo = "grey"
```

`[apps.<name>]` holds the settings of an app built on Shoal, such as Quay. Any
file takes it: a repository's tracked file or local config for that
repository, or the global config for every repository. Shoal checks only that
it is a TOML table. It layers each one as it layers its own options: a table
merges key by key with the one below it, and any other value replaces what is
below. The app reads the result for a space, a repository or the global
config alone. See [apps](../../../../../../docs/reference/apps.md).
