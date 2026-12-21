# Network

This file says what the `network` commands do and how the machines of a
network work together. [Hub](../design/hub.md) gives the reasons.

## Inspect one machine

```sh
shoal queue --machine m2
shoal leases --machine m2
shoal log --machine m2
shoal alert list --machine m2
```

Use the number, name or ID from `shoal network ls`. Give `--machine` alone
for this machine. These commands work from a chat without a repository.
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

   ```sh
   shoal network join 'https://desk.example.ts.net/pair#code=<secret>&key=<fingerprint>'
   ```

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

The hub and every member hold a key pair of their own, which pairing
exchanges. Each link opens with both sides signing what the other sent. That
includes a key exchange, whose keys then encrypt and authenticate every frame.
A joiner proves its pairing code without sending it. So nothing between the
two sides, a proxy included, can pose as either side or use a code it saw. Nor
can it read, change, add or replay a frame.

## Install Shoal from the hub

`network pair` also prints a line to run on a computer without Shoal:

```sh
curl -fsSL <hub url>/install | sh -s -- '<code>'
```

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

```sh
shoal network ls --devices             # The clients that reach Shoal through a gateway, with their devices
shoal network revoke <machine>         # By the number or name network ls shows
shoal network revoke <device or client>   # By a device's ID, or a client's origin or app ID
shoal network revoke --devices --all   # Every device
shoal network rename <machine> <name>  # Selected as revoke selects it
shoal network leave
```

