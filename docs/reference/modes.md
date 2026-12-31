# Modes and permissions

Use `shoal start --mode NAME` to choose a job. The mode sets the space
requirements, guidance and [default permissions](#mode-permissions).
Use [`--agent`](agents.md#start-an-agent) to choose the tool.

## Modes

These are the built-in defaults. Only `worker` is heavy. A worker or
coordinator takes assignment of its issue. Other modes link it as related.
Idle wake intervals are in minutes.

| Mode | Works in | Rules | Instructions | Focus | Idle wake |
|---|---|---|---|---|---|
| `worker` | checkout, until its agent adds a worktree | `work`, `worker` | [implement the subject](../../crates/shoal-core/src/config/modes/worker.md) | unset | 60 |
| `chat` | checkout | `work`, `chat` | none | `true` | unset |
| `plan` | checkout | `work`, `chat`, `plan` | [settle the issue's plan](../../crates/shoal-core/src/config/modes/plan.md) | `true` | unset |
| `coordinate` | checkout | `work`, `chat`, `coordinate` | [carry out the issue through its sub-issues](../../crates/shoal-core/src/config/modes/coordinate.md) | unset | unset |
| `orchestrate` | `root_dir`, without a repository | `work`, `chat`, [`orchestrate`](../../crates/shoal-core/src/config/rules/orchestrate.md) | none | `true` | unset |
| `configure` | `root_dir`, without a repository | `work`, `chat`, [`configure`](../../crates/shoal-core/src/config/rules/configure.md) | none | `true` | unset |
| `review` | workspace at a commit | [`review`](../../crates/shoal-core/src/config/rules/review.md) | [write a review](../../crates/shoal-core/src/config/modes/review.md) | unset | unset |
| `audit` | workspace at a commit | `work`, [`audit`](../../crates/shoal-core/src/config/rules/audit.md) | none | unset | unset |

To extend a mode, add `.shoal/rules/<mode>.md` in the repository.
Check the Rules column first. For example, changes to `chat.md` also
reach planning and coordination. All modes except review share the
[`work` rule](../../crates/shoal-core/src/config/rules/work.md).
See [modes and rules](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
for custom modes.

## The configure mode

`shoal start -m configure --prompt "<what to configure>"` starts an agent that
writes Shoal's config with you, as [Set up config](config.md#set-up-config)
describes. Its task names this machine's global config or a repository; without
one, the agent asks. `--machine` starts it on the machine it configures.

Config may change the mode as any other. Its permissions are those of the
modes without a worktree, with `admin` at `direct`, so the agent writes config
without asking. Starting it takes no permission of its own, and grants nothing
its starter lacks: the permissions of a space are
[no wider than those above it](#mode-permissions). A plain space without a
repository thus starts it with `admin` at `propose`, and each write becomes an
approval request. A space in a repository cannot start it, since only a space
without a repository takes children without one.

## The review mode

A [reviewer](reviews.md#the-reviewer) runs in the built-in `review` mode. Its
agent is light, so it takes no heavy slot. Its space is a workspace at the
commit it reviews, without a branch, setup or
[build outputs](setup.md#workspaces-that-only-read). Its mode denies pushing,
merging and opening issues or PRs, where `[permissions]` sets none of those
keys.

Config changes only the mode's agents. By default they
[avoid the family](agents.md#avoid-an-agent-family) of the agent whose work
they review. Set `ranking` to give reviewers tiers of their own, or
`avoid_parent_family = false` to review with any family:

```toml
[modes.review.agents]
ranking = [["codex", "claude"]]
```

A repository adds to what a reviewer is told with `.shoal/rules/review.md`.
`shoal start --mode review` starts a new reviewer, as
[`shoal review request`](reviews.md#request-a-review) does. A start's mode
picker never offers the review mode, since a reviewer needs what it reviews.

## The audit mode

`shoal start --mode audit --prompt "focus: testing"` audits a repository's code
with the focus its task names. Its agent is light, and its space is a
workspace at the default branch's head, or at `--base`, without a branch or
setup, as [`branch = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
gives, and without [build outputs](setup.md#workspaces-that-only-read). It splits the code into areas and starts a worker in the `audit` mode
for each, at the audit's commit, with `--permission issue_open=deny`. Each worker
attaches its findings to its completion. The audit then opens an issue,
labelled `audit/<focus>`, for each finding no open issue reports.

Its mode [denies](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#permissions)
pushing, merging and opening PRs. A repository adds what its audits check with
`.shoal/rules/audit.md`, and config may change the mode as any other. A
[timer trigger](triggers.md#timers) runs an audit on a schedule.

## The root mode

[Space 0](../design/spaces.md#space-0), which stands for you, runs in the
built-in `root` mode. It holds every permission at `direct`, whatever
`[permissions]` says. Config cannot change it, and `shoal start --mode root` is
refused.

## The system mode

[The system space](../design/spaces.md#the-system-space), which holds the
work the machine starts by itself, runs in the built-in `system` mode. It
holds every permission at `deny`, whatever `[permissions]` says, and so caps
every space below it at `deny`. Config cannot change it, and
`shoal start --mode system` is refused.

## Start in a mode

```sh
shoal start --mode worker --issue 42
shoal start --mode chat --read s12 --prompt "Explain the migration"
shoal start --mode worker --in s12
```

Use `--read` for a separate space with access to a workspace, and
`--write w12` for a new space that works in a worktree. Use
`--in` to start [that workspace's own agent](agents.md#start-a-workspaces-own-agent).
Modes without a worktree cannot use `--in`.

The mode's [`worktree`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
key says who opens the space's worktree on a start from an issue or a task:

| `worktree` | On an issue | On a task |
|---|---|---|
| `"agent"`, as in `worker` | The agent adds it | The agent adds it |
| `true` | The start opens it, on a branch named after the issue | The agent adds it |
| `false` | None | None |

An agent that adds its worktree starts in the repository's checkout, where
[Shoal refuses its edits](workspaces.md#spaces-without-a-worktree). It reads
its assignment, runs `shoal worktree add` with the branch it picks and goes on
there once its turn ends. Its worktree starts from the start's `--base`, if
any.

An existing branch, a PR, a CI run with a branch, `--branch` and `--copy` open
the worktree at once in either mode. So do `--path`, `--git-profile` and
`--skip-setup` beside an issue, an issue whose branch or workspace exists, and
an issue start whose `--base` space has no branch yet, which waits for it.
Branchless modes such as audit start at a commit.

### Without `--mode`

Shoal considers modes compatible with the arguments. A branch or
`--base` requires a worktree. A named repository or issue rules out
repository-free modes.

| Matching mode labels on the issue or PR | Interactive start | Unattended start |
|---|---|---|
| One | Use that mode | Use that mode |
| Several | Choose among matches | Refuse the ambiguous start |
| None | Choose from compatible modes, with worker first when available | Default to worker |

The picker skips the question when only one mode fits. Triggers also
use mode labels. Specify a mode explicitly for a fixed workflow.

### The recorded mode

Restores and restarts keep the mode. A new agent in the same workspace
can use another, and [`shoal convert`](#convert-a-space) changes the space's.
Check `shoal view s12/sessions` or the `mode` field in `shoal list --json`.

## Convert a space

```sh
shoal convert worker                     # The agent goes on as a worker
shoal convert plan s12                   # Space 12's agent goes on in the plan mode
shoal convert --agent codex              # Codex takes this space's work over
shoal convert worker --agent codex -- "Focus on the failing test"
```

`shoal convert [MODE] [SPACE] [--agent AGENT] [--model M] [--effort E] [--permission KEY=VALUE]... [-- NOTE]`
changes a space's [mode](#modes), its agent tool, or both. Pass a mode, an
agent or both. `--pr` or `--issue` can name the space instead. Every kind of
space takes it, including one without a repository.

The space keeps its worktree, or stays without one. A mode's
[`worktree` setting](#start-in-a-mode) only decides what a start
opens. A workspace converted to `chat` thus keeps its worktree, and the agent
of a space without a worktree converted to `worker`
[adds one](workspaces.md#a-space-without-a-worktree-gets-one) itself.

Shoal checks the mode and the tool as `shoal start` checks them, before
anything changes. It refuses a conversion to the mode and tool the space
already has.

The command returns once Shoal recorded the conversion. A running agent
changes once its turn ends, as an agent moves into a new worktree. A
stopped or asleep agent restarts without waiting for a turn.

### Change the mode

The agent restarts in the new mode from a fork of its session, so it keeps
its conversation, its model and its effort. It gets the mode's rules, and its
first message says which mode it left, then gives the mode's instructions and
`NOTE`. A space without an agent needs `--agent`.

The mode's [permissions](#mode-permissions) apply, no wider than
those of the space above. An agent cannot
[raise a permission by converting](#convert-to-a-wider-mode).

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

## What an agent is told

The [Shoal skill](install.md#agent-skill) documents commands. System
text starts with [space facts](../../crates/shoal-core/src/config/templates/facts/)
and [space rules](../../crates/shoal-core/src/config/templates/space_rules.md),
then adds the mode's rules. Changing rules cannot suppress the built-in
space guidance.

The first message contains the named item or review brief, your literal
[`--prompt`](agents.md#start-an-agent), then the mode's instructions.
Without a subject, Shoal omits those instructions.

An issue or PR includes comments and checks where available. Shoal sends
later changes automatically. If the launch could only read part of the
item or it [exceeded the size limit](../design/modes.md#when-an-agent-learns-what),
the message points to [`shoal view`](links.md#what-a-view-shows) for the rest.

### Restores

A workspace agent restored with its built-in resume arguments receives its
system text again. A configured `resume_command` is your own and receives
none. Resuming a session does not repeat the original task. A missing
transcript can require a [fresh launch](../design/agent-lifecycle.md#which-session-restores).

### Placeholders

Rules and instructions take the
[placeholders](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#placeholders)
of the space and its subject. `{updates}` says how the agent receives issue and
PR activity:

- ACP agents receive updates as prompts between turns.
- Claude Code and Codex receive updates through hooks when Shoal can
  wake them. Codex needs a host that can type prompts, such as zmx.
- Otherwise the agent runs `shoal watch pr`.

### How each tool receives it

- Claude receives the system text as `--append-system-prompt`.
- Codex CLI receives it as a `developer_instructions` config override.
- Happy Codex receives it before its first prompt, through Happy's delivery
  path. Without a subject it receives it as the first message.
- Desktop handoffs receive neither the system text nor the first message.

Codex CLI accepts one positional prompt. Use `--prompt` for the task and
put Codex options after `--`.

```sh
shoal start --agent codex --issue 42 --prompt "Check the migration first." -- --no-alt-screen
```

Without `--prompt` on an issue, PR or CI run, Shoal joins the leading words
after `--` as the task for Codex CLI. The first argument starting with `-`
and all subsequent arguments go to Codex unchanged.
An [ACP agent](agents.md#the-session) takes its task from those words with or
without an issue, PR or CI run, since its command reads no prompt.

### Text in files

Mode instructions and rule text may also live in
[Markdown files](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#text-in-markdown-files).
A repository's text joins the global text.
[`config show`](config.md#inspect-effective-configuration) shows the combined
text and where it comes from.

## Mode permissions

[`[permissions]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#permissions)
and `[modes.<name>.permissions]` set what a mode's agents may do. The keys
govern [issues and PRs](approvals.md#approval-for-agent-issues-and-prs),
[pushes](approvals.md#approval-for-agent-pushes),
[merges](branches.md#approval-of-an-agents-merge),
[forge API requests](issues.md#forge-api-requests) and other
[actions](#permitted-actions).

Each space has its own permissions:

- A top-level space has those of its agent's mode.
- A space below another has, for each key, the narrower of its mode's value
  and its parent's effective value. A child so gets no more than its parent
  from its mode.
- A key [given](#give-an-agent-permissions) to its agent takes the given value
  instead, narrower or wider.
- A space whose agent has not started, such as one whose start waits in the
  [queue](queue.md), has
  `[permissions]` and the keys' defaults. Its parent caps them the same way.

A space without a repository resolves its mode's keys in the config of the
repository the action is in. Outside a repository it resolves them in the
global config.

Shoal computes the permissions at each check from the current config, the
recorded modes and the tree. A config change so reaches running agents and the
spaces below them. One exception: the hold on an agent's plain `git push`
follows the `push` permission the agent launched with. A restart renews it.

A check uses the permissions of the space that acts. A parent that acts on a
space below it acts under its own.

A space's `permissions` section lists its permissions, each with where its
value comes from: `mode`, `given` or `parent`. `--json` gives them as
`permissions`, each key with its `value` and `from`.

### Convert to a wider mode

A [conversion](#convert-a-space) gives a space no permission wider than its
caller holds. Shoal refuses it otherwise, with or without `--agent`, and names
each key it would raise. An agent that converts its own space thus raises
nothing. Its coordinator can raise it up to its own permissions, and you can
convert it to any mode. A permission the space holds already may stay.

For a space without a repository, Shoal checks the global config and that of
every registered repository.

### Give an agent permissions

`shoal start --permission KEY=VALUE`, repeatable, gives the new agent a
permission whatever its mode or the space above it allows. A parent may give a
child less than it has, and you may give a worker more than its mode:

```sh
shoal start my-project --branch fix-login --permission push=propose --permission merge=propose
shoal start my-project --branch release --permission merge=direct
```

The giver must hold the value it gives. You, from a terminal without a scope,
hold every permission. A space's agent gives each key only up to its own
space's effective value. A value above that is refused before anything is
created.

Shoal records the given permissions with the agent's mode: on its execution,
queue entry and space. Restores and restarts keep them, and nothing changes
them while the agent runs. `list --json` gives them as `narrowing`, and the
`permissions` section's effective `permissions` give a given key's `from` as
`given`.

`shoal resume` and `shoal restart` take `--permission` too. It sets the keys
it names and keeps the rest. `KEY=mode` drops a given key, which then takes the
value its space has without one. The giver must hold that value too.

## Permitted actions

A key that governs an action takes one of these values:

- `"direct"` lets a scoped process take the action at once, as you would.
- `"deny"` refuses the action, citing the permission.
- `"propose"` turns the action into an
  [approval request](approvals.md#approval-requests) bound to what it does,
  such as the command with its arguments.

Once the request is approved, the same action proceeds once, under every other
check. Taking it again asks again. The approved command's own requests take
what the same key governs without asking again.

The [configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#permissions)
says which actions each key governs. Some keys bind their requests to more, or
apply only under a condition:

- `pr_review` binds the PR's head commit and the review's text.
- `triggers` binds the [trigger](triggers.md) and the action.
- `skills` binds the source, the skill, whether it adds, replaces or removes
  it, a digest of the files it writes and the diff the request shows. A rerun
  with other files, or against a source that changed, asks again.
- `labels` records a [label proposal](approvals.md#propose-a-label-change)
  under `"propose"` instead. Approval makes the change, so nothing runs again.
- `read_any_space` and `control_any_space` bind the command, the key and the
  ID of the space outside the agent's subtree that it names. The approved
  command reads, or controls, that space and those below it, on any machine,
  without asking again. Control lets it read them too. Lists show only the
  agent's subtree. Reading Shoal's log asks to read space 0, and the approved
  command reads the whole log.
- `skip_queue` covers `--now`, `--focus`, `queue start` and the queue picker's
  start.
- `daemon` lets a scoped process take its action only while a daemon of the
  same Shoal answers to decide it.
- `admin` covers an action in the caller's own repository where the action
  names one. A [move](move.md) to a joined machine takes no `admin`.

A scoped process changes Shoal's config only key by key. It sets a permission
only to a value its space holds, and removes none, since that could hand it
more. It never replaces the config. A removed workspace it restores opens
below its own space.

## Planning issues

`shoal start --mode plan --issue 42` opens a space without a worktree to
settle the approach with you. Omit the number after `--issue` to pick an open
issue carrying the configured plan label.

The planner checks existing work, discusses tradeoffs and records the
agreed plan in the issue body. It opens any sub-issues and updates mode
labels where configured. Start implementation when you're ready.

## Coordinating issues

`shoal start --mode coordinate --issue 42` assigns the parent issue to
a space without a worktree. The coordinator checks
[sub-issues](issues.md#sub-issues-of-an-issue) with `shoal status i42/i` and
tells you which need planning. You start those plan spaces.

For settled work, the coordinator starts child agents and orders work
with [blockers](queue.md#blockers). Children start from the default
branch unless the [plan calls for stacking](../design/modes.md#the-coordinate-mode).
The coordinator handles threads and approvals, flags PRs needing you
and closes the parent after its children finish.

## Scoped workspace commands

Commands run with the calling space's permissions, even when targeting
a child. Check the [scope rules](../design/permissions.md#scope) and
[permitted actions](#permitted-actions) when a command is refused.
Access outside the subtree depends on `read_any_space` and
`control_any_space`.

Nested commands keep the scope. A command whose ancestor carries scope for the
same state directory gets the CLI's scoped refusals even after the token is
removed from its environment. Scope is cooperative: it does not restrict
direct filesystem or Git operations.

## Export a space's environment

`shoal internal env [space] --json` returns the environment for a process your
app starts in a space. It is an object that maps each variable's name to a
string:

- the same space identity as a tracked execution, without
  `SHOAL_EXECUTION_ID`;
- `SHOAL_STATE_DIR` and the space's `TMPDIR`;
- a fresh `SHOAL_SCOPE_TOKEN`;
- for a workspace, its worktree's variables and current port exports. The
  worktree must be ready and verified.
- the [`[env]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#environment)
  variables, as they join tracked executions and lifecycle hooks. `{workspace}`
  there is the last part of `{path}`, which never changes.

Add the returned variables to the processes your app starts. Desktop handoffs
may reuse an existing process and do not receive them.

A scoped process exports and revokes tokens for any space its scope reaches.
An exported token survives daemon restarts until
`shoal internal env [space] --revoke <token>` or the space's removal. Revoking
one leaves other tokens valid.

Running processes keep the port snapshot they started with. They are
untracked, and the token gives no cleanup protection. Removing the workspace
stops them.
