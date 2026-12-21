# Modes and guidance

This file covers modes, the guidance agents receive, the plan, coordinate and
configure modes, and the skills Shoal installs.
[Modes and permissions](../reference/modes.md) says what each mode and rule
does, and the
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
how to configure them.

## Modes

### One command for every start

Every agent starts with `shoal start`, in a mode. A mode is a named entry. It
lists the rules the agent's system text carries and holds the instructions its
first message ends with. It says whether a start opens a worktree for the
agent's space, and whether that space belongs to a repository. Only a space
without a worktree ever belongs to none. One command thus replaces a command
per kind of start.

### The mode decides what the space has

The mode alone decides whether a start opens a worktree, and no flag
overrides it. A mode's rules and instructions thus always describe the space
its agent is in.

A mode also decides whether its new workspace is on a branch or at a commit.
An agent that only reads the code, such as an auditor, needs neither a branch
nor setup, so its mode starts it at `--base`, else the default branch's head,
without them. A start in such a mode that names no branch still gets a
workspace, where a start in a mode on a branch begins as a chat.

With `--in`, the mode's `worktree` gives the agent its role in an existing
workspace. A mode that opens a worktree starts the workspace's own agent and
creates no space. A workspace thus keeps its place, name and links across
agents. A mode that opens none starts a reader beside it in the worktree. No other command starts a new agent in an existing workspace.

### Implementing an issue

The mode's `implements` flag decides whether a start assigns its issue.
Only `worker` and `coordinate` set it by default. Other starts link the issue
as related. Each agent still gets its subject and its updates. A space's
worktree and weight say nothing about its responsibility for the issue.

### The recorded mode

The space records the mode its agent started in, with the agent's name and
model. The record survives every restore and move, so the agent is told its
own mode's rules again.

### Choosing a mode

Without `--mode`, a start on a terminal asks for the mode, since the mode
decides what the agent is told. The picker lists the start's default first, so
Enter keeps it. Without a terminal, the start takes the default, so scripts and
agents need not name a mode.

