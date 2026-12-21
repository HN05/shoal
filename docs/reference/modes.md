# Modes and permissions

This file says how modes, rules and permissions shape what an agent is told and
may do. [Modes and guidance](../design/modes.md) and
[permissions](../design/permissions.md) give the reasons.

## Modes

A mode decides what an agent is told and the kind of space it starts in.
[`[modes.<name>]` and `[rules.<name>]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
configure modes and the rules they list. A mode without a repository starts a
[chat without a repository](chats.md#master-session).

Shoal ships these modes:

| Mode | Kind | Rules | Instructions | Focus | Idle wake |
|---|---|---|---|---|---|
| `worker` | workspace | `work`, `worker` | [implement the subject](../../crates/shoal-core/src/config/modes/worker.md) | unset | 60 |
| `chat` | chat | `work`, `chat` | none | `true` | unset |
| `plan` | chat | `work`, `chat`, `plan` | [settle the issue's plan](../../crates/shoal-core/src/config/modes/plan.md) | `true` | unset |
| `coordinate` | chat | `work`, `chat`, `coordinate` | [carry out the issue through its sub-issues](../../crates/shoal-core/src/config/modes/coordinate.md) | unset | unset |
| `orchestrate` | chat without a repository | `work`, `chat`, [`orchestrate`](../../crates/shoal-core/src/config/rules/orchestrate.md) | none | `true` | unset |
| `configure` | chat without a repository, light | `work`, `chat`, [`configure`](../../crates/shoal-core/src/config/rules/configure.md) | none | `true` | unset |
| `review` | workspace at a commit, light | [`review`](../../crates/shoal-core/src/config/rules/review.md) | [write a review](../../crates/shoal-core/src/config/modes/review.md) | unset | unset |
| `audit` | workspace at a commit, light | `work`, [`audit`](../../crates/shoal-core/src/config/rules/audit.md) | none | unset | unset |

Each built-in mode lists a rule of its own name last, and all but `review` list
`work` first. A repository's
`.shoal/rules/<mode>.md` thus adds to that mode without redefining it, such as
`.shoal/rules/plan.md` to `plan`. A rule that other modes list too adds to
each of them: `rules/chat.md` reaches `plan`, `coordinate`, `orchestrate` and
`configure` as well as `chat`.

Shoal also ships these rules:

- [`work`](../../crates/shoal-core/src/config/rules/work.md) holds the
  practices of Shoal's workflow. A user's own modes may list it or leave it
  out. A `rules/work.md` file or a `[rules.work]` table replaces or extends it,
  as for any rule.
- `review` says how a [reviewer](reviews.md#the-reviewer) reviews: what it
  reads, when it reports each finding and how it ranks findings by what can
  really happen.
- `orchestrate` says what a master session does.
- `audit` says how an audit runs and how its workers report.
- `configure` says how an agent writes Shoal's config with you.
- `worker`, `chat`, `plan` and `coordinate` have no text of their own.

## The configure mode

`shoal start -m configure --prompt "<what to configure>"` starts an agent that
writes Shoal's config with you, as [Set up config](config.md#set-up-config)
describes. Its task names this machine's global config or a repository; without
one, the agent asks. `--machine` starts it on the machine it configures.

Config may change the mode as any other. Its permissions are those of the
chat modes, with `admin` at `direct`, so the agent writes config without
asking. Starting it takes no permission of its own, and grants nothing its
starter lacks: the permissions of a space are
[no wider than those above it](#mode-permissions). A plain chat without a
repository thus starts it with `admin` at `propose`, and each write becomes an
approval request. A space in a repository cannot start it, since only a chat
without a repository takes children without one.

## The review mode

A [reviewer](reviews.md#the-reviewer) runs in the built-in `review` mode. Its
agent is light, so it takes no heavy slot. Its space is a workspace at the
commit it reviews, without a branch or setup. Its mode denies pushing,
merging and opening issues or PRs, where `[permissions]` sets none of those
keys.

Config cannot change the review mode. A repository adds to what a reviewer
is told with `.shoal/rules/review.md`.
`shoal start --mode review` starts a new reviewer, as
[`shoal review request`](reviews.md#request-a-review) does. A start's mode
picker never offers the review mode, since a reviewer needs what it reviews.

## The audit mode

`shoal start --mode audit --prompt "focus: testing"` audits a repository's code
with the focus its task names. Its agent is light, and its space is a
workspace at the default branch's head, or at `--base`, without a branch or
setup, as [`branch = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
gives. It splits the code into areas and starts a worker in the `audit` mode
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

`shoal start` starts every new agent, in the mode `-m`/`--mode` names. The mode
alone decides the kind of space the agent starts in. A flag that kind of space
cannot use is refused. `worker` always starts in a workspace, and config that
gives it another kind is refused.

With `--in`, the mode starts the existing workspace's own agent, and must
start in a workspace. A mode that starts in a chat is refused and names
`--read`, which starts a new space that reads the workspace.

`--permission KEY=VALUE` gives the new agent a permission, as
[giving permissions](#give-an-agent-permissions) says.

### Without `--mode`

A start on an issue or PR that carries a mode's `label` takes that mode, with
or without a terminal. It chooses among the modes that fit its other arguments.
A [trigger](triggers.md)'s launch without a mode chooses the same way. An item
that carries the labels of several modes offers those modes in the picker on a
terminal, and is refused without one.

Otherwise a terminal offers the modes in a picker, with the kind of space each
starts in. Without a terminal the start takes `worker`, which the picker lists
first.

The picker opens once the start has checked the arguments it was given. It
offers only the modes those arguments fit:

- only modes of the kind of space they ask for, such as a workspace for a
  branch, `--base` or another flag that opens or shapes a worktree;
- only modes in a repository when they name a repository or an issue, or ask
  for a kind of space.

When only one mode fits, the start takes it without asking.

### The recorded mode

A space records the mode its agent started in. A workspace records the mode of
its latest agent. Restores and restarts keep the mode. A new agent in an
existing space may start in another mode, but a running agent's mode never
changes.

A space's `session` section names the mode, and `list --json` gives it as
`mode`. Status lines and the rows of
`shoal list`, `shoal inbox`, the queue and the menu show it in a column of its
own when it is not the kind's usual one: `worker` for a workspace, `chat` for a
chat.

## What an agent is told

An agent receives, in this order:

1. the [`shoal` skill](install.md#agent-skill), which describes Shoal's
   commands;
2. the facts of its space;
3. the space rules;
4. its mode's rules;
5. its subject, followed by its mode's instructions.

The facts and the space rules make up Shoal's guidance. Every agent's system
text starts with it, in any mode, and no layer replaces or suppresses it.

- The [facts](../../crates/shoal-core/src/config/templates/facts/) describe the
  kind of space the agent runs in, such as a workspace or a chat in the
  checkout. They state no practices.
- The [space rules](../../crates/shoal-core/src/config/templates/space_rules.md)
  hold the practices Shoal's own mechanics depend on, such as loading the
  `shoal` skill before any other action.

The mode's rules follow the guidance in the system text.

Shoal puts the issue, CI run or PR you name first, then the literal text of
[`--prompt`](agents.md#start-an-agent). For a review request, the review
brief comes before your prompt. The mode's instructions follow the subject
once. Without an item or prompt, Shoal omits the mode's instructions.

An issue or PR subject is the whole item as the launch reads it, as
[`shoal view`](links.md#what-a-view-shows) shows it, without reactions or the
other spaces that work it. It ends by saying that the agent needs no
`shoal view` for it, since Shoal reports every later change. An item too long
for one message leaves out its oldest comments, or else stops early, and says
to read the rest with `shoal view`, as
[the design](../design/modes.md#when-an-agent-learns-what) says.

### Restores

A workspace agent restored with its built-in resume arguments receives its
system text again. A configured `resume_command` is your own and receives
none. The mode's instructions come only in the first message, never again on a
restore.

### Placeholders

Rules and instructions take the
[placeholders](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#placeholders)
of the space and its subject. `{updates}` says how the agent receives issue and
PR activity:

- its hooks deliver it, for Claude Code, and for a workspace's Codex in a place
  of a host that types into its places, such as a zmx session;
- otherwise the agent runs `shoal watch pr`.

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

A chat without a repository resolves its mode's keys in the config of the
repository the action is in. Outside a repository it resolves them in the
global config.

Shoal computes the permissions at each check from the current config, the
recorded modes and the tree. A config change so reaches running agents and the
spaces below them. One exception: the hold on an agent's plain `git push`
follows the `push` permission the agent launched with. A restart renews it.

A check uses the permissions of the space that acts. A parent that acts on a
space below it acts under its own.

A space's `permission` section lists its permissions, each with where its
value comes from: `mode`, `given` or `parent`. `--json` gives them as
`permissions`, each key with its `value` and `from`.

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
queue entry, workspace or chat. Restores and restarts keep them, and nothing
changes them while the agent runs. `list --json` gives them as `narrowing`,
and the `permission` section's effective `permissions` give a given key's
`from` as `given`.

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

`shoal start --mode plan --issue [ISSUE]` starts a [chat](chats.md) that
settles an issue's plan with you before anyone implements it. Without an issue,
a picker offers the open issues that carry the `plan` mode's
[`label`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules).

The agent:

1. checks the issue against the default branch, and against the branches of
   done work it builds on that has not merged;
2. sets out the approaches that could work, with what each costs, and
   recommends one, then talks the open points through with you in the chat;
3. rewrites the issue's body with a Plan section, since an implementing agent
   receives only the body;
4. swaps its mode's label for that of the mode that should carry out the plan,
   where modes have labels;
5. opens follow-up issues for work the plan splits off.

A plan that splits the work into sub-issues opens them, and the
[`coordinate`](#coordinating-issues) mode then carries out the issue.

You start an agent on the issue when you want one. `shoal start --issue` takes
the mode its labels call for.

## Coordinating issues

`shoal start --mode coordinate --issue ISSUE` starts a [chat](chats.md),
linked to the issue, whose agent carries out the issue through agents for its
sub-issues. A start on an issue with the mode's
[`label`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#modes-and-rules)
does the same, once config gives the mode one, such as
`[modes.coordinate] label = "epic"`.

The agent:

1. lists the sub-issues with `shoal status i<n>/i`, after recording any the
   issue names another way, such as in its comments, with
   [`shoal issue edit --add-sub-issue`](issues.md#sub-issues-of-an-issue);
2. tells you which sub-issues need a plan and leaves their plan chats to you
3. starts each sub-issue whose plan is settled with `shoal start --issue`
4. orders work with [blockers](queue.md#blockers) and starts children from
   the default branch unless the
   [plan calls for stacking](../design/modes.md#the-coordinate-mode)
5. answers its children's threads and approvals, passes on what it cannot
   decide, and tells you when a PR waits for you;
6. comments on the issue once every sub-issue is closed, closes it, and runs
   `shoal done`.

It does none of the code work itself.

## Scoped workspace commands

A process that carries a Shoal scope token is confined to its own worktree for
`status`, `diff`, `setup` and resources. It may still run
these on its own workspace: PR watches, merge acknowledgements, `send`,
`alert list`, `thread`, `ready`, `stop --processes`, `stop --leftovers`,
`internal agent-state`, `internal turn-failed` and `internal turn-interrupted`.

A scoped process reads the effective configuration of its own workspace and
its space's repository. It makes the daemon reread it with `config reload`, but
cannot change it.

A scoped process cannot:

- `merge` without [approval](branches.md#approval-of-an-agents-merge);
- reach spaces outside its scope;
- create spaces other than below the spaces its scope reaches;
- remove spaces other than those below its own without holds;
- read alerts;
- administer repositories or the daemon service.

Nested commands keep the scope. A command whose ancestor carries scope for the
same state directory gets the CLI's scoped refusals even after the token is
removed from its environment. Scope is cooperative: it does not restrict
direct filesystem or Git operations.

## Export a space's environment

`shoal internal env [space] --json` returns the environment for a process your
app starts in a workspace or a chat. It is an object that maps each variable's
name to a string:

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
