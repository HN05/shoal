# Installation

This file says how to install and update Shoal, its shell integration, its
skill and the user instructions it writes.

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

A managed daemon notices the new binary and restarts on it once the daemon
operations, setups and merges already running end. Meanwhile it starts no new
ones: their commands wait, as during a
[restart](daemon.md#work-the-daemon-runs-itself), and run on the updated
daemon. Commands of the new release wait for it too. Either waits up to ten
minutes. When running work keeps the daemon on the old binary that long, an
alert names the work and `shoal daemon restart --force`, which cuts it off.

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
shoal skill ls       # Sources, and the skills in the tools' directories
shoal skill ls --machine desk  # Another machine of the hub, by number, name or ID
shoal skill add ./review-checklist.md  # Add a skill to a source
shoal skill rm review-checklist        # Remove it from its source
```

The daemon installs the `shoal` skill, which says what Shoal's commands do,
and the skills of the configured [sources](#skill-sources). It installs them
at user scope, as `<name>/SKILL.md` in the skill directory of every AI tool
Shoal can launch: the built-in tools, `[agents.profiles.<name>]` tables and
launch profiles. It leaves out a tool whose `[agents.profiles.<name>]` entry sets
`enabled = false`.

Each tool has a default skill directory. Shoal creates it once the tool's
config home exists, and writes nothing for a tool without one:

| Tool | Skill directory | Config home |
| --- | --- | --- |
| Claude Code and its launch profiles | `skills` in the config home | `~/.claude`, or an absolute `CLAUDE_CONFIG_DIR` |
| Grok | `~/.grok/skills` | `~/.grok` |
| Codex, opencode and pi | `~/.agents/skills`, one copy for all three | `~/.codex` or `~/.agents` |

[`[agents.profiles.<name>] skill_dir`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
sets a tool's directory, which Shoal creates whatever else exists.

Shoal resolves each directory to its real path, so directories linked
together, such as `~/.claude/skills` linked to `~/.agents/skills`, receive one
copy. Each skill is a folder of regular copies, as
[skill files](../design/modes.md#skill-files) explains.

A development build leaves the user's skill directories to the installed
Shoal.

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

Each tool gets `all.md`, then the first of these files along its chain of
bases: `claude-direct` takes `claude-direct.md`, else `claude.md`. A file
takes the name of a tool configured on the machine: a built-in tool or an
`[agents.profiles.<name>]` table, launch profiles included. The nearest file
replaces its bases' files, and an empty one leaves only `all.md`.

A line that is exactly `@<file>.md`, naming a file in the same directory,
becomes that file's text before Shoal writes, so includes work in every tool.
Any other `@` line stays as written, for the tool's own imports. When files
include each other in a cycle, the tools they reach keep the section Shoal
last wrote, and Shoal alerts once, naming the files.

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

The skill's name comes from its frontmatter's `name`, else `--name`, else the
file or folder name. Agents need a `description`, so a skill without one in
its frontmatter needs `--description`. Shoal writes the name and description
it supplies into the frontmatter.

Shoal writes the skill to `<path>/<name>/` of the source. A Git source gets a
commit, `Add skill <name>` or `Update skill <name>`, pushed to its branch.
When the branch moved on, Shoal rebases once and pushes again. Another failure
reports the error and leaves the source as its remote has it. A directory
source changes in place. This machine installs the skill at once, and every
other machine at its next fetch.

A replacement or removal changes only the files the diff shows, so a dotfile
or link in the skill's folder stays. Adding a name another source supplies is
refused, since the clash would install neither on any machine. Adding a name
the source holds replaces that skill. A terminal shows the diff and asks
first, and `--yes` skips the question. A folder that is a local skill
in a tool's skill directory becomes a skill Shoal manages there, so the
source's copy takes its place without a clash.

`shoal skill rm` deletes the skill from the source that supplies it, with a
`Remove skill <name>` commit for a Git source, and every machine removes its
copy. A source you cannot push to reports the push's error: leave the skill
out with its `skills` list instead.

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

If `shoal skill ls` reports that it cannot parse `.shoal-skills.json`, the
daemon skips updates in that directory. This includes records with a
`skills` map from `shoal skill install`. To start over, move the folders of
skills you want Shoal to reinstall outside the skill directory. Then remove
only the named `.shoal-skills.json` file and run `shoal config reload`.
Shoal treats any skills you leave in place as local.