The picker follows the checks of the given arguments, as every prompt does.
The daemon [settles](spaces.md#settling-a-start) every start, including those
of `--in` and `contribute`. It refuses what the arguments alone refuse, finds
the repository and settings, and checks the agent, before it asks for the
mode.

Once the mode is decided, or the arguments name what opens or shapes a
worktree, the daemon checks the whole placement of the mode's space.
Otherwise it checks what every space shares, such as the repository, the
parent and the given permissions.

It then asks for what the launch leaves open, whatever the space, such as the
repository or a new workspace's source. A start that creates a workspace thus
asks for its mode before its source.

### Mode labels

A mode may have a forge label, `[modes.NAME] label`. An issue that carries it
takes that mode next. For example, the plan mode's label marks an issue that
needs the owner's choices, and the worker's an issue whose body holds a plan
to implement without asking.

The label lives on the mode, so every mode, built in or the user's, joins the
flow the same way. Labels are configuration: Shoal assumes no label scheme and
ships none. Issues without a mode's label stay outside the flow.

The labels decide the mode of every launch on an issue or PR that names none.
That covers `shoal start` with or without a terminal, triggers and apps. The
label already says which work comes next, and an agent that starts work on an
issue means the same as the user. A script that wants a fixed mode names it.

An item with the labels of several modes has no right default, so a start
without a terminal refuses it.
[Without `--mode`](../reference/modes.md#without---mode) says how each start
chooses.

The daemon reads the labels as it settles the start, so every caller gets the
same mode. Where they call for several, a terminal picks among those modes.

## Guidance

[What an agent is told](../reference/modes.md#what-an-agent-is-told) lists the
layers an agent receives, in order.

### Shoal's guidance

The facts of the space and the space rules make up Shoal's guidance. It is
built in and precedes every agent's rules, in any space and any mode. Adding
rules thus never freezes or replaces it.

The guidance depends on what the space has, never on the rules a mode lists.
A custom chat mode is thus told what a built-in one is.

The facts state only what is true of the space. They hold no practices.

The space rules hold the practices Shoal's own mechanics depend on, such as
loading the skill first. Every agent receives them, so they stay minimal and
vague. What a command does and when its conditions hold belong in the skill
and the user rules. A space rule thus has no conditions to keep in step with
them.

### Rules and instructions

Practices beyond the space rules belong in user rules, which a mode lists and a
user or repository may replace. Rules are named and shared, since several
modes need the same guidance. Instructions say how to do one mode's job.

The built-in modes list the `work` rule, one short sentence per practice of
Shoal's workflow. Each also lists a rule of its own name, empty where Shoal
has no text for it, so a repository extends one mode without redefining it. General work habits belong in a repository's own
instructions, not in Shoal's rules.

Shoal writes no copy of its built-in texts into the config directory. A copy
would freeze the default for whoever had it.

### System text and first message

Rules go through the agent CLI's system channel, so they hold for the whole
session, across compaction. A restore passes them again, since a resumed CLI
starts without the arguments that carried them.
[Instructions](agents.md#instructions) says how each tool receives them.

Instructions follow the subject once, in the first message. A restore thus
never repeats a task the session already has.

The worker builds the subject once for every mode. It reads the issue, CI
run or PR the launch names, then appends the caller's literal prompt. With
no item, the prompt alone is the subject. Only the mode's text expands
template fields, so the prompt keeps its line breaks and any placeholders
it contains. Issue fields remain available to the mode.

### When an agent learns what

Shoal gives an agent each piece of information when it needs it:

- What concerns its subject goes in the first message. An issue or PR subject
  is the whole item, read once at launch as `shoal view` reads it, so the agent
  never reads its own item again. Shoal reports every later change as
  [activity](links.md#what-a-watch-reports).
- What one action needs arrives with that action, in its output, refusal or
  warning.
- What keeps changing, such as other spaces, leases and permissions, stays on
  demand, through the commands and alerts that already report it.

The subject leaves out reactions and the other spaces that work the item: the
first leads to no work, and the second changes while the agent works.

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

The plan mode refines an issue before anyone implements it. It settles the
plan in a chat, not a workspace. Planning changes no code, and it needs the
user's attention and their authority to rewrite the issue.

The plan goes into the issue body, because the body is all an implementing
agent's prompt carries.

The planning task is the plan mode's built-in instructions, which a repository
extends like any mode's text. It keeps the discussion in the conversation.
Threads and forge comments serve agents blocked during implementation.

The agent offers only approaches it would defend, each described on its own
merits with what it costs and gives up, and recommends one. When only one
approach works, it gives that answer and says why the others fail. A list
padded with weak options to flatter the recommendation leaves the user no real
choice.

The agent does not offer to start the implementation. When the user has it
start a workspace, the chat coordinates it.

A plan that splits the work into sub-issues opens them and hands the issue to
the coordinate mode, through the label of that mode where it has one.

## The coordinate mode

The coordinate mode carries out an issue whose plan splits it into
sub-issues. The user starts one agent and follows one chat, not each piece.

It is a mode of its own, not the master session's `orchestrate`, which manages
every space rather than one issue's work.

It starts a chat linked to the issue as `assigned`, since it changes no code.
Its agent never waits for the user to start, so its launches leave the
terminal alone.

Its agent drives the work with the commands every agent has, told how by the
mode's instructions. Shoal adds no daemon automation for it, so a repository
changes the coordination by changing the instructions.

The agent lists the sub-issues with `shoal status i<n>/i`, which reads the
issue hierarchy [the forge design](forge.md#sub-issues) describes: the
forge's own sub-issues, or a `## Sub-issues` section of the issue's body. The
agent first records sub-issues the issue names another way, such as in its
comments, with `shoal issue edit --add-sub-issue`.

It starts each sub-issue's agent with `shoal start --issue`. The agent is then
its child and reports to it, and the sub-issue's label decides its mode, as
for any start.

The coordinator starts new branches from the default branch. Stacking on
an open PR can leave a child behind the default branch and cause conflicts
when the child rebases. The coordinator uses [blockers](../reference/queue.md#blockers)
to order work. A blocker delays worktree creation without changing the base
branch.

For example, workspace s12 implements issue 41. `shoal ready` alerts the
coordinator and clears no blockers. If the repository reserves `shoal done`
for after merge and CI, closing issue 41 at merge clears the wait on i41.
The wait on s12 lasts until its agent runs `shoal done` at the current HEAD.
A workspace that links issue 41 can also [clear the issue
blocker](../reference/progress.md#when-a-blocker-clears) by finishing
before issue 41 closes. When issue 42 needs the merged changes, the
coordinator waits for the merge and issue closure, then runs
`shoal start --issue 42`.

The coordinator sets an explicit [base](../reference/workspaces.md#base-branch)
only if the plan calls for building on s12's open PR before merge. Once
s12 has the required commits, the coordinator runs
`shoal start --issue 42 --base s12`. Any existing blockers still hold the
launch. Shoal reads s12's branch when it creates the child's worktree.

The coordinator starts only sub-issues whose plans are settled. It tells
the user which still need a plan. The user starts those plan chats so each
can ask for decisions when the user is available.

It does none of the code work. It answers or passes on its children's threads
and approvals and follows their reviews, CI and merges. Once every sub-issue
is closed, it records what was done on the issue, closes it and finishes.

## The configure mode

`configure` is a regular built-in mode: a light chat without a repository that
takes the terminal and is never woken while idle, since it waits for the user.
`shoal start -m configure` starts it, on any machine with `--machine`, and its
task names what it configures. A mode of its own keeps the launch path free of
special cases, and lets config change it as any other mode.

The agent asks the user about each setting before it writes it, reading the
options from the configuration reference. Only the user knows which of the
settings a project could use they want.

It writes through `config set`, never by editing the files, so every write
keeps the file's comments and follows `admin`. Its mode holds `admin` at
`direct`, the only key it adds to the chat modes'. Starting it grants nothing:
below a space whose `admin` is `propose`, each write becomes an approval
request, and a space in a repository cannot start a chat without one.

For a repository, the agent asks where the config goes:

- committed, so it arrives as a reviewable commit that every clone shares;
- saved as the repository's local config, for a repository that won't take
  the file or for one user's settings.

A committed config needs a branch, so the agent creates a child workspace for
it and opens the PR from there. A local config needs none: it applies as soon
as it is saved, and the agent tests it in a throwaway child workspace. Neither
answer opens a worktree the other does not use.

## Skills

### Facts, not practices

One skill, `shoal`, says what Shoal's commands do, what they refuse and what
follows from them. Workspaces, chats and sessions outside Shoal read the same
skill.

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