The hub gives each machine an ID and a number at pairing. The
number is the smallest one free, as a space's is. `shoal network ls` lists them
with their number, name, Shoal version, stage in the hub's
[rollout](#update-the-hub) and when each was last seen. For
each machine, it shows its [availability](#availability). For a connected
machine, it also shows what it last reported for [placement](#placement),
with the agents it can launch, `capacity` in `--json`, and its speed at each
repository, `speeds` in `--json`. Anyone lists the members.

A connected machine that has not reported its capacity takes no placed work,
and `network ls` shows it as `undescribed`, without `capacity` in `--json`. When
a machine cannot measure its capacity, or cannot build or send its report,
it tells the hub why apart from that report. `network ls` shows the reason, such
as `could not report its spaces: approval request s8/ap1 has an invalid
record`, until a report with its capacity gets through. `--json` gives it as
`unreported`: what `failed`, `measure` or `report`, and the `error`.

`shoal network revoke` revokes a machine by the number or name `network ls`
shows, or by the ID `--json` gives. It also revokes a device or a client, as
[Devices](#devices) says. Without a name, it picks among the machines on a
terminal.
`shoal network rename <machine> <name>` renames a machine, selected
the same way: the hub's own machine or a joined one. It runs on the hub or any joined machine. A name is at most
40 characters, takes a shape a join takes, and is neither a member's ID nor
another member's name. `network ls` and every selector take the new name at
once. A joined machine learns it at once while connected, and otherwise when it
next connects.

A setting whose `on` names the renamed machine by its old name no longer
resolves, and one that names it by ID still does. `network rename` leaves config
as it is. It lists the settings the hub saw other machines fetch from the
renamed one, with the machine that asked, so you can update their `on`.
`shoal network leave` revokes this machine's own credential. When it cannot
reach the hub, it names what to revoke on the hub instead.

A revoked or departed member keeps its number for seven days, and `network ls`
lists it as revoked until then. The hub gives the number to a new member only
after that, so a number you saw lately never names another machine.

Every option that names a machine takes its number, as well as its
name or ID, such as `--machine 2`. A selector made only of digits is always a
number. `--machine` without a value names this machine, on a machine in no
network too. Since the flag may then take the next word as its value, write it
last or before another flag. Lists name each machine by its number and name. `shoal status` on a
joined machine shows its own.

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

The hub rolls each new release out to the network. A rollout starts from
`shoal update` on the hub or on any machine joined to it, from the hub's
hourly [automatic update](install.md#automatic-updates), or once
`brew upgrade hn05/tap/shoal` replaced the binary of a hub that Homebrew
installed. A joined machine never starts one. `--version` names the hub's
release, older or newer, with the checks
[`shoal update`](install.md#update-a-downloaded-binary) makes. The
[`daemon` permission](modes.md#permitted-actions) governs `shoal update`.

`shoal update` returns once the hub recorded the rollout. It prints the
release and each machine's stage, which `--json` gives as `rollout`. A
request for the release the hub runs ends a stage under way, and one for
another release replaces its target and stages again.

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

Once the stage ends, the hub installs the release it staged, and its managed
daemon restarts on it once idle, with agents running through the restart;
`shoal update` says when a foreground daemon needs a restart. Just before it
restarts, the hub tells each connected machine that staged the release to
switch. That machine installs its copy and restarts on it once idle too, so
the machines come back together. A machine whose work in progress holds its
restart stays off the hub only until that work ends, and the 10-minute alert
names the work. No machine counts as gone dark, and none is taken over, for
the switch's restarts.

A machine that missed the switch follows the hub's version once the hub
refuses it, as [Follow the hub's version](#follow-the-hubs-version) says.

After the switch, `shoal network ls` shows `runs it` for each machine that
came back on the release. The rollout ends once every machine that follows
does, or after 30 minutes, when the hub's alert about a machine it still
refuses takes over.

A machine the hub refuses for running another release cannot reach the hub.
There, `shoal update` installs the hub's release, as following it does, or
the one `--version` names, and says when the hub still refuses that one.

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

A command for a space another machine of the network owns works from any of
them.
The daemon that receives it forwards it through the hub to the space's
machine. That machine decides it as it decides its own callers' requests.
This covers every command that reads or changes a space's state. It also
covers following an agent's session and reading an attached file, whose bytes
come back as that machine reads them.

Your terminal's commands go as yours. A space's processes'
commands go with that space's scope and permissions, which its machine vouches
for. An agent can act on the spaces below its own on every machine. When a
permission sets an action to `propose`, the agent's machine asks its
coordinator or the user for [approval](approvals.md). Once approved, the
agent repeats the command. For example, a coordinator with
`user_holds = "propose"` can retry `shoal rm` to remove a child the user
holds on another machine.

An attached file stays on the machine that keeps its copy. On any other
machine, a record of it in `shoal files`, an alert or a thread names that
machine where it would give the copy's path.

The link carries such answers as byte streams beside its other traffic. Each
stream is held to what its reader has taken, so a reader that falls behind
holds up nothing else.

A machine that received a request but did not answer it in time fails the
command. The error says the request may go on there, which the
space's status line and log show.

A command that needs the machine it runs on is refused for a space elsewhere,
naming its machine. Such commands acquire and release leases, start a demo,
send a message or post with attached files, which the other machine cannot
read, or run an agent's hooks. `shoal files add` instead sends the files to
the space's machine.
`resume` with `--focus` or `--execution` is refused the same way.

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

`shoal restore <id>` [reopens a removed workspace or chat](removal.md#restore-a-removed-space)
on the machine that keeps its record. That machine runs workspace setup and
the post-setup hook, then resumes the saved agents unless you pass
`--no-resume`. With `--focus`, Shoal starts one agent there at once and
attaches your terminal here. If several stopped agents are available, you
pick one here. If none stopped, you can pick from the saved sessions.
The report names the machine.

To open the space here instead, use `shoal move <id> -o FILE` followed by
`shoal restore --from FILE` while the other machine is online.

## Start on another machine

`shoal start --machine <number, name or ID>` starts a workspace or a chat on another
joined machine. The space goes below the space `--parent` names, else below
the caller's own, as
[a start on this machine](../design/spaces.md#where-a-new-space-goes) does. A
`--machine` without a value, or one that names your own machine, starts the
space on it, as a start the hub never [places](#placement) elsewhere.

Your machine's daemon forwards the start through the hub. That machine's
daemon starts it as its own `shoal start` does, so the space's queue, limits,
cleanup, ports and leases are that machine's. Its queue starts the agent in
the background there, with that machine's agent tools and modes. `--mode`
names one of that machine's modes, which decides whether the start makes a
workspace or a chat. A terminal's picker lists those modes.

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
with the setting unset, one whose agent waits for your input. So a plan chat,
or an orchestrate chat on no task, opens in your terminal on another machine,
as it opens focused here. An agent that runs in
an app there, such as Happy, has no session to attach to, so the start
returns as a background start does.

`--fork` first carries the forked session's files there. That machine's agent
tool looks for them under the repository's settings, so its agent starts from
them. `--copy` and `--checkpoint` carry the copied files there, except ignored
ones, as a bundle of the copied HEAD and of a commit that keeps them. The
copy's new branch there starts at that HEAD, with the files unsaved.

`--in` names a workspace of your machine, so it does not combine with
`--machine`.

## Placement

A start without `--machine` goes where the hub's
[`[machine.hub] placement`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
policy puts it. The start then continues there as a start with `--machine`
and the same options does. That includes a start without `--here` whose
agent would run in your terminal, or in a place beside it. It waits in that
machine's queue unless it would skip the queue on your machine, as a start
that opens focused does. One that skips it starts on
that machine at once, and your terminal attaches to it, as `--here` with
`--machine` does. One that queues reports its machine and queue position and
returns, as a background start does; `shoal attach` reaches its agent once
it starts.

A start stays on your machine when it needs your machine:

- it takes `--in` or `--path`, or sets up a repository;
- it reopens a workspace of yours on its branch or issue;
- it needs a repository your machine lacks, or one without an origin; a
  start whose mode needs none is placed in such a repository's checkout;
- its agent runs its own way, outside Shoal's terminal hosts, which your
  terminal cannot attach to on another machine;
- it runs its agent with `--here`, in your terminal or a space's process.

A fork, and a copy of a checkpoint, may go to another machine, which
receives the session or files it starts from; `balanced` ranks your machine
first for it. A `--copy` of a workspace goes to that workspace's machine.
One of a workspace that still waits in the hub's pool waits there too, until
a machine claims that workspace, and then starts there.

`--add-blocker` keeps no start on your machine. A heavy start it holds waits
in the hub's pool, and each machine judges its blockers: a space by the
hub's directory, an issue, PR or CI run by its own forge reads. No machine
claims the start until they clear there.

The hub places a start from what each connected machine last reported with
its spaces, which `network ls --json` shows as `capacity`:

- the origins of its repositories, each with the agents it can launch
  there, its `default_agent` and its `modes`, each with its `label`, `weight`
  and `worktree`, and the same outside a repository;
- for each repository with any, its `demand`: how long its heavy agents ran
  and its CI jobs and commands took over the last week, in `busy_seconds`,
  and its heavy agents waiting in the queue, in `heavy_waiting`;
- for each repository whose machine can tell it, its `seed_delay`: the
  seconds until its [seed](setup.md#seed-builds) holds the default branch's
  tip, 0 for a current seed, the rest of a running seed build, or a whole
  seed build for a seed behind;
- its `max_heavy_agents`, the heavy agents its admission would start now,
  and whether it would start a light one; it reports neither while its
  memory does not read [healthy](queue.md#memory-admission), so placement
  sends work elsewhere;
- `memory_left`, the memory admission leaves new work below the warning
  threshold once memory outside Shoal and the running work's bookings took
  theirs, as [What holds the memory](queue.md#what-holds-the-memory) counts
  it;
- the heavy agents waiting in its queue;
- whether its user [walked away](machine.md#walking-away) while its
  `keep_awake` admits nothing new then, or
  [paused it](machine.md#pausing-a-machine);
- whether it is [at risk](#at-risk).

Each machine also reports, per repository, the median duration of each CI
job, `shoal run` command and seed build it ran whole over the last 7 days.
The hub compares two machines on the runs both made, and `network ls --json`
shows each machine's `speeds`, by repository origin: its speed in percent of
the machines it shares runs with, where 200 takes half their time. A machine
that shares no run with another has no speed for that repository.

`network ls --json` also shows, as `exclusive`, the repositories each machine
alone serves, which no other connected machine that is not
[at risk](#at-risk) has, with their summed demand.

A heavy start that needs no particular machine waits at the hub, in its
[pool](#the-pool), until a machine claims it, even while some machine has
room. Any other start goes to its machine at once, and waits in its queue
there while that machine is full. Placement never moves a space once a
machine prepared it.

`balanced` places a start by its lifetime, its weight and what it requires. A
start with `--disposable` is disposable, and any other is lasting. It ranks
the machines by these rules, each ordering only the machines the rules before
it rank equal:

1. The machine has the start's repository and mode, can launch its agent
   there and has reported since its link opened, and its user has neither
   walked away nor paused it. Each machine resolves the start's mode as a
   start there would: the one it names, else the one its issue's or PR's
   labels select, else `worker`, so the start's weight can differ between
   machines. On a terminal that picks, `shoal start` without `--mode` asks
   for the mode first, among those the fitting machines offer, so the start
   is placed by the mode it runs in. Where the labels select several modes
   and nothing picks among them, placement takes the start as heavy there.
   A heavy start never goes to a machine with `max_heavy_agents = 0`.

   Lasting work goes to a machine with room that is not
   [at risk](#at-risk), `always_on` or `intermittent` alike, and disposable
   work to any machine with room. Without one, the start stays on your
   machine.
2. A start of another repository avoids a machine where heavy work of a
   repository it alone serves waits, while another machine fits.
3. Disposable work goes to an `intermittent` machine first, leaving the room
   of `always_on` machines to lasting work. Lasting work ranks every machine
   alike here.
4. Your own machine comes first for a start that uses something only it
   has: a workspace it copies, a session it forks, a `--base` or a
   worktree it reads. Any other start skips this rule.
5. A light start goes first to a machine with `max_heavy_agents = 0`, then
   to one where no heavy work waits, with the most spare memory, then to the
   one where the least heavy work waits.
6. A start of another repository ranks a machine later the more the
   repositories it alone serves kept it busy over the last week, by steps of
   10%. Below 10%, it ranks as usual.
7. A heavy start goes to a machine that would start it now: one whose
   admission would start more heavy agents than wait there.
8. A CI job, or a start that makes a new worktree without copying one, goes
   to the machine whose seed holds its default branch's tip soonest, in
   steps of a minute. A machine that cannot tell its `seed_delay` ranks
   last.
9. A heavy start goes to the machine fastest at its repository, and a light
   start, among machines with as much room, to the slowest, in steps of a
   factor of 1.25 from the average. A machine without a speed, or less than
   1.25 times faster or slower than average, ranks as an average one.
10. A heavy start goes to the machine with the most spare memory, then to
    the one where the least heavy work waits.

`shoal start` names the machine with the policy's reason before it reports
the start or attaches your terminal. Under `balanced`, the reason is the first rule that put it
ahead. It also names each connected machine it skipped: for lacking the
repository, for an agent it cannot launch there, for having not reported yet,
for a user who walked away or paused it, or, for a heavy start, for running
no heavy agents. `--json` gives these as `placement`, in a chat's start and
as a last document after a workspace's. A start that waits in the pool names
only the machines it skipped.

A start stays on your machine, with a warning, when the hub cannot be asked.
So does a start that never reached the chosen machine, such as one that went
offline since its last report.

### The pool

A heavy start without `--now` or `--focus` waits at the hub, unplaced,
whatever room the machines have, and so does one that only one machine can
run. A start counts as heavy when it is heavy on every connected machine
that can run it. The hub keeps
the start, with its space's number, name, parent, issue and priority, as its
only record: no machine records the space until one claims it. `shoal start`
reports that it waits, with the space's number, and returns, as a queued
background start does. `--json` gives the space and its `placement`.

`shoal list` shows `pool` as the machine of a pooled space. The hub
answers its status line and `shoal progress --space` from its record.
Use `shoal set` to [edit its blockers](progress.md#edit-space-blockers)
together with its name and priority. The hub also handles `stop`, `resume`
and `rm`. These commands need a connection to the hub. Other commands
require a machine to claim the start first.

`shoal stop` keeps the start in the pool, where no machine claims it, until
`shoal resume` offers it to the machines again.
A pooled space works its issue: another start of the issue is refused as for
any space that works it, and an `unowned_issue` trigger leaves it alone.

A start stays out of the pool, and goes where placement puts it, when it
copies a workspace or forks a session, when its base only your machine has,
as for unpushed commits, or when your machine cannot settle it, as for a
mode, agent or git profile only other machines define. Under `placement = "local"`, no start waits in the
pool. When the hub cannot be reached, it starts on your machine, as without
a hub. When the hub may have kept it but did not answer, the start fails,
naming the space `shoal list` shows should the hub have kept it.

The pool survives a restart of the hub. Each machine's queue ranks the
pooled starts it can run, those whose repository it has registered and
whose mode and agent it can launch, beside its own entries, as
[Order](queue.md#queue-order) says. It reads them again every few seconds,
and at once when the hub's pool changes.

When a machine's admission picks a pooled start, the machine holds a slot
for it and bids for it at the hub, with the room it has. The hub collects
the bids for a start over about two seconds and grants it to the bidder
`balanced` ranks first. It grants at once a bidder that is the only joined
machine able to run the start, or the one `balanced` ranks first among all
connected machines. Every other bid loses, and its machine frees the slot.

A start that makes a new worktree, and a CI job, wait longer while a machine
with room and a seed a minute or more warmer than every bidder's has yet to
bid: until the shortest `seed_delay` among the bidders has passed. The
bidders keep their slots and bid again every few seconds meanwhile.

The winning machine records the space under its number, creates the
worktree, runs setup and starts the agent in the slot it held, without
waiting in its queue again. It assigns the issue as any start does. Lists,
commands and `shoal attach` then reach the space on that machine. A machine
that crashes while it bids asks the hub how its bid stands once it restarts,
and one that crashes while it records a won start records it then.

From then on the start is that machine's, as a local start is, and the pool
never takes it back.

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
and chats on the hub, so their work outlives the machine going away. A package
is what [`shoal move --keep -o`](move.md) writes: a new checkpoint of a
workspace with a bundle of its commits, its agents' session files and its
records. The hub's package keeps the space's own ID, and the machine builds it
without stopping its agents.

The machine looks at a space when its agent's turn ends, and at every space
every 10 minutes. It sends a space whose HEAD, branch, files, agents' session
files or records changed since its last package. Records include its links,
threads and queued work. It sends each space at most once every 5 minutes. A
space that did not change sends nothing. A space that just started waits until
the hub lists it under the machine, which takes a few seconds, and then sends
at once. After a send that failed, as when the hub refused it, the machine
tries again 5 minutes later, at risk or not.

While an `intermittent` machine is [at risk](#at-risk), it also looks at every
space every minute and as it becomes at risk, and sends a space that changed at
once. An announced sleep or shutdown sends its own packages. An `always_on`
machine sends packages only as it announces one. The hub deletes them once it
reports that it is not at risk, unless it went dark. A package of a space a
[hand-over](#hand-over) sent stays, as do its later ones.

Each time its link opens, after any change of its availability and before it
announces a sleep or a shutdown, the machine asks the hub which of the spaces
it lists under this machine lack a package, and sends those again.

The hub keeps one package per space in its state directory. It replaces a
package only once the new one has arrived whole, and refuses one its machine
built before the one it keeps. It deletes the package once the space ends on
its machine, as by removal or a move, or once the machine is revoked.

While the disk of its state directory has less free space than
[`[machine.overload.warning] disk_free_gib`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#overload),
the hub refuses new packages and records a `hub_package_refused` alert.

The hub's own machine sends no packages.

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
leaves the spaces below, whose parent now runs on the other machine.

A copy that changed after the hub's package also raises a `space_diverged`
alert, naming what opens that work. For a workspace, that is
`shoal start --copy <id> --checkpoint <number>` with the checkpoint its
removal kept. For a chat, it is its agents' sessions.

A copy the machine cannot remove raises a `space_conflict` alert, naming the
error and `shoal rm <id>`. The hub asks the machine again the next time it
connects.

## Hand-over

Under [`keep_awake = "handover"`](machine.md#handing-work-over), a joined
machine hands the spaces with something to do over to other machines once its
user walks away. So does a [pause](machine.md#pausing-a-machine). A machine in
no network keeps its spaces. So does the hub's own machine, unless it is paused.

The stop saves the agents first. The machine then sends the hub the final
package of each chat it hands over, and of each such workspace except one a
CI job runs in, all at once. A package carries the
launch that waits in the queue to start the space's agent, which the machine
that continues the space queues again once the space is prepared there.
The launch still waits for its blocking spaces, issues, PRs and CI runs.
A launch waiting for a queue entry without a space ID stays on its machine.
The space keeps the blockers on its progress and on individual plan steps.

A workspace whose preparation has yet to finish goes with its launch. Its
package carries the branch and base the preparation starts from, not its
files, and the machine that continues it prepares it as a new start. A
workspace stays here while its preparation starts from what only this machine
has: another space's branch, a copy, a checkpoint, a local branch, a base
other than the default branch or a remote's branch, or a Git profile.

A package also carries each `shoal run` command of the space that waits or
runs apart from its caller, as
[`shoal run`](run.md#runs-apart-from-their-caller) describes.

For each package that arrives whole, the hub chooses a machine among the other
connected machines, by its
[`[machine.hub] placement`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hub)
policy. The hub's own machine stands in for the caller's. The hub chooses from
the space's repository, its agent's tool, its mode and whether the workspace
is disposable.

When no connected machine can launch the space's agent, the hub keeps the
package and the space goes to the hub. The hub places it again as each machine
reports its capacity, and continues it on the first machine it chooses. When
this machine's link opens first, the space stays here instead, and a
`handover_failed` alert names `shoal resume <id>`.

The machine reads that choice and tells the hub it leaves the space there. The chosen machine then imports the package under the space's
ID, as `shoal restore` of a kept package does. It queues the agents' restores,
which continue their sessions. A space that leaves ends what its readers here
read, and a reader that leaves reads nothing there.

A `handed_over` alert names the machine each space went to, or the hub. For a space that stays, it says why: its
package did not reach the hub in time, or the hub cannot be reached. A
space whose leaving the hub did not acknowledge in time may have gone, and the
alert says so. It keeps no restore here either.

A space that went keeps no restore here. Once the user is back, or this
machine's link opens again, it [retires its copy](#retire-a-copy).

When the chosen machine fails to continue a space, the space stays here too.
The hub raises a `handover_failed` alert naming `shoal resume <id>` here and
`shoal restore <id>`, which takes the space over from the hub's package.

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
start. A chat in a
workspace's worktree goes with that workspace, and only together.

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
