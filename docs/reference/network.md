# Network

Choose one machine as the hub and [join the others](#pair-and-join).
Each machine runs its own work. The hub routes commands and chooses
where new work starts.

| Task | Where to look |
| --- | --- |
| Check connectivity or change membership | [List, rename, revoke and leave](#list-rename-revoke-and-leave) |
| Fix a version mismatch | [Follow the hub's version](#follow-the-hubs-version) |
| Share settings or checkouts | [Shared config](#shared-config) and [shared repositories](#shared-repositories) |
| Run work elsewhere | [Start](#start-on-another-machine), [placement](#placement) or [move](move.md) |
| Recover work | [Offline requests](#requests-for-an-offline-machine), [takeover](#take-over-a-space-from-an-offline-machine) and [diverging copies](#retire-a-copy) |

## Inspect one machine

```sh
shoal queue --machine m2
shoal leases --machine m2
shoal log --machine m2
shoal alert list --machine m2
```

Use the number, name or ID from `shoal network ls`. Give `--machine` alone
for this machine. These commands work from a space without a repository.
Choose either a machine or a space, including a space selected by issue or PR.
Each command checks the same permissions as a local read.

Shoal prints the machine name above the listing. With `--json`, each result
has a `machine` object and the usual result in `listing`. The object gives
the machine's `name`, its `location` (`"here"` or `{"other": "member ID"}`)
and its `online` status when selected. Queue, leases and log need a live
connection. They report an error if the machine is unavailable. The
[alert list](alerts.md#alerts-on-a-hub) can show saved copies.

## Pair and join

Choose one machine as the hub. These examples use the host names `desk`
for the hub and `laptop` for the machine joining it. Only your own terminal
can pair, join, leave, revoke or rename machines.

1. **On both machines**, [install Shoal](../../README.md#install) and start
   the daemon. Use the same release on both machines.
2. **On desk**, enable the hub in its global config. `config set` reloads
   the config for you.

   ```sh
   shoal config set machine.hub.enabled true
   ```

3. Join [over SSH](#join-over-ssh) or [through a URL](#join-through-a-url),
   then [check the connection](#check-the-connection).

### Join over SSH

Use SSH if you can log in to desk as the user running its daemon. You need
no pairing code, hub URL or proxy.

1. **On laptop**, check that SSH can run `shoal` on desk without prompting
   for a password. Replace `desk` with your SSH host. If the remote `PATH`
   lacks `shoal`, use its absolute path in both SSH commands.

   ```sh
   ssh desk shoal --version
   ```

2. **On laptop**, join through the same host.

   ```sh
   shoal network join --connect "ssh desk shoal daemon connect"
   ```

### Join through a URL

This example uses [Tailscale Serve](https://tailscale.com/docs/reference/tailscale-cli/serve)
to give the hub's local HTTP listener an HTTPS address. Sign in to the
same tailnet on both machines.

1. **On desk**, forward requests to the default listener. Follow any prompt
   from Tailscale to enable HTTPS.

   ```sh
   tailscale serve --bg 7474
   ```

2. **On desk**, set `machine.hub.url` in the global config to the HTTPS
   URL Serve prints. Do this before running `shoal network pair` because
   it puts that URL in the code. With the default URL, laptop would try
   to connect to its own loopback address (`127.0.0.1:7474`).

   ```sh
   shoal config set machine.hub.url https://desk.example.ts.net
   shoal network pair
   ```

3. **On laptop**, run the complete `shoal network join` command that
   `pair` printed, including the quotes. The code admits one machine
   within ten minutes. If it expires, run `shoal network pair` again on desk.

### Check the connection

**On desk**, list the machines after either join.

```sh
shoal network ls
```

Look for `hub` beside desk and `connected` beside laptop. If the connection
fails, run `shoal status` **on laptop** to see why.

## The hub and its members

The hub runs its own spaces. A hub without repositories serves only as
the hub. Each joined machine opens one link to the hub and reconnects with
backoff after a sleep or a network change. The hub never connects to a
machine.

`shoal network join` uses the host name by default. Pass `--name <name>`
with either route to choose another name. Shoal refuses a name made only
of digits or of lowercase letters followed by digits, such as `m2`, since
these names read as selectors. A machine that left or was revoked joins
again as a new member.

`shoal status` shows the daemon's role and, on a joined machine, its
membership and connection state.

## Join through a command

`--connect` checks that the command answers and saves it as the machine's
route to the hub. The daemon uses the command's standard input and output
as the link. It restarts the command with backoff and logs its standard
error. [`[machine.hub] connect`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
overrides the route a machine joined by.

The command ends in `shoal daemon connect` on the hub. It relays standard
input and output to the running daemon's socket, byte for byte. It fails
when no daemon runs there and never starts one.

## Listener and encryption

The hub serves HTTP on `[machine.hub] listen` and WebSocket connections at
`/hub`. A tunnel or reverse proxy handles TLS, so `shoal status` on the hub
and `shoal network ls` still show the local listener as unencrypted.

You can also run `shoal network pair` on any joined machine. The code is
the whole quoted URL, including the hub's key fingerprint and a secret.
`pair` warns when the URL uses `http://` to reach another machine.

Treat the entire pairing URL as a secret. Shoal authenticates and
encrypts the [link](../design/hub.md#the-link) independently of the proxy.
The joiner proves it knows the code without sending the secret.

## Install Shoal from the hub

On a computer without Shoal, run the install command printed by
`shoal network pair`. Check that the script URL belongs to your trusted
hub before running it. Keep the command private because it includes the
pairing code.

The hub's listener serves that script. The script downloads exactly the hub's
version for the platform from its GitHub release. It checks the download as
[`shoal update`](install.md#update-a-downloaded-binary) does. It installs it as
a downloaded binary at `~/.local/bin/shoal`. On macOS, it installs
`~/Applications/Shoal.app` instead and links that path to it. It then runs
`shoal daemon install`, and `shoal network join` with the code, which pins the
hub's key.

The script installs nothing where `shoal` is already installed at either path.
Run `shoal network join` there instead. It installs neither the
[runtime dependencies](../../README.md#runtime-dependencies) nor agent tools
and their logins. A machine clones a repository once a start there needs it.

## List, rename, revoke and leave

Run `shoal network ls` on any member to see machine numbers, names,
versions, last contact, [availability](#availability) and
[update progress](#update-the-hub). Use `--json` for permanent IDs and
[placement data](#placement). Use `--devices` to inspect [clients and
devices](#devices).

The hub records its contact with each connected machine about once a minute
and when the machine's link ends. If the hub stops first, a machine that stays
away shows the last recorded contact, about a minute early at most.

To rename machine 2, run `shoal network rename m2 travel`. To remove its
access, run `shoal network revoke m2`. Check the number first.

A connected machine that has not reported its capacity takes no placed work,
and `network ls` shows it as `undescribed`, without `capacity` in `--json`. When
a machine cannot measure its capacity, or cannot build or send its report,
it tells the hub why apart from that report. `network ls` shows the reason, such
as `could not report its spaces: approval request s8/ap1 has an invalid
record`, until a report with its capacity gets through. `--json` gives it as
`unreported`: what `failed`, `measure` or `report`, and the `error`.

Use the number, name or ID from the listing. With no value, `--machine`
selects this machine even outside a network. Put it last or before
another flag so it cannot consume the next argument.

Rename from any member, including the hub. Choose a unique name of at
most 40 characters that meets the [join rules](#the-hub-and-its-members)
and differs from member IDs. Selectors change immediately. Offline
members learn the name on reconnect. Update settings whose `on` uses
the old name. The command lists known consumers but leaves config alone.
IDs survive renames.

Use `shoal network leave` to revoke this machine's credential. If the
hub is unreachable, follow the command's instructions to revoke on the
hub. Revoked members remain listed and reserve their numbers for seven
days. Rejoining creates a new membership.

## Devices

An app on a machine without Shoal, such as one in a browser or on a phone,
reaches Shoal through a gateway, which `[machine.gateway]` in the
[config](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#gateway)
runs on a machine. Each install of it that signs in is a device, and the web
origin or app ID it signs in through is its client. The first sign-in from a
client asks you to approve the client. A device acts as you.

The hub keeps the clients and devices, or this machine's daemon when it
joined no network. So a device that signed in through any machine's gateway
reaches every machine's spaces.

`shoal network ls --devices` lists each client, who approved it and when, then
each of its devices: the name its app gave it, its ID and when it last
renewed its tokens. `--json` gives the clients with their devices.

`shoal network revoke` takes a device's ID, or a client's origin or app ID,
such as `https://quay.example.com` or `com.example.quay`. A name that matches
no device or client names a machine.

- Revoking a device closes its connections at once and refuses its tokens.
  Its app signs in again to come back, as a new device.
- Revoking a client revokes its devices, and its next sign-in asks for
  approval again.
- `--devices` picks among the clients and devices instead of the machines,
  and takes no name.
  `--devices --all` revokes every device.

A device that does not renew its tokens for 30 days is removed. Only you
list and revoke clients and devices.

## Refused links

The hub refuses a link that presents:

- a revoked credential. The machine stops trying until it joins again.
- a credential another machine's link holds, as a copy of a state directory
  does. The machine is told to join as a machine of its own.
- another Shoal version. The hub records an alert that names the machine, its
  version and the update to run.

A refused machine keeps working on its own. One refused for its version also
proves its key to the hub, which then counts it as back: it is no longer
[dark](#takeover-after-going-dark), so the hub takes none of its spaces over,
and `hub ls` shows the version it runs. It still counts as offline for alerts
and escalations. One at risk that stops trying its link, as when it sleeps,
goes dark again 15 minutes after its last proof.

## Update the hub

Run `shoal update` on the hub or a connected member. The hub coordinates
the rollout. Its [automatic update](install.md#automatic-updates) or a
Homebrew upgrade on the hub can also start one. The
[`daemon` permission](modes.md#permitted-actions) applies.

**The command returns when the rollout is recorded.** Follow progress
with `shoal network ls`. During staging, requesting the current release
cancels the rollout. Naming a different target with `--version` restarts
staging.

### The stage

The hub first stages the release itself, then sends each connected machine a
notice of it, signed with its key. A machine whose link opens during the stage
gets the notice then. Each machine reports one of these stages:

- `staged`: it downloaded and checked the release into its state directory,
  without replacing its binary.
- `waits for brew upgrade`: Homebrew installed Shoal there, and an alert tells
  you to run `brew upgrade hn05/tap/shoal`. The machine counts as staged once
  its binary runs the release, and holds its restart onto it until the hub
  switches.
- `failed`: the download or its checks failed, with the error.
- `won't follow`: `[machine] auto_update` is off there, or it runs a
  development build.
- `can't read its state`: the release is older than the state that machine's
  release migrated. This stops the rollout before any machine switches, and
  an alert names the machine. Only `shoal update --version` naming that
  release rolls it out again; the hourly check and a bare `shoal update`
  leave it.

The stage ends once every connected machine reported, or after 30 minutes.
It waits for a machine's `brew upgrade` until then. `shoal network ls`
shows the rollout and each machine's stage.

### The switch

The hub installs first. As it restarts, it tells connected members
that staged the release to switch. Managed daemons restart when idle.
An alert names work holding up a restart after ten minutes. Follow the
printed instructions for foreground daemons.

Look for `runs it` in `shoal network ls`. Tracking ends when all
following machines return or after 30 minutes. A machine that missed
the switch can [catch up](#follow-the-hubs-version). On a machine
refused for its version, `shoal update` updates that machine locally.

## Follow the hub's version

A machine follows the hub's version. Once the hub refuses it for running
another version, a downloaded Shoal installs exactly the hub's release, older
or newer, as `shoal update --version` does: the copy it staged, or else a
download. It first checks that the hub's key signed which release that is. A managed daemon then restarts on the release
once idle, with its agents running through the restart, and connects again. A
foreground daemon tells you to restart it.

A machine never installs a release too old to read the state its newer release
migrated. It tells you to update the hub instead, with `shoal update` on the
hub or on a machine connected to it. `shoal network join` never
suggests such a release either.

[`[machine] auto_update = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
turns following off. It also keeps a machine from
[installing the latest release](install.md#automatic-updates), which a joined
machine never does.

A Homebrew installation never updates on its own. Its machine tells you to run
`brew upgrade hn05/tap/shoal` there. When the hub runs an older release, which
Homebrew never installs, the machine tells you to update the hub instead.

A machine that does not follow, or fails to, stays off the hub and tells you
what to run. So does the hub's alert about it. For a machine that follows, the
hub raises that alert only once it has refused the machine for 30 minutes.
Within the window of a [planned restart](#planned-restarts), the machine counts
as connected, so either alert counts from the window's end.

## Settings from another machine

A setting whose `{ cmd }` names a machine with
[`on`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#values)
takes its value from that machine. A token or key set up once, such as in that
machine's keychain, then serves every machine.

Agent tools' own logins, such as Claude Code's and Codex's, are not shared.
Those tools own the files, and their rotating refresh tokens would log out the
other copy.

The daemon that needs the value sends the command over its link, and the hub
passes it on. The named machine runs it as the user, for at most a minute, and
sends the output back. When `on` names this machine, the command runs here.

A space's process
asks its own daemon for the setting's value, and that daemon runs only the
command its config gives.

The daemon fetches the value once per operation, so a rotated value applies
at once. The machine that asked keeps the last value in memory, never on disk.
It uses that value while the named machine cannot be reached. Without one,
reading the setting fails, naming the machine and the setting.

The hub records which settings each machine fetched from which machine, and
when, never the values. `shoal network revoke` stops a machine from asking
again. It lists the settings that machine fetched, for you to rotate, since a
value it received cannot be taken back.

## Shared config

Every machine of the network, the hub's own included, shares the
[shared config](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#files-and-layers):
`shared/config.toml`, `shared/rex.lua`, `shared/modes/` and `shared/rules/`.

A machine sends the hub each of those files it edited within ten seconds, or
at once on `shoal config reload` and `shoal config set --shared`. It sends the
original text, including invalid edits. Each machine applies usable settings
and alerts locally about skipped fields or files. Repair the file and reload;
the correction follows the same sync path.

The hub keeps whichever edit reached it last, a removal included. Every other
machine writes it and applies it. An edit made while a machine is offline goes
once its link opens.

A joining machine takes the hub's copy of each file it has, and sends those
the hub lacks. When a copy replaces an edit the hub never got, the machine
keeps that edit as `<file>.backup`, such as `shared/config.toml.backup`, and alerts
you naming it.

## Repositories across machines

`shoal repo ls` lists each repository once: this machine's first, then those
only other joined machines register. Registrations match by origin, as
[registering](repo.md#register-a-repository) matches them, and a
repository without an origin is an entry of its own. Where another machine
registers a repository, its row names the machines that do, this machine
first. In `--json`, an entry holds this machine's registration, with the
other machines' under `elsewhere`, each with its `machine` and `machine_id`.
The `shoal start` repository picker offers the same entries.

A repository that is not shared stays on its machine.
[`shoal start --machine`](#start-on-another-machine) clones it on another
machine on demand.

## Shared repositories

Machines also share the repositories you mark shared.
`shoal repo add <url> --shared` adds one shared. `shoal repo share [repo]`
shares a registered one, which needs an origin. `shoal repo ls` shows which
are shared.

Every other machine registers a shared repository as `shoal repo add <url>`
would, matched by origin:

- Where it has no repository of that origin, the machine clones it at once in
  the background, under its own `root_dir`. The clone takes the same name
  where no repository there has that name, and otherwise one from its URL.
- A repository of that origin the machine already has, whatever its name,
  keeps that registration and becomes shared.
- A [`shoal contribute`](repo.md#contributions) clone that becomes shared is
  no longer removed on its own.

Machines clone from the origin, never through the hub. A clone that fails
records a `shared_repository_failed` alert naming
`shoal repo add <url> --shared`, which registers it once you fix the cause.
Otherwise the machine tries again when it next connects to the hub. The hub's
own machine tries again when its daemon restarts.

`shoal repo unshare [repo]`, or removing a shared repository, stops sharing it
on every machine. Each machine keeps its registration.

### Shared repository settings

`shoal config set --repo r12 --shared` and `unset` edit
`.shoal/shared.toml` beside the repository's machine-local config.
Only the user can edit this layer. Without `--shared`, edits stay on this machine.

The hub synchronizes the shared file by origin across existing registrations.
Sharing settings never requests a clone. Machines keep the agreed copy even
without a registration and apply it when one appears. A machine preserves a
replaced edit in `shared.toml.backup`. To clear settings everywhere, unset
their keys. A missing file takes the agreed copy again.

## Availability

Each machine is `always_on` or `intermittent`. `network ls` shows each machine's
availability with its reason, and `shoal status` shows this machine's.

[`[machine] availability`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
sets it, with the reason `set`. Under `auto`, the default, the hub guesses it
from how reachable the machine was, never from what powers it:

- A machine whose link was open less than 95% of the last 7 days is
  `intermittent`, and any other is `always_on`. The reason reads
  `connected N% of 7 days`.
- An absence shorter than 5 minutes counts as connected, such as a network
  blip or a daemon restart.
- The hub's own machine counts as connected while its daemon runs with the
  machine awake.
- For the first day the hub knows a machine, it goes by the battery instead. A
  machine with one is `intermittent` (`new, battery`), and one without is
  `always_on` (`new, no battery`).

The hub tells each machine its availability when its link opens and whenever
it changes.

## At risk

A joined machine other than the hub's own is at risk while it may soon go
dark:

- from its sleep's [announcement](#sleep-announcement) until it fully wakes;
- from its [shutdown](#shutdown) until the shutdown is cancelled;
- while its user has [walked away](machine.md#walking-away), on an
  `intermittent` machine, whatever its `keep_awake`;
- while it runs on its battery below 20%, on an `intermittent` machine.

An `always_on` machine ignores walking away and its battery, since a machine
without a user reads as idle nearly all the time. Once the cause ends, the
machine is no longer at risk, and nothing moves. The battery level is fixed,
not a setting.

The machine reports whether it is at risk with its capacity, at once as that
changes, and `network ls --json` shows it as the capacity's `at_risk`. A machine
whose link drops while its last report said it was at risk
[goes dark](#takeover-after-going-dark) then. A link that drops after a
[planned restart's](#planned-restarts) notice goes dark only once its window
ends. A link the hub ends itself, as when its hub role ends or it revokes the
machine, counts as no drop. An
at-risk machine takes no lasting work that placement sends it.

## Spaces of other machines

Each machine keeps its own spaces. It reports a summary of each to the hub as
it changes, and all of them again whenever its link opens. A summary holds:

- the space's number, name and kind;
- its repository, by origin;
- the space above it, which may run on another machine;
- its mode, what lists show it doing, and its progress;
- whether it has an agent, and the name of the one that runs there;
- its open threads and approval requests;
- on an `intermittent` machine, since when it has changes the hub's
  [package](#packages-on-the-hub) of it lacks (`unsent_since`), none while the
  package is current.

`shoal list`, `shoal inbox` and `shoal status <space>` on any machine of the
network show the other machines' spaces as their machines last reported them.
Once they do, every row names its machine. A scoped caller sees a space its
scope reaches through the spaces above it, on any machine. The `--repo`
filter matches another machine's spaces by their repository's origin.

A machine the hub has not heard from since keeps its spaces listed, with when
the hub last saw it. A revoked machine's spaces leave the hub's lists. A hub
that cannot be reached leaves the other machines out, with a warning.

`shoal status` of another machine's space, by its ID or by its number, prints
its status line, which names that machine, as its machine last reported it.
That machine keeps the space's sections, sessions and transcripts, so
`shoal view` of the space shows only its line and relations.

## Space numbers across machines

The network's machines number their spaces from one sequence, so a
[space number](workspaces.md#space-numbers) names the same space on every
machine. The hub keeps a few spare numbers for each machine, so creating a
space never waits for the hub. A machine that runs out of spares while it
cannot reach the hub numbers above its own highest number.

Another machine's space or spares may have held a space's number first, as
after running out of spares or when a machine joins with spaces of its own.
The space then takes the smallest number free on the hub, and its threads and
approval requests follow it, as `s4/t2` and `s4/ap3`. Its machine tells you and the space's
agent the old and new numbers in a `space_renumbered` alert. The space that
held the number first keeps it.

A space that `shoal move --machine` or `--ssh` moves between the network's
machines keeps its number. A space that `shoal move -o` wrote takes a new
number when it is imported after its source is gone.

## Worktree numbers across machines

Worktrees have one sequence on the network too, so `w12` names the same
worktree on every machine, and a machine's
[replica](workspaces.md#give-a-space-access-to-a-worktree) of it. When a
worktree's number changes, as when a machine joins with worktrees of its own,
the spaces with access to it get a `worktree_renumbered` alert.

## One machine per space

The hub lists a space ID under one machine, the first that reported it. A
second machine that reports it, as after copying a state directory, is left
out. It raises an alert naming the command that resolves the conflict there:
`shoal rm` of its copy, or first `shoal start --copy` to keep it as a new
space. Once the first machine's space ends, the copy takes its place.

An import, as by [`shoal move`](move.md), claims the ID first. The machine a
space moves to takes the ID over. The machine it moves from keeps a copy
without a conflict until it ends the space there. That copy never takes the ID
back, so removing and restoring the space on the machine it moved to finds no
other machine running it.

`shoal restore` of a space another machine runs is refused, naming
`shoal move` and a copy, while that machine is connected or the hub keeps no
package of the space. While the hub cannot be asked, the restore goes on. A
duplicate then shows as a conflict once both machines report it.

## Commands for another machine's space

Run space commands on any member. The hub routes them to the owner,
which checks your identity and permissions. Agents retain their scope.
For actions set to `propose`, repeat the command after
[approval](approvals.md) on the requesting machine.

You can follow sessions and read attached files remotely. File listings
name the host instead of giving a local path. Use `shoal files add` to
transfer files. Messages with local attachments, lease changes, demo
starts, agent hooks and `resume --focus` or `resume --execution` require
the appropriate machine.

**Check the space's status and log before retrying a timeout.** A
request that reached the owner may still finish after the command fails.

## Paste images through an attach

An agent reads a pasted image from the clipboard of the machine it runs on.
Attached to an agent on another machine, `shoal attach` pastes your images
there:

- Ctrl-V pastes the image your clipboard holds, whether your terminal sends
  it as a control character or as the extended key report some agents ask
  for. With no image there, Ctrl-V reaches the agent as a key.
- A dropped image file pastes that file. Your terminal pastes its path,
  which names no file on the other machine.

The image becomes one of the space's [attached files](files.md), listed as
`pasted`, and the other machine types its copy's path into the agent as a
paste, escaped as terminals drop a file. Claude Code reads that path as the
image. Another agent receives the path as pasted text. An image above 100 MiB
is not pasted, and the attach says so.

Reading the clipboard needs `osascript` on macOS, `wl-paste` from
`wl-clipboard` under Wayland, or `xclip` under X11. Without one, Ctrl-V
reaches the agent as a key. A dropped file needs none of them. Dropped files
are PNG, JPEG, GIF and WebP images.

Only an attach through the hub pastes images. In a plain `ssh` session,
Shoal sees none of your keys, so attach from your own machine to paste. A
local attach needs nothing, since the agent reads your own clipboard, and a
demo takes no images.

## Select another machine's spaces

`shoal stop`, `shoal resume`, `shoal restart` and
`shoal restore --discard-agent` take `--machine <number, name or ID>`, which
repeats.
It selects the spaces of that machine that `--all` would select there, by what
the machine last reported:

- `stop` selects those with something to stop;
- `resume` selects those whose saved work an unfinished assignment resumes;
- `restart` selects those with an agent running;
- `restore --discard-agent` selects those with something to discard.

The reports name the machine of each space elsewhere, as `--json` does in
`machine`.

## Pickers

Without a target, a command's picker offers this machine's spaces, then the
other machines' spaces that the request it sends for the picked space
reaches. Each machine's daemon judges its own spaces for that request. The
picker offers every space of an offline machine. Each space names its machine,
and an offline machine's says when the hub last saw it. Choosing a space acts
as naming it does.

The picker of `shoal resume` offers the other machines' spaces with something
to resume.

A command that works in the space's worktree, terminal or files here offers
only this machine's spaces, as `cd` and `exec` do.

## Requests for an offline machine

While a space's machine is offline, a message, an answer, an approval decision
or a stop for the space waits at the hub. The command says so, naming the
machine, when the hub last saw it and when the request expires. The hub
delivers what waits, in order, once the machine connects.

A request still waiting after seven days is dropped. The space whose process
sent it, or else you, hears of it in a `hub_expired` alert. A request the
machine received, but whose link closed before it confirmed that it ran, is
reported the same way. The hub never sends such a request twice.

`stop --machine` reports one line per offline machine, with how many stops
wait for it. Under `--machine`, `resume` and `restore --discard-agent` skip an
offline machine's spaces, naming it, and go on with the others.

Any other command for an offline machine's space fails at once, following a
session included. The error names the machine and when the hub last saw it.
Where the hub keeps a package of the space, it also names `shoal restore <id>`,
which [takes the space over](#take-over-a-space-from-an-offline-machine) here.

`shoal restore <id>`
[reopens a removed space](removal.md#restore-a-removed-space) on the machine
that keeps its record. That machine runs workspace setup and the post-setup
hook, then resumes the saved agents unless you pass `--no-resume`. With
`--focus`, Shoal starts one agent there at once and attaches your terminal
here. If several stopped agents are available, you pick one here. If none
stopped, you can pick from the saved sessions. The report names the machine.

To open the space here instead, use `shoal move <id> -o FILE` followed by
`shoal restore --from FILE` while the other machine is online.

## Start on another machine

`shoal start --machine <number, name or ID>` starts a space on another joined
machine. The space goes below the space `--parent` names, else below the
caller's own, as
[a start on this machine](../design/spaces.md#where-a-new-space-goes) does. A
`--machine` without a value, or one that names your own machine, starts the
space on it, as a start the hub never [places](#placement) elsewhere.

Your machine's daemon forwards the start through the hub. That machine's
daemon starts it as its own `shoal start` does, so the space's queue, limits,
cleanup, ports and leases are that machine's. Its queue starts the agent in
the background there, with that machine's agent tools and modes. `--mode`
names one of that machine's modes, which decides whether the start makes a
workspace or a space without a worktree. A terminal's picker lists those
modes.

Your machine refuses the start before anything goes there when the hub lists
that machine without the `--agent` it names, for the start's repository or
outside one. The refusal names the connected machines that list that agent.
A machine that has not reported yet, or has not registered the repository,
gets the start and decides there.

That machine finds the repository by its origin. Where it has none, it clones
it as `shoal repo add <url>` does. A start below another machine's space, on
any machine, in a repository the starting machine lacks, clones it from the
origin URL that the space's machine reports to the hub.

A `--base` goes as the origin's branch of that name, or as a commit that one
of the origin's branches holds. A base with commits only your machine has,
such as a stacked branch you have not pushed, goes along as a Git bundle of
what the origin's default branch lacks. So nothing needs a push first.

`--wait` follows the workspace's preparation there. `--here` and `--focus`
start the agent there at once. Once the workspace is prepared, they attach
your terminal to the agent as `shoal attach` does. Without a terminal, they
leave it running there.

From your own terminal, a start that would open focused here starts and
attaches the same way: one whose mode or `[terminal]` sets `focus = true`, or,
with the setting unset, one whose agent waits for your input. So a plan space,
or an orchestrate space on no task, opens in your terminal on another machine,
as it opens focused here. An agent that runs in an app there, such as Happy,
has no session to attach to, so the start returns as a background start does.

`--fork` first carries the forked session's files there. That machine's agent
tool looks for them under the repository's settings, so its agent starts from
them. `--copy` and `--checkpoint` carry the copied files there, except ignored
ones, as a bundle of the copied HEAD and of a commit that keeps them. The
copy's new branch there starts at that HEAD, with the files unsaved.

`--in` names a workspace of your machine, so it does not combine with
`--machine`.

## Placement

Use `--machine` to choose a destination. Otherwise Shoal first checks
whether the work needs a particular machine.

- Existing spaces, including starts with `--in` and workspaces reopened
  by branch or issue, run on their owner. Reading a worktree or copying
  its live files also points to its owner.
- Local paths, repository setup and agents that need your terminal
  stay here. A session fork or checkpoint can travel.
- Conflicting requirements fail. [Move a space](move.md) to bring the
  worktrees together.

For other starts, the hub uses its
[placement policy](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub).
Eligible heavy starts wait in [the pool](#the-pool). A directly placed
start uses the destination queue. A start that skips the queue can
attach your terminal immediately.

### Why a machine was skipped

Read the reason printed by `shoal start` or inspect `placement` in JSON.
Check `shoal network ls --json` for the machine's last report.

- **Can it run this start?** Check the repository origin, available
  modes and agents in `capacity`. A mode's weight can differ by machine.
  A machine with `max_heavy_agents = 0` cannot take heavy starts.
- **Is it accepting work?** Check for a missing report, a [pause](machine.md#pausing-a-machine),
  a user who [walked away](machine.md#walking-away) or
  [memory pressure](queue.md#memory-admission). Lasting work avoids
  [at-risk machines](#at-risk). Disposable work can use them.
- **Why another machine?** `balanced` considers queue load, free memory,
  demand from repositories a machine alone serves (`exclusive`),
  [warmed cache](setup.md#warmed-caches) readiness and relative speed. A speed of
  200 means comparable work took half as long. No shared measurements
  means no speed estimate. See the [ranking rules](../design/hub.md#policies).

If no machine fits or has room, `balanced` leaves a directly placed
start on your machine. Heavy starts in the pool wait for a bid.

If the hub is unreachable or the chosen machine never received the
request, Shoal can start locally with a warning. If the hub may have
accepted the request, check `shoal list` before trying again.

### The pool

Under a non-local policy a start that is heavy everywhere it fits can
wait at the hub, even with only one eligible machine. Forced starts
(`--now` or `--focus`), copies, forks, local-only bases and starts the
caller cannot resolve bypass the pool.

Look for `pool` in the machine column of `shoal list`. The space already
has a number and can own an issue. It survives hub restarts. While
connected to the hub you can use the following commands.

- Inspect `shoal status` or `shoal progress --space`.
- Use `shoal set` to change priority, name or [blockers](progress.md#edit-space-blockers).
- Use `shoal stop` to prevent a claim, `shoal resume` to offer the
  start again or `shoal rm` to remove it.

Each eligible machine checks blockers and ranks the start alongside its
local queue. It bids only when it can take the start now without pausing
other work, and [reserves room](queue.md#pool-bids) for at most three seconds.
The hub picks among the bids within two seconds of the first.
The winner uses the reserved slot for setup and launch. Once recorded
there, the space belongs to that machine.

`shoal queue start` on a pooled start has the hub grant it now to the
machine `--machine` names, or else to the one `balanced` ranks first, which
starts it at once regardless of its limits, as the `skip_queue` permission
allows. Where that machine is offline, the command fails and the start stays
in the pool. Where the machine does not confirm the start, the command fails
too, but the grant stands, and the machine starts the space as it next reads
the hub's pool.

The pool also keeps the CI jobs the machines report, each once with its own
number, which machines bid for as for a start, as
[Jobs in a hub](ci.md#jobs-in-a-hub) says. Unlike a start, a job goes back to
the pool when the machine that won it cannot start it.

### External placement

Under `placement = "external"`, an unscoped client on the hub's machine, such
as an app's server, registers as the placer with `shoal-client`'s
`hub::Placing`. It answers each snapshot the hub sends it, of the start and
every connected machine, with the machines in order of preference. The latest
registration takes over from the one before.

The hub places a start by `balanced` instead, and the start names it, when:

- no placer is registered;
- the placer does not answer in the time the
  [configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
  gives;
- it answers with a machine that is not connected, lacks the start's
  repository or cannot launch its agent there, since placement never clones
  a repository.

## The space tree across machines

The tree of spaces may span machines. A space stays below the space above it
when it moves to another machine without that space, or when
`shoal start --machine` starts it there. Its machine reads that parent from
what the hub lists of it, as it reads a parent of its own. The space's
permissions stay no wider than the parent's, as the parent's machine last
reported them.

Removing a space first removes the spaces below it on other machines, through
their own machines. A space below that cannot go keeps the space above. So
does a removal that confirmed only the spaces it saw here.

A space on an offline machine cannot go. For a removal you or an agent asked
for, the hub holds that space's removal until its machine connects. The space
above stays until it is removed again.

What a space passes up the tree reaches the nearest party above with an agent,
wherever it runs, or else the user. That covers its agent's alerts, threads, approval requests,
completion, ready marks and exits, and the issue and PR activity of a space
without an agent. That party decides the space's approval requests, where it may, answers
the threads it holds and sends it alerts from its own machine. A machine whose
link to the hub is down keeps what its spaces pass up, and sends it once the
link opens.

A thread or approval request that waits for a coordinator whose machine is
offline passes on after
[`[machine.hub] escalate_after_minutes`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub).
A machine within the window of a [planned restart](#planned-restarts) counts as
online, and its time offline counts from the window's end.

## Packages on the hub

An `intermittent` machine keeps the latest package of each of its workspaces
and spaces without a worktree on the hub, so their work outlives the machine
going away. A package is what [`shoal move --keep -o`](move.md) writes: a new
checkpoint of a workspace with a bundle of its commits, its agents' session
files and its records. Unlike a copy, it also holds the space's attached files
and threads. The hub's package keeps the space's own ID, and the machine builds
it without stopping its agents.

**Check freshness before takeover.** The package may lack recent work.
An intermittent machine checks at turn end and every ten minutes. It
normally sends changes at most every five minutes. [At risk](#at-risk),
it checks immediately and every minute and sends changes without that
delay. Failed sends still wait five minutes.

A member checks for missing packages on reconnect, availability changes
and before announcing sleep or shutdown. An always-on member normally
sends packages only for sleep or shutdown. The hub itself sends none.

The hub replaces a package only with a complete update at least as new.
It drops packages when the space ends or the member is revoked. An
always-on machine's temporary packages normally disappear when it
reports no risk. Hand-over packages survive that report.

If you see `hub_package_refused`, check free space in the hub's state
directory against [`disk_free_gib`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#overload).
Until space is available, new packages can fail.

## Take over a space from an offline machine

`shoal restore <space>`, by number or ID, takes over a space whose
`intermittent` machine is offline, from the package the hub keeps of it. An
agent does so as its [`admin` permission](modes.md#permitted-actions) allows,
as for `restore --from`.

The restore fetches the package and imports it under the space's ID, as
`shoal restore --from` does. Its claim makes the space this machine's. It
queues the restores of the space's agents, which continue their sessions. It
warns when the machine had changes the package lacks, naming how old the
oldest is.

## Retire a copy

When the machine a space was taken from connects again, the hub names the
spaces taken over meanwhile. The machine retires its copy of each: it stops
the copy's agents and removes it through the removal path. The removal keeps a
checkpoint, the agents' sessions in its removal record, and the branch. It
leaves the spaces below, whose parent now runs on the other machine. A space
that came back to the machine meanwhile stays.

A copy that changed after the hub's package also raises a `space_diverged`
alert, naming what opens that work. For a workspace, that is
`shoal start --copy <id> --checkpoint <number>` with the checkpoint its
removal kept. For a space without a worktree, it is its agents' sessions.

A copy the machine cannot remove raises a `space_conflict` alert, naming the
error and `shoal rm <id>`. The hub asks the machine again the next time it
connects.

## Hand-over

[Leaving under `handover`](machine.md#handing-work-over) or
[pausing](machine.md#pausing-a-machine) saves sessions and sends final
packages for active turns, queued starts and restores. The hub's own
machine transfers work only on pause. Standalone machines keep it.

Work tied to the source stays there. Examples include CI workspaces,
launches waiting on a queue entry without a space ID and unfinished
preparation that needs a local branch, copy, checkpoint or Git profile.
Portable preparation starts afresh. Queued launches keep their blockers
and priority. [Detached commands](run.md#runs-apart-from-their-caller)
travel too. Reader access ends when either space leaves.

Check the `handed_over` alert before resuming anything.

| Outcome | What to do |
| --- | --- |
| Another machine took the space | Use its usual ID. The source [retires its copy](#retire-a-copy) on return. |
| The hub kept the package | Wait for capacity. If the source returns before placement, check for `handover_failed`. |
| The package never arrived | The space stayed here. Check the reported reason. |
| Release went unconfirmed | Wait for reconciliation on reconnect. The source suppresses restore because the space may already have left. |

If continuation fails, follow the `handover_failed` alert. It names
`shoal resume <id>` on the source or `shoal restore <id>` to take over
from the package.

## Shutdown

A joined machine tells the hub as it shuts down, whether it is `always_on` or
`intermittent`, and keeps its spaces. The hub's own machine and a machine in
no network tell nothing.

The [stop before the shutdown](load.md) saves the agents first. The machine
then sends the notice a [sleep](#sleep-announcement) sends, and the packages a
sleep sends, but those of the spaces a hand-over sent. The notice names each
space whose agent worked or waited to be restored before the stop, or whose
agent the stop saved mid-turn, and an `always_on` machine sends their packages
too. It sends until a second before logind's `InhibitDelayMaxSec` ends. For a
signal, it sends for 15 seconds, which the service definition's stop timeout
adds to the daemon's own.

The hub then [waits for the machine](#takeover-after-going-dark). The machine
restores its spaces at boot. Once its link opens, it
[retires its copy](#retire-a-copy) of each space the hub took over meanwhile.

The daemon counts every SIGTERM or SIGINT it receives as a shutdown, on any
platform. So a logout that ends the daemon, a service manager's stop and
Ctrl-C of a foreground daemon tell the hub too. `shoal daemon restart` and
upgrades announce a [planned restart](#planned-restarts) instead.
`shoal daemon stop` tells the hub nothing.

When a shutdown is cancelled, the machine tells the hub it stays, and the hub
no longer waits for it.

## Sleep announcement

A joined machine announces its sleep, whether it is `always_on` or
`intermittent`. On macOS, it acts on IOKit's will-sleep notification. On
Linux, it acts on logind's `PrepareForSleep` under a sleep delay lock.

It first sends the hub one notice, naming each space whose package lacks
changes and since when. It then sends a new package of each space that changed,
all at once. An `always_on` machine keeps no packages current, so it sends a
package of each space with an agent working or queued instead. It sends until a second
before the platform stops waiting: logind's `InhibitDelayMaxSec`, or 30 seconds
on macOS.

The machine then closes its link. It admits no queued agent until it fully
wakes, so a dark wake, such as Power Nap's, changes nothing.

## Planned restarts

A daemon that restarts, by `shoal daemon restart` or onto an update, first
tells the other side of its links: a machine tells the hub, and the hub tells
every machine. The hub's own restart counts no machine as gone dark either way.

The hub waits 10 minutes from the drop of a machine's link for it to come
back, which its link opening does, or its proof of its key to a
[refusal](#refused-links) of its version. Until then, the machine counts as
connected for [`escalate_after_minutes`](#spaces-of-other-machines), the
[`machine_unreachable` alert](#unreachable-machines) and the alert about a
[refused machine](#follow-the-hubs-version). One that has not come back
by then, and whose last report said it was [at risk](#at-risk),
[went dark](#takeover-after-going-dark) at the drop. The window is fixed, not
a setting.

`shoal daemon stop` announces nothing, so the hub counts its link's end as it
counts any drop.

## Takeover after going dark

A machine goes dark once it announced its sleep or its shutdown, once its
link dropped while it was [at risk](#at-risk), as when its battery ran out,
once the window of a [planned restart](#planned-restarts) it was at risk for
ended, or once a machine at risk that the hub
[refuses for its version](#refused-links) stopped proving its key for 15
minutes.
Once it has been away for its
[`[machine] takeover_after_minutes`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine),
the hub takes over each of its spaces that has something to do. A space has
something to do when:

- its agent was working at the machine's last report;
- it has a queued agent;
- the machine's shutdown notice named it;
- the hub holds an event or request for it since the machine went dark. The
  hub takes over such a space as the event arrives.

The hub takes over a space whatever its package lacks. It places each space as
a [hand-over](#hand-over) does. A workspace whose branch, as pushed, holds commits
the package lacks continues from the pushed commit, and a checkpoint named
`Takeover package` keeps the package's own commits and files. The machine it chose
continues the space under its ID and queues its agents' restores, the
launch of an agent that had yet to start and its `shoal run` commands. A
workspace whose package carried its preparation prepares there as a new
start. A space without a worktree in a workspace's worktree goes with that
workspace, and only together.

A `spaces_taken_over` alert names where each space went, and how much of the
dark machine's work its package lacks. The events the hub held for them follow
them there. A space that no machine can take waits on the dark machine, and
the hub tries again as each machine reports its capacity.

The machine retires its copies of the spaces taken over once its link opens.
A workspace's copy that changed after its package sends that work to the
machine the space went to, which keeps it as a checkpoint named
`From machine <name>` and tells the space's agent its number. The agent
decides what to take from it; nothing merges on its own. A machine that comes back within its wait, as by waking or booting, keeps
everything where it was.

## Unreachable machines

The hub takes a space over on its own only after the machine
[went dark](#takeover-after-going-dark). A machine that is awake but lost only
the hub keeps working.

Once an `intermittent` machine, or one that went dark, has been unreachable for
30 minutes, counted from the end of any
[planned restart's](#planned-restarts) window, the hub records one
`machine_unreachable` alert
for that drop. The alert names the machine's spaces that had something to do:
an agent working when its link dropped, a queued agent, one its shutdown's
notice named, or an event the hub holds for one since. For each space, it says how far behind the hub's package
is, and gives the `shoal restore` that takes it over.

## Path forwarding

[`[machine.hub] forward`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
lets one address and tunnel serve both the hub and an app's own server, such
as Quay's. That server runs as its own process, on a joined machine, and
uses `shoal-client`.

The hub's listener forwards a request under one of the path prefixes to that
prefix's local address, with its path unchanged. The longest prefix that
covers the request wins. Upgrades, such as a WebSocket's, are forwarded too.

The hub forwards a request only once a joined machine signed it. A
signed request carries these headers:

- `shoal-member` names the member;
- `shoal-time` gives the time it was signed, within five minutes of the hub's
  clock;
- `shoal-nonce` gives a nonce no earlier request used;
- `shoal-signature` gives the member's signature of what
  `shoal_protocol::hub::app_servers::signed` makes of them, the method, and the
  path with its query.

The signature covers no body. The server receives `shoal-member`, which the
hub checked, without the other three headers.

The hub refuses any other request under a prefix with `401`, and it never
reaches the server. A request under no prefix gets `404`.

The hub keeps each nonce it took in its store until requests signed when it
was taken are no longer accepted. So a restart lets no request through twice.
