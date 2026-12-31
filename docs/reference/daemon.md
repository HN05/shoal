# Daemon

Run `shoal status` outside a space to check the daemon. For a missing
workspace or a failed setup, start with [recovery](#recovery). For a slow
command, inspect [slow work](#slow-work).

```sh
shoal daemon install --dry-run   # Preview the service definition
shoal daemon install             # Register and start the service
shoal daemon start               # Start an installed service
```

Use `shoal daemon restart` to keep agents running where possible.
**`shoal daemon stop` stops agents and commands too.** Check
[what survives](#daemon-restarts) before interrupting work.

## The service

The daemon runs as a per-user service:

- macOS uses a launchd LaunchAgent in `~/Library/LaunchAgents`, which needs a
  GUI login session.
- Linux uses a systemd user service.

The service commands target the one registered service. Its state directory
must match theirs. To change the service's state directory, first stop it with
its existing `--state-dir`.

A scoped process runs the service commands and `shoal update` as its space's
`daemon` [permission](modes.md#permitted-actions) allows.

`shoal daemon start` without an installed service offers to run
`shoal daemon install` in an interactive terminal.

### Install the service

Install from a shell whose `PATH` includes your runtime dependencies,
agent tools and hooks. The service saves that path and the executable
path you invoked, preserving symlinks. Use `--executable` to specify
another path. `--dry-run` writes nothing.

Installation creates a missing [global config](config.md) with commented
defaults. It leaves existing settings alone. Check the hints for missing
shell integration, terminal hosts or agents. JSON lists detected tools in
`path_agents`.

On Linux, without lingering, your last logout can stop the daemon and
agents. Installation checks `linger` where `loginctl` works. It never
enables it. Use `loginctl enable-linger` if you want the service to persist.

Installing leaves a compatible daemon running. If the definition changed,
look for `restart_needed` in JSON and run `shoal daemon restart` to apply
the new settings. Installation restarts an incompatible daemon.

### Keep the service definition current

A managed daemon updates an outdated definition at startup while keeping
the executable and `PATH`. It reloads systemd on Linux. On macOS launchd
reads the new plist on the next load. A failed rewrite raises an
`environment_problem` alert with instructions to reinstall the service.

### Run in the foreground

For an isolated daemon, use a private temporary directory. In one shell
run the following and copy the printed path for the second shell.

```sh
state=$(mktemp -d) &&
echo "$state" &&
shoal --state-dir "$state" daemon run
```

In the second shell run `shoal --state-dir /path/you/copied status`.
You can also set `SHOAL_STATE_DIR` for all commands in that shell.
Stop the foreground daemon with Ctrl-C when finished.

## State and logs

The default state directory is `~/.local/state/shoal`. Keep it and the
Unix socket private.

### The log

For diagnostic messages read `daemon.log` in the state directory on
macOS or run `journalctl --user -u shoal.service` on Linux. A foreground
daemon writes to stderr. The daemon drops lines it cannot write.
For space history use [`shoal log`](log.md).

[`[machine.log]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#daemon-log)
sets minimum levels. The defaults are `info` for Shoal and `warn` for
libraries.

### The privileged service

On Linux, a daemon whose machine has Shoal's
[privileged service](../design/privileged.md) logs what the service offers as
it starts. Otherwise the line says why it cannot be used and the daemon goes on
without it.

| The line says | What to do |
| --- | --- |
| Its policy does not name this user | Root adds the user to `/etc/shoal/privileged.toml`. |
| It has another version | Install the same release of both. |
| It cannot use its policy | Run `journalctl -u shoal-privileged.service`, which names the file and the fault. |
| It has too many requests of this user | Another of your processes holds the connections. They free up as it closes them. |
| It gave no answer | Run `systemctl status shoal-privileged.socket shoal-privileged.service`. |

## Daemon status

Outside a space, `shoal status` shows PID, version and unread alerts.
It exits 1 when offline. Status, stop and restart remain available when
ordinary request slots fill. If the daemon cannot look up the current
directory because it is busy, status warns and shows daemon information.

| Symptom | What to check |
| --- | --- |
| Stalled directory | A worktree check ran for 30 seconds or was interrupted. Look for `access_stalled`. Check memory pressure and macOS privacy prompts. The next completed check clears the stall. |
| `cleanup_error` | A step failed outside a workspace or no pass finished for ten minutes. For a single workspace see its [cleanup section](workspaces.md#sections). |
| Unexpected memory limit | `work_memory` shows whether `load` or `memory_limit` sets the limit. Linux also shows `work_memory.slice` while the kernel cap differs. |

### A daemon that is starting

A `starting` response identifies the current step, a stalled directory or
a path waiting at least five seconds. Commands such as `daemon install`
keep waiting while the daemon responds. They give up after ten seconds
without an answer.

### A daemon that does not answer

If a process holds the state directory without answering, commands report
its PID. Check [diagnostics](#the-log) before restarting. An unresponsive
daemon may receive [SIGTERM](#signals) even for a restart.

## Slow work

```sh
shoal daemon slow --since 10m
shoal daemon slow --machine m2 --json
```

Once a gate wait reaches one minute, the daemon logs it. The command
lists these waits first, marked `still waiting`. The time stamp is when
you read the wait. Its `gate_wait` step names the current holder and how
long it has held the gate. A wait stays visible until it ends, even with
a shorter `--since`.

The daemon keeps the latest 1,000 finished units over 100 ms until it exits.
Read them newest first. `--since` filters by end time. Select an online
hub member by number, name or ID. A scoped caller sees work for spaces
it can read and work without a space.

Compare the totals and slowest steps. High `store_queue` means waiting
for the store, high `store_run` means work on its thread. Likewise
`gate_wait` and `gate_hold` distinguish contention from time inside a
gate or claim. Check `subprocess` for external commands and `hub_call`
for remote waits. Execution events measure handling time. Long-lived
requests count individual steps.

## The change log

**Keep dumps private.** They can expose credentials and data from every
space. A space filter selects entries but grants no access. For agents,
[`read_store`](modes.md#permitted-actions) controls all three forms.
The default, `direct`, allows the command. Set `propose` to require
approval or `deny` to refuse it.

```sh
shoal daemon dump                        # Every entry
shoal daemon dump --since 81234          # The entries after sequence number 81234
shoal daemon dump --space 3 --class journal
shoal daemon dump --records              # Every record the store holds now
shoal daemon dump --database copy.db     # Save a consistent SQLite copy
```

The default dump prints JSON lines in sequence order. Use `--class`
with `state`, `journal`, `edit` or `usage`. Use a space number or ID,
or a removed space's ID while its journal remains. A removal has no body.

State history expires after a day once a snapshot covers it. If your
cursor is too old, run `shoal daemon dump --records`. Save the first
line's `sequence` and the remaining records, then pass that sequence to
`--since` to pick up later changes.

`--database FILE` writes a consistent SQLite copy while the local daemon
runs. Choose a new file. Neither this option nor `--records` takes entry
filters.

## Daemon restarts

Stop and restart ask the daemon to drain work over its socket, even
across releases. If it cannot answer, the fallback is [SIGTERM](#signals).

### Exits that keep work running

A restart, installation replacing an incompatible daemon, an
[update](install.md#after-an-update), a crash or a failed start normally
leaves tracked work available to [reattach](#reattach-to-the-next-daemon).
After a restart, check the printed `shoal resume` command for exceptions.

On macOS workers leave the daemon's process group. Linux needs systemd
254 or later and a user bus to give workers separate scopes. Without
those scopes, stopping the service can kill the workers too.

### Stop

`shoal daemon stop` stops agents and commands as `shoal stop --all` does,
agents [without a worktree](workspaces.md#spaces-without-a-worktree) included,
so they stay down until `shoal resume`. Then it stops the daemon and names the
`shoal resume` of the spaces it stopped.

Unlike `shoal stop`, it keeps the agents waiting in the
[agent queue](queue.md) to start in existing workspaces. The next daemon starts
them.

### Signals

SIGTERM and SIGINT trigger [shutdown handling](load.md#system-shutdown).
The daemon log names the signal and the PID and program of its sender,
without arguments.
The daemon stops agents and commands and saves reported agent stops.
Automatic restores wait in the queue. CI jobs can reattach. The service
manager can kill the daemon if it exceeds `ExitTimeOut` on macOS or
`TimeoutStopSec` on Linux.

### Work the daemon runs itself

Stop and restart wait for operations such as workspace preparation,
removal, setup, pushes and merges, as well as cleanup and checkout sync.
They print what remains as it changes (`waited_for` in JSON). If only
requests and background passes remain for five minutes, the command
gives up without cutting them off.

While waiting, the daemon defers new sweeps, syncs, CI jobs and queued
launches. Commands that would start work wait for a restart or fail
during a stop. Interrupting the wait releases the hold.

- `--no-wait` exits 2 and lists blocking work in `blocked_by`. It still
  waits for requests and background passes.
- **`--force` cuts work off immediately.** The next daemon marks interrupted
  lifecycle work failed and resumes recorded preparation from its saved step.

### Reattach to the next daemon

Wrappers keep commands and terminals while reconnecting. Commands'
own `shoal` calls can fail during the outage. Cleanup and removal still
treat disconnected executions as active.

The new daemon verifies identities and scope before restoring tracking,
protection and exit hooks. When they do not match, the wrapper stops the
command as `shoal stop` would. A daemon that cannot check them, such as on
a full disk, leaves the wrapper retrying with its command running. Setup
and merges cannot reattach.

If a command exits during the outage, its wrapper waits up to two minutes
to report the result. Ctrl-C or a timeout leaves the execution for
`shoal stop`.

## Untracked processes

```sh
shoal stop --processes 3   # All untracked processes of space 3
shoal stop --leftovers 3   # Only its detached leftovers
```

Omit the number for the current space or the picker. Neither form includes
child spaces or stops the tracked agent. Untracked processes have no
saved session to resume. A normal `shoal stop` also stops them after
tracked work ends.

### What belongs to a space

A space's untracked processes are those that carry its identity
(`SHOAL_SPACE`), and its leftovers.

A leftover is a process whose parent exited, so that launchd or init adopted
it, or on Linux the subreaper that adopts the daemon's orphans, such as
`systemd --user`. A process that descends from one counts too. Such a process
is the space's leftover when it does one of these:

- works in the worktree or the space's temporary directory;
- runs a program inside the worktree;
- carries the space's identity;
- on Linux, runs in the scope of the space's [work](load.md#work-slice).

Every process a leftover started is a leftover too, wherever it runs. So what
an agent's command left in its scope stays the space's leftover after the agent
exits, until `shoal stop` or the space's removal stops it.

A process whose parent still runs elsewhere, such as a shell the user opened in
the worktree, is no leftover.

These are never untracked processes:

- the processes of tracked executions and of spaces' agents, and those that
  started them;
- terminal session servers, such as zmx, tmux or Zellij;
- the process that asks.

The [runner](run.md#runs-apart-from-their-caller) of a `shoal run` command
that has not ended is no untracked process either, even once the daemon that
started it exits. Only the removal of its space stops it with the space's
processes.

### Find leftovers

The daemon looks for every space's leftovers in each cleanup sweep, from one
listing of the machine's processes. It keeps them in memory until the next
sweep, so the first sweep after a restart finds them again.

`shoal status` shows a workspace's leftover count and the PID and command of
the first ten. `--json` gives `leftover_count`, and a `leftovers` list of the
first ten, each with `pid`, `command`, `directory` and `started_at` in Unix
seconds.

The agent's hook names each new leftover once, up to ten per delivery, as
[delivery hooks](alerts.md#delivery-hooks) describes. Leftovers raise no alert.

### Stop them

Shoal checks each process against its PID and start time before every signal.
It sends SIGTERM, then SIGKILL after a grace period. A stop names the processes
that survive.

## Recovery

Start with `shoal inbox` for failed workspaces and untracked worktrees.
Read `shoal alert list` for startup and reload errors. Follow the command
shown for the specific failure.

| Problem | Example for the affected space |
| --- | --- |
| Surviving processes | `shoal stop 3` after [checking the PIDs](#survivors) |
| Failed setup you have verified and accept | `shoal setup 3 --skip` |
| Interrupted branch rename or creation | `shoal branch rename 3 topic` or `shoal branch create 7 topic` |
| Ownership check failed | Inspect the recorded path before `shoal worktree add --adopt /path/to/worktree` |

### Environment checks

On startup and `shoal config reload`, look for `environment_problem`
alerts. Check the service's `PATH` for Git, the configured terminal host,
write access to `root_dir` and unexpected `core.bare` settings in working
checkouts. Also check duplicate global guidance and forge detection.
A host that cannot be reached retains its previous forge type.

### Startup

Before it accepts requests or runs cleanup, the daemon marks, in one
transaction:

- unfinished simulator cleans interrupted;
- transient lifecycle operations failed;
- disconnected executions unknown, until their wrappers reattach.

It releases what the daemon that ran before it had claimed, such as a
space's items while a poll read its forge.

It then audits the worktrees. The audit deletes no files and releases no
leases.

A workspace the audit failed, such as one on a volume that mounted late or
whose file access stalled, becomes ready again once a cleanup sweep verifies
its ownership. Other failures, such as a failed setup, wait for you.

### Repair

`shoal worktree add --adopt` and `shoal setup --skip` request a repair. Repair restores
verified worktrees to ready and clears executions proven stopped. It keeps
work and leases.

A moved worktree must return to its recorded path. The next cleanup sweep or
`shoal rm` forgets a deleted directory, and keeps the branch.

A `shoal-workspace` marker in the worktree's Git admin directory proves
ownership, so ownership survives reboots, device renumbering and restores.
When the marker does not verify ownership, check the worktree at the recorded
path yourself and [adopt it](workspaces.md#adopting-a-worktree) again.

### Process tracking

An execution records its wrapper's and child's identities and a process group.
Descendants inherit `SHOAL_EXECUTION_ID`. Recovery finds survivors by that
marker and by live ancestry.

On macOS, the kernel's record of each process's parent ties a command's
descendants to it after it exits. A descendant whose readable environment lacks
the marker, such as a demo it started, is the exception. A descendant whose
environment is hidden and that launchd adopted stays the command's when the
daemon's process sampling saw it, or its exited parent, while the command's
processes lived.

Shoal rechecks identities before it signals, and never kills an unverified
candidate. A stop gives the command's whole process group one shared grace
period before it forces termination, even when the group's leader exits
first.

When an agent, or a command other than setup, exits, Shoal also stops its
verified processes outside its process group, such as background shell
commands. Run a process that should keep running as a [demo](demos.md) or from
a hook.

Detection is cooperative. Hidden environments, cleared markers and old records
can leave it uncertain.

### Survivors

A reported command exit keeps an unknown execution, and keeps setup from
becoming ready, while one of these remains:

- a survivor of the child or its process group;
- a live process whose environment Shoal cannot read and that works inside the
  workspace.

Exiting processes do not count. Shoal reads a process that is still
publishing its environment after exec again for up to two seconds. A settled
empty environment is readable and identifies no execution.

macOS hides the environments of its own binaries, such as shells. Such a
process counts as its nearest ancestor with a readable environment does. When
launchd adopted it after its parent exited, it counts as unreadable unless it
exits or shows its own environment within another two seconds.

A failed setup verification keeps the workspace. It reports the command's exit
status, the blocking PIDs or the inspection error, and the recovery commands.
It, and a blocked restore, name the `kill` command that ends the processes
Shoal cannot verify and does not stop itself.

`shoal stop` names unreadable PIDs without showing their arguments or
environments. It asks you to confirm that an execution without a launch record
ended. Visible live processes still block.
