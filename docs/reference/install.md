# Installation

This file says how to install and update Shoal, its shell integration and its
skill.

## Homebrew

The [HN05 tap](https://github.com/HN05/homebrew-tap) installs prebuilt releases
on macOS and Linux, for arm64 and x86_64. A Homebrew installation needs the
same [runtime dependencies](../../README.md#runtime-dependencies) as a
downloaded binary.

```sh
brew tap hn05/tap
brew install hn05/tap/shoal
shoal daemon install
```

Upgrade it with Homebrew:

```sh
brew update && brew upgrade hn05/tap/shoal
```

## Update a downloaded binary

```sh
shoal update                  # The latest release, when it is newer
shoal update --version 0.21.0 # Exactly that release, older or newer
```

`shoal update` installs a GitHub release's binary for this platform. It checks
the download against the release's `SHA256SUMS` and the version the binary
reports. It then replaces the executable file that `shoal` resolves to. On
macOS, when that file sits in a `Shoal.app` bundle, it replaces the bundle
from the release's archive ending in `-app`. It refuses a Homebrew
installation, which Homebrew updates.

## Automatic updates

A downloaded Shoal updates itself. Its managed daemon looks for the latest
release when it starts and every hour after. It installs a newer one as
`shoal update` does, then [restarts on it](#after-an-update). The daemon's log
(`shoal log`) records each update. A failed check, download or install raises
one alert per release.

A machine joined to a hub installs the hub's release instead, and never the
latest on its own. See [following the hub's version](hub.md#follow-the-hubs-version).

[`[machine] auto_update = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
keeps the installed release until `shoal update`. Homebrew installations,
development builds and foreground daemons never install the latest release on
their own.

## After an update

A managed daemon notices the new binary and restarts on it once no daemon
operation, setup or merge runs. Until then, commands of the new release wait
for it, up to ten minutes. `shoal daemon restart` applies the update at once,
after the [work the daemon runs itself](daemon.md#work-the-daemon-runs-itself).
When that work keeps the daemon on the old binary for ten minutes, an alert
names it.

A daemon that does not restart on its own, such as a foreground one, tells the
user once a command of the new release reaches it. The alert names the command
that brings it to the update. The new release's commands fail at once until
then, instead of waiting.

Tracked agents and commands keep running while the daemon restarts, and
reattach to the next one. Followed event and alert streams and item waits
reconnect too, and continue in the new release when its protocol differs.

The state directory and installed skills live outside the package and survive
an update. The daemon that restarts on the new release
[updates the installed skills](#skill-updates). Open terminals need the
[shell integration](#shell-integration) loaded again.

A daemon refuses a state database that a release before v0.21.0 wrote, and
changes nothing in it. To upgrade from such a release, start v0.21.0 once
first.

## Shell integration

Add this line to `.bashrc` or `.zshrc`, and run it in each open terminal:

```sh
source <(shoal shell init)
```

Bash without process substitution takes `eval "$(shoal shell init)"` instead.
The integration defines a `shoal` shell function that does
[navigation](#navigation) and loads [tab completion](#tab-completion). Run the
line again in open terminals after an upgrade.

## Navigation

```sh
shoal cd      # Pick a space, even inside one
shoal cd 3    # Enter space 3
shoal cd -    # Enter the previous space
```

With the shell function, `shoal cd` and `shoal start` move the shell into the
workspace. A command that removes the current workspace moves the shell out
of it.

Cleanup can remove the shell's directory while a command runs. The shell then
moves to the nearest directory above that still exists, after the command or
at the next prompt, and keeps the command's exit status.

Without the shell function, a command prints the destination and leaves the
shell where it is. On a terminal, it also says how to load the integration.
`--json` prints the path and moves the shell the same way.

A scoped process's shell, such as an agent's, never moves. `shoal shell init`
prints nothing there, so the shell runs `shoal` without the function.

After a move, the function redraws the Zsh prompt. Bash redraws its prompt
through `PROMPT_COMMAND`.

## Tab completion

The shell integration turns on Bash and Zsh completion, and initializes Zsh's
completion system when it is not. Each Tab asks the installed binary, which
offers subcommands, flags, fixed values, the current repository's branches and
paths without a daemon. The global config's commands are among the
subcommands.

When a daemon runs, completion also offers what it knows: the repository's
configured commands, repositories, workspaces, resource pools and members,
lease names, ports and simulator leases. It reads them for the current or
named workspace, under `--state-dir` and the caller's scope. Each query has a
500 ms limit, and completion never starts a daemon or a picker.

Completion leaves out a space without what the command acts on. It describes
a space the command would refuse with the command's reason. Targets sort
before flags, in fzf-tab too.

`shoal shell completions <shell>` prints the completion script for Bash, Zsh,
Fish, PowerShell or Elvish.

## Agent skill

```sh
shoal skill          # Print the skill
shoal skill --json   # The skill in its `skill` field
```

The daemon installs the `shoal` skill, which says what Shoal's commands do. It
installs it at user scope, as `shoal/SKILL.md` in the skill directory of every
AI tool Shoal can launch: the built-in tools, `[agents.<name>]` tables and
launch profiles. It leaves out a tool whose `[agents.<name>]` entry sets
`enabled = false`.

Each tool has a default skill directory. Shoal creates it once the tool's
config home exists, and writes nothing for a tool without one:

| Tool | Skill directory | Config home |
| --- | --- | --- |
| Claude Code and its launch profiles | `skills` in the config home | `~/.claude`, or an absolute `CLAUDE_CONFIG_DIR` |
| Grok | `~/.grok/skills` | `~/.grok` |
| Codex, opencode and pi | `~/.agents/skills`, one copy for all three | `~/.codex` or `~/.agents` |

[`[machine.agents.<name>] skill_dir`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#agent-tools-on-this-machine)
sets a tool's directory, which Shoal creates whatever else exists.

Shoal resolves each directory to its real path, so directories linked
together, such as `~/.claude/skills` linked to `~/.agents/skills`, receive one
copy. Each `SKILL.md` is a regular copy of the skill built into the binary, as
[skill files](../design/modes.md#skill-files) explains.

A development build leaves the user's skill directories to the installed
Shoal.

## Skill updates

The daemon installs the skill when it starts, which an upgrade causes, and
when it reloads its config. Before an agent launches or starts again in place,
it checks that the tool's skill directory holds the current copy, so no agent
starts on an old one.

That check follows the space's config, such as a launch profile a repository
adds or a `CLAUDE_CONFIG_DIR` its `[env]` sets. A `CLAUDE_CONFIG_DIR` the
daemon finds in neither comes from the daemon's own environment, never from
the shell that started the agent.

Shoal records the skills it manages in `.shoal-skills.json` in each skill
directory. It replaces a managed skill whatever it holds, and removes one the
binary no longer includes.

Every other entry is a local skill, linked or copied, which Shoal never
changes, replaces or removes. A local skill that has a built-in skill's name
takes its place: Shoal leaves its own skill out of that directory and alerts
once, naming it. Once the local skill goes, Shoal installs its own there.
