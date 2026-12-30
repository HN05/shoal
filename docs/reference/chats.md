# Chats

Start a chat to discuss a repository or coordinate work from its registered
checkout. Use [read access](#read-a-workspaces-worktree) to inspect live
changes or [add a worktree](#give-a-chat-a-worktree) to start editing.

## Start a chat

```sh
shoal start my-project --mode chat
shoal start my-project --mode plan --issue 42
shoal start --mode chat --read 7 --prompt "Review the changes in space 7"
```

Modes with `worktree = false` include `chat`, `plan` and `coordinate`.
Each start creates a conversation. Name a repository, use an issue URL,
start in a checkout or pick a repository. Use `--agent` to override the
default. The launcher runs in the checkout and must use placeholders
available there.

Shoal refuses the edit tools of a chat's Claude Code or Codex agent in the
checkout, which you and other chats share. The agent
[adds a worktree](#give-a-chat-a-worktree) first.

### Instructions

Use `--prompt` to [give the chat a task](agents.md#start-an-agent).
The agent's system text includes its mode's rules, rendered with `{repo}` and
`{path}`. How the text reaches the agent depends on its tool.

- A tool with an
  [`instructions` template](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools),
  built in for Claude Code and Codex CLI, takes the text apart from the first
  message. Without a task or item, the agent waits for you.
- Another tool receives the system text at the start of its first message.
  Without a task or item, the message asks the agent to reply only that it is
  ready and to wait for you.

### Start on an issue

`--issue` assigns the chat an issue. The chat takes the issue's title as its
name without asking. The agent starts on the issue with the mode's
instructions instead of waiting for you. `--issue` without a value offers the
open issues, only those with the mode's `label` where the mode has one. A chat
on [an issue another space works](links.md#an-issue-another-space-works) asks first, and `-y`/`--yes` starts it anyway.

Use `--name` to override the issue title or default `<repo> <mode>`.
[Renaming](workspaces.md#edit-a-space) leaves the zmx session name alone.

### Place

Use `--here` to stay in this terminal. Otherwise the terminal host chooses
the place. Mode focus overrides `terminal.focus`. With neither set, a chat
without a task opens focused. Return with `shoal attach 3`. A
[Happy session](agents.md#happy-sessions) starts detached in the Happy app.

## Scope

The agent acts on its chat and descendants. [Permissions](modes.md#mode-permissions)
govern wider access and forge actions. A repository chat starts children in
that repository. Use a [master session](#master-session) across repositories.

## The chat's agent

Starts from agents or without a terminal normally run in the background.
Shoal returns the space number and queue entry even if a heavy chat must
wait for capacity. See [failed starts](queue.md#failed-starts) if the place
never opens. A clean exit sends no alert.

### Stop and resume

Use `shoal resume 3` after an exit or explicit stop. A chat stopped for
daemon shutdown returns automatically. Use `shoal attach 3` or
`shoal queue start 3` to wake a restore waiting for activity.

A stopped chat keeps its links, files, alerts, threads, children and
`TMPDIR`. Pending approval decisions pass up the tree.

## Remove a chat

[`shoal rm`](removal.md#remove-a-space) also removes descendants.
[Move](create.md#move-a-space-in-the-tree) any you want to keep first.
See [automatic cleanup](removal.md#chats) for stopped chats.

## Spaces below a chat

Use `shoal list` to see children. The chat [coordinates](create.md#coordinators)
their work while running or waiting for automatic restore. Otherwise child
events pass up to the next coordinator.

## Read a workspace's worktree

A chat works in its repository's checkout, never in a workspace's worktree.
To debug, audit or review a workspace's live work, committed and uncommitted,
start the chat with `--read WORKSPACE`, or have a running chat get
[read access](workspaces.md#give-a-space-access-to-a-worktree) with
`shoal worktree read`. `--in` in a mode that sets `worktree = false` is
refused and names `--read`.

## Give a chat a worktree

```sh
shoal worktree add fix-login        # This chat works in a new worktree on fix-login
shoal worktree add --issue 42       # On the branch the issue names, which it links
shoal worktree add                  # On the branch the chat's linked issue names
```

In a repository chat, [adding a worktree](workspaces.md#add-a-worktree)
turns the chat into a workspace. A master session holds the worktree and
continues in `root_dir`. From your terminal, use `--space` to target the chat.

Conversion keeps the space number, tree, links, threads, files, progress,
`TMPDIR`, permissions and agent tool. The command waits for setup.
If creation fails, Shoal tries to restore the chat. If setup fails, the
agent stays in the checkout until [setup](setup.md#failed-setup) succeeds.

### The agent in the new place

After the current turn, Shoal forks the session into the new worktree.
[Removing that worktree](removal.md#remove-a-worktree) moves the agent back
to the checkout. Shoal reuses the terminal place when available and otherwise
opens a background place. A restart failure raises a `recovery_blocked`
alert. Use `shoal resume` to retry.

A stop of the agent before then, such as `shoal stop`, keeps it down until it
is resumed. The space still moves:

- A workspace whose worktree goes stays a stopped chat.
- A chat's agent keeps its session as the workspace's last session.

No new agent starts in a moving space until its agent has moved:

- `shoal resume` of a workspace whose worktree goes is refused until it is a
  chat. `shoal resume` then continues the chat.
- Another agent's start in a chat's new workspace is refused until the chat's
  agent runs there.

## Convert a space

```sh
shoal convert worker                     # The agent goes on as a worker
shoal convert plan s12                   # Space 12's agent goes on in the plan mode
shoal convert --agent codex              # Codex takes this space's work over
shoal convert worker --agent codex -- "Focus on the failing test"
```

`shoal convert [MODE] [SPACE] [--agent AGENT] [--model M] [--effort E] [--permission KEY=VALUE]... [-- NOTE]`
changes a space's [mode](modes.md), its agent tool, or both. Pass a mode, an
agent or both. `--pr` or `--issue` can name the space instead. Every kind of
space takes it, including a chat without a repository.

The space keeps its worktree, or stays without one. A mode's
[`worktree` setting](modes.md#start-in-a-mode) only decides what a start
opens. A workspace converted to `chat` thus keeps its worktree, and the agent
of a chat converted to `worker` [adds one](#give-a-chat-a-worktree) itself.

Shoal checks the mode and the tool as `shoal start` checks them, before
anything changes. It refuses a conversion to the mode and tool the space
already has.

The command returns once Shoal recorded the conversion. A running agent
changes once its turn ends, as a chat's agent moves into a new worktree. A
stopped or asleep agent restarts without waiting for a turn.

### Change the mode

The agent restarts in the new mode from a fork of its session, so it keeps
its conversation, its model and its effort. It gets the mode's rules, and its
first message says which mode it left, then gives the mode's instructions and
`NOTE`. A space without an agent needs `--agent`.

The mode's [permissions](modes.md#mode-permissions) apply, no wider than
those of the space above. An agent cannot
[raise a permission by converting](modes.md#convert-to-a-wider-mode).

### Follow a conversion

`shoal view` of a space that converts shows a `converts` row: what it turns
into and what it waits for, which is its worktree, its setup, a repair of a
failed setup, or the agent's turn. A `runs` row names each request and
background pass that acts on the space now, and what holds up one that waits.
`--json` gives them as `conversion` and `running_units`.

A request to a space on another machine can go unanswered and still act
there. Do not repeat it at once. Its conversion is recorded when there is a
`converts` row, and it can still record one while a `runs` row shows
`convert`. With neither, the request ended or its conversion finished.
Repeat it only if the space does not have the new agent or mode yet.

### Hand the work to another tool

`--agent` hands the space's work over to another agent tool, such as from
Claude Code to Codex when a usage limit hits.

Shoal never converts one tool's session into another's. It copies every
session the space's agents reported into the space's
[attached files](files.md) as `handoff` copies, whatever their size: every
file `transcripts` lists for it. A session an earlier handoff copied is copied
again only once its files changed.

The new tool starts a new session, even when the space used that tool before. Its first
message says:

- what the space is, with its path, its branch and its issue,
- that it continues work another tool started,
- each copied session, oldest first, with its tool, its session ID and the
  path of its copy.

The list marks the session just stopped to read first. It marks as not copied
a session whose files are not on this machine, or whose tool Shoal does not
know. The mode's instructions follow, then `NOTE`.

### Options

The new tool runs in `MODE`, else the space's mode. `--model` and
`--effort` apply over the configured ones. `--permission` changes what the
earlier agent was given, as `shoal resume --permission` does.

A stop before the turn ends keeps the converted agent stopped for
`shoal resume`, as it keeps a moving agent down.

The [journal](log.md#space-events) records the conversion. The space's `sessions`
section lists the session a handoff to another tool started in `transcripts`, with the session it
`continued_from`.

## Master session

Run `shoal start --mode orchestrate` to coordinate across repositories.
Modes with `repository = false` use global settings and start in `root_dir`.
Omit repository, issue and `--in` arguments. The session keeps its original
directory and `TMPDIR` even if the configuration changes.

Removing a master session removes its descendants across all repositories.
Spaces you start independently remain outside that subtree.

### What a master session reaches

Its scope is its own subtree, as any space's. `orchestrate` holds the
`control_any_space` [permission](modes.md#permitted-actions) at `"direct"`,
so its scope reaches every space on the machine, under the
[scoped workspace commands](modes.md#scoped-workspace-commands) rules. It:

- lists and reads them,
- sends their agents alerts, opens threads with them and answers theirs,
- stops and queues their agents, and resumes the ones it or the spaces below
  it stopped,
- removes them.

It decides only the requests routed to it, with a grant. Merging, PR
verdicts, CI approval and your alerts stay with you.

### Repositories

Every registered repository counts as its own. `--repo`, or an issue or PR
URL, names the repository a command acts in. There it:

- reads, opens, comments on, labels and edits issues,
- comments on PRs,
- lists CI runs, and reruns or cancels a PR's checks,
- watches issues, PRs and runs,
- sends forge API requests.

It does these under its [permissions](modes.md#mode-permissions) as that
repository's config resolves them. Its proposals go to you as that
repository's. Through `--space` it acts on a space's items as a coordinator
does. It opens no PRs and links nothing.

In a repository that is not registered, it only opens an issue, named by its
URL. Its `issue_other_repositories` permission, resolved in the global config,
must be `"direct"`. It reads such a repository only through a space whose own
repository reads it.

### Attached files

Its attached files stay in the `.attachments` of the `root_dir` it started
in, also when `root_dir` changes later. The daemon marks that directory with
its state directory, as it marks `.tmp`.
[`shoal repo move`](repo.md#move-repositories-to-a-new-root) moves both with
the repositories. [`shoal move`](move.md) refuses a master session.
