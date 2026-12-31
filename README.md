# Shoal

Shoal runs coding agents side by side. Give each agent a Git worktree and
branch, follow its progress from one inbox and review its changes before
cleanup. Shoal coordinates shared resources such as ports and simulators.

## Install

Install your coding tool (such as Claude Code or Codex) and the
[runtime dependencies](#runtime-dependencies) before starting the daemon.
Skip zmx if you use [another terminal host](docs/reference/terminals.md).
**Upgrading zmx from 0.8?** [Stop agents in its sessions](docs/reference/agents.md#upgrade-zmx)
first or Shoal loses them.

```sh
brew install hn05/tap/shoal
brew install neurosnap/tap/zmx
shoal daemon install
```

`shoal daemon install` starts a per-user service, creates the global config
if missing and keeps the [Shoal skill](docs/reference/install.md#agent-skill)
current in each tool.

For directory navigation and tab completion, add this line to your `.zshrc`
or `.bashrc` and run it in your current shell.

```sh
source <(shoal shell init)
```

### Prebuilt binaries

Instead of Homebrew, you can download a macOS or Linux binary from a
[release](https://github.com/HN05/shoal/releases).

- `shoal-vX.Y.Z-<os>-<arch>` is the bare binary. Save it as `shoal` on your
  `PATH`, and make it executable with `chmod +x shoal`.
- On macOS, the archive ending in `-app.tar.gz` holds the same binary in
  `Shoal.app`. Put a link to `Shoal.app/Contents/MacOS/shoal` on your `PATH`.

Both are signed with Shoal's own certificate but not notarized. On macOS,
clear the quarantine with `xattr -dr com.apple.quarantine shoal`, or with
`Shoal.app`. macOS keeps the bare binary's privacy grants only while it stays
at the same path.

Install the [runtime dependencies](#runtime-dependencies) before you run
`shoal daemon install`.

### External volumes on macOS

When workspaces or `root_dir` are on an external volume, Shoal needs access to
it. Allow access to removable volumes when macOS asks, or grant Shoal Full Disk
Access or Removable Volumes under System Settings > Privacy & Security. Then
run `shoal daemon restart`. The grant survives upgrades. It covers the agents
Shoal starts and the commands they run.

### Runtime dependencies

Put these tools on `PATH` before you run `shoal daemon install`, which
captures `PATH` for the daemon. Prebuilt binaries need no Rust.

| Tool | Needed for |
| --- | --- |
| Git 2.43+ (`git`) | Repository and branch operations |
| [zmx](https://github.com/neurosnap/zmx) 1.0.1+, unless `terminal.default_host` names another host | Agent sessions that keep running after you detach |
| [fzf](https://github.com/junegunn/fzf) 0.63+ | Interactive menus and pickers |

For private repositories, configure a [forge token](crates/shoal-cli/src/cli/commands/configuration/reference.md#forges).
[Simulators and containers](docs/reference/resources.md) need Xcode with a
simulator runtime or Docker or Podman with Compose, respectively.

The daemon runs as a launchd service on macOS, or a systemd user service on
Linux. Without either, [run the daemon in the foreground](docs/reference/daemon.md#run-in-the-foreground).

## First steps

Register a repository once by path or clone URL. Replace the path, agent
and task below with yours.

```sh
shoal repo add /path/to/project --name my-project
```

By default, setup copies ignored files such as `.env`.
Set `copy_ignored = false` under `[setup]` before starting if you want to
exclude them. Review the repository's [setup and hooks](docs/reference/setup.md)
before running unfamiliar code.

Shoal relies on agents to respect their scope. It does not sandbox the
filesystem. Claude Code and Codex use their own approval and sandbox
settings. Shoal enables network access in Codex's sandbox to reach the daemon.

Start an agent in a new worktree under `~/shoal/my-project/`. The new
branch starts from the repository's default branch.

```sh
shoal start my-project --branch fix-login --agent claude --prompt "Fix the login error"
```

### Follow the work

Use the number from `shoal list` in place of `3`. Where a command accepts
several kinds of item, `s3` means space 3.

```sh
shoal list                       # Find the workspace
shoal queue                      # See why a launch is waiting
shoal attach 3                   # Press Ctrl-\ to detach from zmx
shoal send s3 "Please add a regression test"
shoal inbox                      # Questions, approvals and work ready for review
shoal view s3                    # Find the branch, path and linked PRs
shoal diff s3                    # Inspect changes
```

An agent runs `shoal ready` when it needs your input. Check the requested
action before granting an [approval](docs/reference/approvals.md).
For forge writes, set up an [agent account](docs/reference/agents.md#agent-accounts).
Reusing your token makes the agent act as you.

### Stop and resume

Use `shoal interrupt 3` to cancel just the current turn. `shoal stop 3`
stops agents and commands in the space and below it. Manually stopped
agents stay down until you run `shoal resume 3`. For unexpected stops,
check `shoal alert list` and see [overload protection and automatic
restore](docs/reference/load.md) or [daemon recovery](docs/reference/daemon.md#recovery).

### Clean up

After review and merge, the agent can mark its work finished with
`shoal done`. Run `shoal view s3/cleanup` to see what keeps a space around.
[Automatic cleanup](docs/reference/removal.md#automatic-cleanup) can also
remove idle workspaces.

`shoal rm 3` removes the space **and its children**. It asks before
deleting unsaved work and normally keeps branches with unique commits.
Use `shoal restore` to pick a removed space or `shoal restore 3 --checkpoint`
to roll back an existing workspace. [Checkpoints](docs/reference/removal.md#checkpoints)
expire, exclude ignored files and cannot capture every change.
**Disposable spaces lose even unpushed work without a prompt or restore record.**

## Configure a repository

Commit `.shoal.toml` or `.shoal/config.toml` to share settings with the team.
For example, give the web port a preferred number and variable name.

```toml
[ports.web]
port = 3000
env = "PORT"
```

Check the file from the worktree with `shoal config check .shoal.toml`.
Use `shoal config show 3` to see which settings apply in workspace 3.
The [configuration guide](docs/reference/config.md) covers private settings,
shared settings and setup with an agent.

## More workflows

- [Start an agent](docs/reference/agents.md) on an issue or use a
  [space without a worktree](docs/reference/workspaces.md#spaces-without-a-worktree).
- [Review changes](docs/reference/reviews.md), [follow a PR](docs/reference/issues.md),
  [inspect CI](docs/reference/ci.md) or [merge locally](docs/reference/branches.md).
- [Share resources](docs/reference/resources.md). Use the port or simulator
  UDID that `shoal acquire` returns and release it when finished.
- [Connect machines](docs/reference/network.md#pair-and-join) and
  [move work](docs/reference/move.md) between them.
- [Script Shoal](docs/reference/apps.md) or [set up triggers](docs/reference/triggers.md).

## Update

```sh
brew update
brew upgrade hn05/tap/shoal
```

Downloaded binaries and `Shoal.app` check hourly for updates unless you set
`auto_update = false` under `[machine]`. Run `shoal update` to check now.
The daemon applies upgrades when idle. Use `shoal daemon restart` to apply
one immediately.
Running agents and commands reattach to the new daemon. Reload
`source <(shoal shell init)` in open terminals. See
[installation](docs/reference/install.md).

## Development

[The design docs](docs/design/) explain decisions, the
[command reference](docs/reference/) behavior, and the
[configuration reference](crates/shoal-cli/src/cli/commands/configuration/reference.md)
every option. Create releases through **Actions → release**
([setup](docs/releases.md)).

Building needs Rust at least as new as `package.rust-version` in
[Cargo.toml](Cargo.toml), and the [runtime dependencies](#runtime-dependencies).
The tests run with [cargo-nextest](https://nexte.st). Integration tests also
use Bash, Zsh and Python 3.

Debug builds leave the user's state directory, config directory and
user-level files, such as installed skills, to the installed Shoal. Run them
with a temporary `--state-dir`. To change the config, also use a temporary
`HOME`, with `XDG_CONFIG_HOME` inside it if that is set. Tests in a temporary
`HOME` set `SHOAL_DEV_USER_FILES=1` to change user-level files.

[.shoal.toml](.shoal.toml) defines the build, format, lint and test commands,
which `shoal run` lists.

```sh
shoal run build
shoal run test
shoal run doctest
shoal run lint
shoal run fmt -- --check
```
