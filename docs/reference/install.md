# Installation

Choose [a prebuilt download](../../README.md#prebuilt-binaries) or Homebrew.
Both need the [runtime dependencies](../../README.md#runtime-dependencies).
Before upgrading an old database, check the [migration steps](#after-an-update).

## Homebrew

The [HN05 tap](https://github.com/HN05/homebrew-tap) supports macOS and Linux
on arm64 and x86_64.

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
```

Use `--version MAJOR.MINOR.PATCH` to request an exact release. This can
downgrade the binary. An older daemon refuses a database migrated to a
newer schema. If it reports that a newer Shoal version wrote the database,
restore that release with `shoal update --version` and its version number.
Leave the database intact.

`shoal update` installs a GitHub release's binary for this platform. It checks
the download against the release's `SHA256SUMS` and the version the binary
reports. It then replaces the executable file that `shoal` resolves to. On
macOS, when that file sits in a `Shoal.app` bundle, it replaces the bundle
from the release's archive ending in `-app`. It refuses a Homebrew
installation, which Homebrew updates.

On the hub, or a machine joined to one, `shoal update` has the hub roll the
release out to the network instead, as
[Update the hub](network.md#update-the-hub) says. A machine whose daemon does not
run, or runs another release, installs the release on itself.

## Automatic updates

A downloaded Shoal updates itself. Its managed daemon looks for the latest
release when it starts and every hour after. It installs a newer one as
`shoal update` does, then [restarts on it](#after-an-update). The daemon's log
(`shoal log`) records each update. A failed check, download or install raises
one alert per release.

The hub rolls the latest release out to the network instead of installing it
at once, as [Update the hub](network.md#update-the-hub) says. A machine joined to
the network stages and installs the hub's release, and never the latest on its
own. See [following the hub's version](network.md#follow-the-hubs-version).

[`[machine] auto_update = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
keeps the installed release until `shoal update`. Homebrew installations,
development builds and foreground daemons never install the latest release on
their own.

## After an update

A managed daemon waits for active operations, setups and merges to finish
before [restarting](daemon.md#work-the-daemon-runs-itself). New work and
commands from the new release wait up to ten minutes. If an alert or a
command that gave up names work still blocking the restart, let it finish or use
`shoal daemon restart --force` **only if you can interrupt that work**.

With a foreground daemon, new commands fail immediately. Follow the alert
to restart on the installed version.

Tracked agents and commands reattach. Streams and item waits reconnect.
State survives and the new daemon [refreshes skills](#skill-updates).
Reload [shell integration](#shell-integration) in open terminals.

The daemon leaves databases from releases before v0.27.4 unchanged and
refuses to open them. To upgrade, start v0.27.4 once before starting the
current release. If your database predates v0.26.1, start v0.26.1 once
before v0.27.4.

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
shoal cd      # Pick a worktree, even inside one
shoal cd 3    # Enter space 3
shoal cd -    # Enter the worktree the last shoal cd left
shoal cd w12  # Enter worktree 12
shoal cd r3   # Enter repository 3's checkout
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

## Tab completion

Bash and Zsh ask the installed binary for suggestions. Commands, flags,
branches and paths work offline. A running daemon adds live choices such
as spaces and leases within your scope. Completion never starts a daemon
or opens a picker.

`shoal shell completions <shell>` prints the completion script for Bash, Zsh,
Fish, PowerShell or Elvish.

## Agent skill

```sh
shoal skill          # Print the skill
shoal skill --json   # The skill in its `skill` field
shoal skill ls       # Sources, and the skills in the tools' directories
shoal skill ls --machine desk  # Another machine of the hub, by number, name or ID
```

Shoal installs its own command guide and [source skills](#skill-sources)
as `<name>/SKILL.md` for enabled tools and launch profiles. Use
[skill add and rm](#adding-and-removing-skills) to change a source.

Default directories require an existing config home.

| Tool | Skill directory | Config home |
| --- | --- | --- |
| Claude Code and its launch profiles | `skills` in the config home | `~/.claude`, or an absolute `CLAUDE_CONFIG_DIR` |
| Grok | `~/.grok/skills` | `~/.grok` |
| Codex, opencode and pi | `~/.agents/skills`, one copy for all three | `~/.codex` or `~/.agents` |

[`[agents.profiles.<name>] skill_dir`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
sets a tool's directory, which Shoal creates whatever else exists.

Linked directories that resolve to the same path share one
[copy](../design/modes.md#skill-files). Development builds leave user
skills alone.

## Skill sources

[`[machine.sources]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#content-sources)
names the Git repositories and local directories Shoal installs skills from,
on every machine whose global or shared config names them. In a source with a
`skills` table, each `<path>/*/SKILL.md` is one skill, named by its folder.
Shoal copies the folder's regular files and leaves out links and names that
start with a dot.

The daemon clones each Git source into its state directory with the user's Git
credentials. It fetches it when it starts, on `shoal config reload` and every
`fetch_minutes`, and installs once the branch moves. It reads a directory
source in place at each install.

Shoal removes the copies it installed once a skill leaves its source, the
source leaves the config or `enabled = false` turns it off. A failed clone,
fetch or read alerts once per error and keeps the installed copies, until
every source reads again.

When two sources supply a skill of the same name, Shoal installs neither and
alerts, naming both. A source's skill named like a skill built into Shoal
never installs. A `skills` list that leaves the name out of one source
resolves either.

`shoal skill ls` lists each source with its kinds, its last fetch and its
error, and each skill with its origin: Shoal, a source, local or a clash. It
names the tools whose directories hold each skill. Any agent may run it.
`--machine` lists another machine of the hub through the hub, and fails at
once while that machine is offline.

## User instructions

A source with an
[`instructions` table](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#content-sources)
gives your own instructions, which Shoal writes into every AI tool's user
instruction file on every machine whose config names the source. Sessions
you start outside Shoal read them too.

```
instructions/
  all.md               # Every tool
  claude-shared.md     # Included only
  claude.md            # @claude-shared.md, then lines for claude
  claude-direct.md     # @claude-shared.md, then lines for that profile
```

Each tool gets `all.md` followed by the closest matching profile file.
For example, `claude-direct.md` replaces the inherited `claude.md`.
An empty profile file leaves only `all.md`.

Put `@claude-shared.md` alone on a line to include that file from the
same directory. Other import syntax passes through to the tool. A cycle
raises an alert and leaves the last written section intact.

Each tool has a default instruction file, which Shoal creates once the tool's
config home exists:

| Tool | Instruction file | Config home |
| --- | --- | --- |
| Claude Code and its launch profiles | `CLAUDE.md` in the config home | `~/.claude`, or an absolute `CLAUDE_CONFIG_DIR` |
| Codex and its launch profiles | `AGENTS.md` in the config home | `~/.codex`, or an absolute `CODEX_HOME` |
| opencode | `~/.config/opencode/AGENTS.md` | `~/.config/opencode` |
| pi | `~/.pi/agent/AGENTS.md` | `~/.pi` |

[`[agents.profiles.<name>] instructions_file`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
sets a tool's file, which Shoal creates whatever else exists. Grok and other
tools get none without it.

Each source's text sits at the top of the file between markers that name it:

```markdown
<!-- shoal:personal start: managed by Shoal from https://example.com/me/rules; edit there -->
Be brief.
<!-- shoal:personal end -->

Your own text, which stays on this machine.
```

Shoal replaces its sections on each pass, and removes a source's section once
the source or its `instructions` table leaves the config. It never changes the
text outside the markers. A marker you remove or duplicate leaves the file as
it is until you fix it, and Shoal alerts once.

Tools whose files resolve to one real file, such as a `CLAUDE.md` linked to
`AGENTS.md`, get one section. When their texts differ, Shoal writes only
`all.md` there and alerts.

Shoal writes the files when the daemon starts, on `shoal config reload`, after
a fetch that moves a source, and before each agent launch. `shoal skill ls`
names the tools whose files hold each source's section, and the files that
match no tool and that no file in use includes. A development build leaves
the files to the installed Shoal.

## Adding and removing skills

```sh
shoal skill add ./review-checklist.md      # A Markdown file becomes <name>/SKILL.md
shoal skill add ./ios-release              # A folder with SKILL.md and other files
shoal skill add ~/.claude/skills/foo       # Moves a local skill into a source
shoal skill add ./notes.md --source mac --description "Meeting notes"
shoal skill rm review-checklist
```

`shoal skill add` writes a skill into a source with a `skills` table, so it
reaches every machine that reads the source. `--source` names the source.
Without it, Shoal takes the only one, else
[`[machine.skills] default_source`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#content-sources).
With several sources and no default, a terminal picks one, and elsewhere the
command is refused with their names.

Supply a frontmatter `name`, pass `--name` or let Shoal use the file or
folder name, in that order. Include a frontmatter description or pass
`--description`.

Review the diff before replacing or removing a skill. `--yes` skips the
prompt. Links and hidden files outside the diff stay in place. Adding a
local skill transfers its management to Shoal. A name from another source
is refused.

Directory edits apply in place. For Git, Shoal commits and pushes to the
source branch, retrying once after a rebase if the branch moved. Other
machines pick up changes on fetch. Removing a skill affects every machine
using that source. To exclude one without push access, filter the source's
`skills` list.

Both commands follow the `skills`
[permission](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#permissions).
Agents propose by default: the approval request shows the skill's diff, and
once it is approved, the same command with the same files proceeds. Your
terminal changes the source at once.

## Skill updates

The daemon installs the skill when it starts, which an upgrade causes, and
when it reloads its config. Before an agent launches or starts again in place,
the daemon checks that the tool's skill directory holds the current copy.

That check follows the space's config, such as a launch profile a repository
adds or a `CLAUDE_CONFIG_DIR` its `[env]` sets. A `CLAUDE_CONFIG_DIR` the
daemon finds in neither comes from the daemon's own environment, never from
the shell that started the agent.

Shoal records the skills it manages in `.shoal-skills.json` in each skill
directory. It replaces a managed skill whatever it holds, and removes one that
neither the binary nor a source includes.

Every other entry is a local skill, linked or copied, which Shoal never
changes, replaces or removes. A local skill that has a managed skill's name
takes its place: Shoal leaves its own copy out of that directory and alerts
once, naming it. Once the local skill goes, Shoal installs its copy there.

### Recover a stale skill directory

If `shoal skill ls` cannot parse a directory's `.shoal-skills.json`,
updates there stop. This can happen with a legacy `skills` map from
`shoal skill install`. Use `shoal skill --text` for the running version's
guide while you recover.

1. Move the folders you want Shoal to **reinstall** outside that skill
   directory. Keep any local edits you need.
2. Leave folders you want to **manage locally** in place. They take
   precedence over managed copies, even for the `shoal` skill.
3. Remove only the named `.shoal-skills.json` file. Run
   `shoal config reload`, then check the origins with `shoal skill ls`.
