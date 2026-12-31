# Modes and guidance

A mode binds the kind of space to the guidance and default permissions
for a job. Keep that decision independent of the [agent tool](agents.md).
The [mode reference](../reference/modes.md) lists built-ins and overrides.

## Modes

Settle the mode in the daemon so terminals, triggers and apps agree.
Validate supplied arguments before asking the user to choose. Filter
modes by repository and worktree requirements, then ask for any missing
workspace source. Asking for a branch first would rule out modes without a
worktree.

Read configured labels when [settling a start](spaces.md#settling-a-start).
Several matching labels require a choice. Refuse an ambiguous unattended
start instead of assigning work based on label order.

A branchless mode can work at a commit without setup.

### Who opens the worktree

An agent that has read its issue names a better branch than its title gives,
and may find that the work needs no worktree. The key `worktree = "agent"`
thus leaves the worktree to it, as `worker` does. `true` opens the worktree at
the start, for a repository that wants setup done before its agent runs.
`false` gives none.

A mode that sets no `worktree` gets `"agent"` when it has a repository.
`false` would turn a custom mode that omits the key into a space without a
worktree that refuses `--branch`.

Both `true` and `"agent"` say the mode works in a worktree. Placement reads
that and never who opens it, since a worker needs a machine that keeps the
repository's worktrees before it has one.

`--in` requires a worktree mode because it starts the existing workspace's
own agent. Use `--read` for a separate space that needs access.

### Implementing an issue

Use `implements` for assignment. A coordinator can own an issue without
a worktree and an auditor can have a worktree without owning the issue.
Related links still supply the subject and updates.

Record the selected mode with the agent so restores and moves keep the
role even if the issue's labels change.

## Guidance

Choose where to put text by how long it must hold.

- Derive space facts and essential space rules from the actual space.
  Custom modes must still receive them.
- Put replaceable practices in named rules. Share a rule across modes or
  use the mode's own rule for a local extension. Leave built-ins in the
  binary so upgrades reach users who have no override.
- Put a job's instructions after its subject in the first message.

### System text and first message

Use the tool's system channel for rules where available. Built-in resume
arguments restore that guidance without replaying the original task.
[Tool delivery](../reference/modes.md#how-each-tool-receives-it) covers
exceptions. Keep the issue, review brief and caller's prompt literal.

### When an agent learns what

Include the subject at launch and send [later changes](links.md#what-a-watch-reports)
as activity. Omit reactions and volatile lists of other spaces. Explain
action-specific requirements in command output or refusals.

A launch passes its first message as one argument, which Linux caps at
128 KiB, so an item's text takes at most 64 KiB of it. A longer item leaves
out its oldest comments, the least current part. One too long even without
any comment leaves them all out, which spares its reviews and check logs, and
stops at its last line that fits. Its subject then names what it left out and
points to `shoal view` for it.

A subject whose item the forge read only in part, such as without its
comments, keeps the failed lookups and points to `shoal view` instead of
calling the item whole.

A launch whose issue or PR the forge cannot read fails, since its agent would
otherwise start without its subject. `shoal resume` starts it again once the
forge answers.

### Configured text

Modes and rules are named sections whose options layer one by one, as every
config option does. A repository's text follows the global text instead of
replacing it, so a repository extends a rule without restating it. An empty
repository value suppresses only the repository's addition.

Rendering substitutes known placeholders once and never evaluates what they
contain. It never renders the subject, which the forge or the user wrote.

## The plan mode

Planning needs the owner's decisions and a durable handoff. Keep discussion
in the chat and put the agreed plan in the issue body so the next launch
receives it. A split plan hands the parent to a coordinator.

## The coordinate mode

Coordination is a set of [instructions](../../crates/shoal-core/src/config/modes/coordinate.md)
for an assigned space. It uses ordinary child starts, threads and approvals.
Repositories can change the workflow without changing daemon scheduling.

Keep ordering separate from ancestry. A blocker delays worktree creation.
An explicit base selects the branch to build on. Read the base at creation
so a queued child sees intervening commits. Readiness alone clears no
blocker. When work requires merged changes, check the merge because a
linked workspace can [clear an issue blocker](../reference/progress.md#when-a-blocker-clears)
before the issue closes.

## The configure mode

Use `config set` to preserve comments and enforce `admin`. The mode's
default cannot widen its parent's permissions. A committed change needs
a child workspace for review. Local settings apply immediately and can
be tested in a disposable child.

## Skills

### Facts, not practices

One skill, `shoal`, says what Shoal's commands do, what they refuse and what
follows from them. Spaces and sessions outside Shoal read the same skill.

The skill states no practices. Those are user rules, which a user can replace,
while an installed skill stays in step with the binary.

### Installation

[Agent skill](../reference/install.md#agent-skill) says which directories
receive skills.

The daemon installs skills at user scope, through the `shoal-skills`
subsystem. It installs at startup, which an upgrade causes, and after a config
reload. Before each agent launch, it checks the tool's directory. If the
install fails, the agent can still launch with the files already there.

A tool's `skill_dir` is an option of its `[agents.profiles.<name>]` table. Each launch
installs into the directory it resolves under its space's settings and its
environment. The pass at startup and after a reload covers each tool the
global and shared config name, one Shoal never launches included.

A tool receives skills only once its config home exists, so Shoal creates
no directory for a tool the user does not use. A configured `skill_dir` shows
by itself that the tool is in use.

Shoal's own skills are built into its binary. Every installation, a package
manager's included, thus installs the version it runs.

### Skill sources

The user's other skills come from sources: Git repositories and local
directories that `[machine.sources]` names. Shoal installs them as it installs
its own, into every tool's directory on every machine, so no machine needs a
clone or an install script of its own.

Sources sit under `[machine]`, in the global and shared configs only. Skill
directories are user-wide, so a repository's committed config must not install
skills there.

A source is one location. Each kind of content it supplies is a table under it,
so a later kind adds a table and changes no source. A source without a kind
table is refused, so adding a repository never installs content it was not
asked for.

The daemon clones each Git source into its state directory and fetches it at
startup, on config reload and every `fetch_minutes`. It installs after a fetch
that moves the branch. A fetch runs beside agent launches. Only putting the
fetched files in place waits for an install pass, so a launch never waits on
the network. Fetches of one source, by a request or on schedule, take turns,
since each stages a new clone in one place.

A clash installs none of its skills: two sources that supply one name would
otherwise depend on the order Shoal reads them. A source's skill that has a
built-in skill's name never installs, so Shoal's own skill stays in step with
the binary. The user resolves either with a source's `skills` list, and Shoal
alerts once per clash.

A source that cannot be read, such as one that failed its first clone, may
supply a managed skill that no source supplies now. Shoal keeps every managed
skill until each source reads, rather than remove what a network error hid. It
alerts once per error.

### Changing a source

`shoal skill add` and `rm` change a source itself, never one machine's skill
directory. The source stays the one source of truth, so a change reaches
every machine that reads it, and no machine keeps a copy that drifts.

A change to a Git source is a commit the daemon pushes to the source's
branch. The daemon makes it in a worktree of its clone at what it last
fetched, so a pass never reads an edit that has not landed. A push the remote
refuses because the branch moved on is rebased once and pushed again, onto
the commit the daemon fetched and checked the skill's folder at. Any
other failure leaves the source as its remote has it, and the clone takes
the change only through its next fetch. This machine then fetches and
installs at once.

A change is planned before it is made. The plan reads the skill, chooses the
source and draws the diff, and writes nothing, so the daemon can ask the
`skills` permission with the diff before any write. A replacement waits until
its caller accepts the diff or passes `--yes`. An addition whose name another
source supplies is refused rather than made into a clash, which would take the
skill off every machine.

Before writing any file, Shoal checks every folder a new file would replace.
It refuses the change if a folder contains a link or any file the diff does
not remove. Just before writing the replacement, Shoal removes the listed
files and then the empty folders, starting with the deepest.

Adding a folder that is a local skill in a tool's skill directory records it
as managed there. The source's copy then takes its place, instead of the
local skill shadowing it.

`rm` on a source the user cannot push to fails with the push's error. Shoal
does not narrow the source's `skills` list on its own, since a push failure
does not tell a refused push from an unreachable remote.

### Skill files

Each installed skill is a folder of regular copies, because Codex skips linked
ones. Shoal writes each real directory once, so directories linked together
share one copy.

Each skill directory records the skills Shoal manages there, with the files it
wrote for each. Shoal replaces them whatever they hold, so no installed skill
falls behind its source. It removes a file the skill no longer has, and a
skill that no enabled source supplies.

The record tells a managed skill from a local one, which the user put there.
Shoal never changes, replaces or removes a local skill. A local skill that has
a managed skill's name wins, since the user chose it, and Shoal alerts once so
the user can remove it.

Shoal requires a valid record with a `managed` list before it can replace or
remove skills. If the daemon cannot parse the record, it logs the error and
skips that directory. [Skill updates](../reference/install.md#skill-updates)
explains how to start over.

## User instructions

The user's own instructions, the text a user keeps in `~/.claude/CLAUDE.md`
or `~/.codex/AGENTS.md`, come from sources too, so every tool on every
machine reads one text instead of copies that drift. Sessions the user
starts outside Shoal read them, since they sit in each tool's user
instruction file. Shoal's own rules still reach the agents it launches
through the system channel; these sections do not replace them.

A source gives instructions only with an `instructions` table, so a
repository that is a skill source never writes its own `CLAUDE.md` into the
user's.

### Which text a tool gets

Each tool gets the source's `all.md`, then the first file along its chain of
bases: `claude-direct.md`, else `claude.md`. The nearest file replaces its
bases' files rather than adding to them, so a launch profile can leave out
what its base gets. Shared text goes in a file the others include.

Shoal expands includes itself, a line that is exactly `@<file>.md` naming a
file of the same directory, so they work in tools without imports of their
own, such as Codex. Any other `@` line stays, since Claude Code imports other
paths itself. A cycle has no text to write, so the tools it reaches keep the
section Shoal last wrote, and Shoal alerts once per cycle.

A file that matches no tool configured on the machine, and that no file in
use includes, shows as unused in `shoal skill ls`. It raises no alert, since
a launch profile may exist on only some machines.

### Sections

Each source's text sits between markers that name the source, at the top of
the file, in source-name order. Shoal replaces its sections whatever they
hold, as it does managed skills, and removes the section of a source that
leaves the config or drops its table. Text outside the markers is the
user's, local to the machine, and Shoal never changes it. A marker without
its partner leaves the file untouched, since Shoal could not tell its section
from the user's text, and Shoal alerts once.

A source that cannot be read keeps its sections, as an unreadable skill
source keeps its skills.

Tools whose files resolve to one real file share one section. Where their
texts differ, no text is right for all of them, so Shoal writes only `all.md`
there and alerts once; an `instructions_file` of their own resolves it.

The daemon writes instructions whenever it installs skills: at startup, on
config reload, after a fetch that moves a source, and before each agent
launch, for the launching tool's file under its space's settings. A tool
receives a file only once its config home exists, and a development build
leaves the files to the installed Shoal, as with skills.
