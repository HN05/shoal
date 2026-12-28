# Agents

Use the [command reference](../reference/agents.md) to launch an agent.
For changes to the launch path, keep three responsibilities separate.

## AI tools

### Configuration and integrations

1. **Describe the command in a profile.** Use templates for arguments
   such as model, effort, instructions, extra directories and resume.
   A custom command can run without tool-specific code.
2. **Make launch decisions once in shared code.** Resolve the profile and
   [mode](modes.md), check the request, build the subject and apply the
   space's permissions. Keep the queue and the one-agent rule on this
   path. Adding a tool should require no branch in a CLI command or in
   admission, retry or recovery policy.
3. **Translate at the tool boundary.** Implement only the callbacks in
   [`Integration`](../../crates/shoal-core/src/agents.rs) that the tool
   needs. For example, `leading_words` describes how the tool reads its
   arguments. The shared launcher decides whether to consume those words
   as a prompt. Similarly, `turn_failure` interprets an event. The daemon
   decides whether and when to retry.

An integration can describe a terminal launch, a detached app or ACP.
Selecting ACP by transport overrides the integration inherited through
the profile. Add another ACP tool through configuration.

### Launch profiles

Resolve the [configuration layers](config.md#one-schema-for-every-file)
at each path before following bases. This lets a repository override one
option without copying the whole profile.

For each launch option, the profile wins, followed by its bases from nearest
to farthest, shared settings in `[agents]` and finally built-in defaults.
Only built-ins and profiles with their own `command` or `base` take shared
launch settings. This keeps a skill directory alone from creating an agent.

A shared `base` applies to agents without an explicit base except the shared
base itself. Shoal rejects missing bases and cycles. The profile runs with
the integration at the end of the chain unless its effective `transport`
selects ACP.

A profile's `env` and `env_remove` apply to its launches after `[env]`. Shoal
reads from them where the agent keeps its config. A profile can therefore move
that directory but not remove its variable.

## Model and effort

Without an explicit agent, [tiers](#agent-tiers) select the profile. Every
new launch, including chats, reviews and gates, resolves model and effort
independently. Explicit launch values override the profile and its bases.
Terminal launchers pass them through `model_args` and `effort_args`.
[ACP agents](#acp-agents) use session options.

A shared value applies only when the launcher can pass that argument. A
missing template for an explicit or inherited profile value prevents the
launch. This lets users share effort across tools with different capabilities
while catching a request that a specific tool cannot honor.

The execution and its recovery records keep the values the agent started with.
Restores, `shoal resume` and reports thus use those values, not the
configuration of the time. A restore that cannot pass them waits, as a launch
is refused.

## The crate's boundary

`shoal-agents` owns admission, tracked executions, reported turns and
[recovery](agent-lifecycle.md). The daemon supplies space settings, the
snapshot used for ranking and access to other subsystems. It still handles
launches that create spaces. Core exposes turn state and retry records for
journal and tree readers. Only the agents service writes them.

Key records by the lifetime they need. A subagent belongs to an execution,
a timer to a space. A place that still needs cleanup must survive its space.

## Agent follow-ups

Run ordered follow-ups after [commit](daemon.md#transactions). For example, settle
assignees and release ended leases before disconnecting the wrapper,
because disconnection determines whether to wake the queue.

For each effect, decide what happens if the daemon dies before delivery.
Cleanup retries lease release and [usage](usage.md#when-sessions-are-read)
catches up at startup.

### Alerts in the agents' writes

Record an alert in the same transaction as the change it reports, such
as a launch failure, an agent exit or a protection stop's pause. Route it
against that snapshot so a crash cannot leave a committed change without
its alert.

A protection stop alerts with the wrapper's report that its agent paused,
so a stop that never reaches its wrapper alerts no one. The pause's write
marks the stop's record alerted, and a wrapper that reattaches to the next
daemon and reports its pause again sends no second alert. A disk stop
reaches the wrapper before protection records it, since a full disk may
refuse that record. Its pause's write records the stop alerted, and
protection takes that record as its own. A stop the store could not
record alerts through its stop request, which no record marks.

Several writes can end a failed restart, such as a wrapper's report, a stop
or the space's completion. Each alerts through the same recorder. It tells
the space that asked, here or through the hub, or else the user, unless a
request of the same asker waits in memory to hear the answer. A request
that someone else made for the same restart silences no one, and neither
does one that already heard that the restart waits for processes.

## What orders agents' work

The agents' service orders what spans I/O with
[claims](daemon.md#claims), each over one space or place:

- A space's state reports claim its report order, so a report found the
  newest stays so while it and what it changes, such as a turn's final
  message, are recorded. A late report waits for the claim as a live one
  does.
- An agent's admission claims its space until the daemon tracks the agent. A
  conversion claims it while it picks the agent that carries on and records
  itself, so no agent starts in a workspace that becomes a chat.
- An agent's hand-over claims its space while a conversion, a stop or a
  removal replaces or ends the agent. It comes before any other claim or gate
  of the space, and a [conversion](spaces.md#the-agent-moves-after-its-turn)
  that only waits holds none.
- A restart's decision claims its space across the agent's stop. Carrying out
  a recorded restart claims it until the restart ends, so the daemon begins
  each once.
- A place's close claims the place while it reads the owner and closes it.
  Recording who owns a place waits for that claim.
- A pause claims this machine's stop until its hand-over ends, and an unpause
  is refused meanwhile. A pause and an unpause also claim the pause's change,
  so an unpause never resumes admission under a pause that began meanwhile.

## Agent tiers

A launch without `--agent` is ranked: [agent tiers](../reference/agents.md#agent-tiers)
choose its profile. The start resolves the first profile that can run it, so
the launch has an agent while it waits. The queue chooses again on each pass,
in queue order, from what only the daemon knows: which keys a usage limit
holds and how many agents of each profile run or start here. Each launch the
pass assigns counts toward its profile, so the launches of one pass spread
across a tier. Choosing at admission alone would leave a held launch on its
limited profile, since a held entry never reaches admission.

Availability ignores short rate limits, which the turn retry outlasts within
minutes. A usage limit may last a week, so it moves the launch.

The profiles whose last launch failed live in memory. A failed launch is
usually a broken install or login, which a daemon restart is a fair time to
try again. A start of the profile clears the mark.

A start's agent settings become the space's own once its agent starts, since a
chat's record does not exist before then. The agents' crate keeps a space's
own settings, which the queue and the switch read, beside the space's other
agent records.

The gate has no mode, so `[gate] ranking` stands in for a mode's tiers. It
keeps one fallback: the next profile of its tiers that can be the gate. A
one-shot run has no turn to switch, so it takes the order alone.

### Avoided families

The harness is the wrong measure of a different agent, since users may run one
model behind several harnesses or count two models as one agent. A profile's
`family` says what the user counts as the same. Switching still prefers the
same harness, which decides whether a session resumes, so families only order
profiles that are otherwise equal.

Avoidance orders a tier and never removes a profile from it. A reviewer of the
author's family is worth more than none, and a strong profile of that family
more than a weaker tier's. So the choice of tiers comes with its avoided
profiles last, and whatever reads the choice honors it.

The parent's family is read when a launch is resolved, on each queue pass until
it starts, and when the agent switches. The parent may switch while a launch
waits. A running agent keeps its profile, since a change would cost its
session.

### Switching a limited agent

A switch costs a restore, or for another harness a new session, so it happens
only when the agent has a turn to run. Two events give it one: a turn that
fails on a usage limit, and an alert from the user or another agent while the
failed turn's retry waits for that limit. A proxy that reports the limit
after the turn failed gives the same turn. The alert's switch runs just
before the hook delivers it or the launcher prompts the agent, so a message,
a thread post and an alert sent up switch alike, whichever route queued
them. The daemon decides from the pending retry: its due time is the limit's
end, which says how long the limit lasts where the proxy names no exhausted
usage.

The switch is a conversion of the space's agent, which Shoal asks for itself.
The conversion's record persists the switch before the hand-over stops the
agent, and its restart passes the agent queue, so admission and priority
apply as they do to a restore. The retry goes once the conversion is
recorded. A crash between the two leaves a retry that the hand-over's new
execution no longer takes. No request names the reviewer, so a switch records
no influence on it.

A resume under another profile of the same harness takes the session's files
to where that profile looks for sessions, over an older copy. Two profiles
that share a directory share the files, which then stay. The last session
the hand-over saves resumes that session and counts as mid-turn, so the
restore tells the agent to continue.

The candidates exclude every higher tier, so an agent never moves back on its
own, and a lower profile is tried only once the limit's end lies past
`switch_after_minutes`. A message from the user skips that wait, since the
user is waiting. When nothing may take the agent, the user's messages wait
with the retry, which a turn would only fail. Which spaces hold them lives in
memory, since the retry they wait for is persisted and a restart at worst lets
one message through to meet the limit.

## Turn retry

Persist a retry for the execution whose turn failed. A new turn cancels
it so a user's message cannot race a second attempt. A pending restore
can carry the retry through sleep. Deliver it through the ordinary alert
path so agents with different wake mechanisms behave alike.

### Known resets

Use a reported reset or a shared [upstream limit](queue.md#upstream-limits)
when available. Save the limit key with the retry so it survives a restart.
A successful probe or request can release the wait early. A new limit on
the same key can extend it. Forwarding the agent's own login provides no
shared key.

Hold ordinary updates during a known wait to avoid starting another turn
that will fail immediately. Deliver them with the retry. Before delivering an alert
from the user or another agent, try [switching profiles](#switching-a-limited-agent).
If no profile can handle the user's message, hold it with the retry.

### Turns Shoal does not retry

For permanent failures or disabled retries, notify once per execution
until a successful turn breaks the run of failures. See
[turn retry](../reference/agents.md#turn-retry) for timing and controls.

## Retrying proxy

`shoal-proxy` holds the retrying proxy and knows the APIs' wire protocols. Like
`shoal-forge`, it depends only on crates that know nothing of the daemon or the
CLI.

### One proxy per agent

Each tracked agent whose tool names a proxy gets its own, which its wrapper
runs. Claude Code's agents go through the built-in `retry` unless config names
another, so they get the proxy's retries without any config. Shoal infers no
proxy from a tool's environment: a profile says what it wants with `proxy`. A daemon restart thus never cuts a stream, and the proxy ends with the
agent. The integration points the agent at the proxy, since it knows how its
tool takes a base URL.

### Upstreams

An upstream is a server root that every AI tool shares. Each integration names
where its API lies under that root. A proxy without an upstream forwards to the
base URL the agent would use without it, which the integration reads from the
launch. Such a proxy only adds the retries.

When a proxy supplies its own upstream key, the agent needs no login for
that upstream. Shoal disables the OpenAI login requirement on the provider
it creates for Codex so a fresh Codex home can reach the proxy.

### Refused requests

When a proxy with its own `upstream` and `key` hands a limit's refusal to the
agent, it keeps the request for the daemon's
[probes](queue.md#probes): the newest one of each model, in the state
directory, readable only by the user. It keeps the tool's own headers and
body, without the agent's credentials. The daemon removes it once the limit
lifts, or once the execution's records are gone.

### One outage budget

All of a proxy's requests share one outage budget. The agent's own retries thus
never multiply the proxy's.

### Claude Code's prompt cache

Outside a claude.ai login within its usage limits, Claude Code keeps its prompt
cache for 5 minutes. An agent that waits for CI or a review idles longer. A
proxied Claude agent therefore gets the 1-hour cache, unless its environment or
settings choose a lifetime.

## Sandbox and permissions

Agents launch through the [execution wrapper](execution.md). Claude Code and
Codex keep their own sandbox and approval settings. Shoal adds what its own
commands need.

Every Codex launch, chats included, turns on network access in its
workspace-write sandbox, whatever the configured command. The agent needs the
daemon's socket, and Codex allows a socket only along with the network.

Every Claude agent, chats included, may run the Shoal commands that finish its
assignment. Completion thus never depends on the check of Claude Code's auto
mode.

A workspace agent's settings tell auto mode that the workspace's branch,
commits and PR are the agent's own work. They do so in an
`autoMode.environment` entry after Claude Code's own, since the classifier
reads settings but not the agent's instructions. Auto mode then allows the
`--force-with-lease` push of a rebased branch. The classifier still judges each
command, where an allow rule would pass every push.

Auto mode judges a Bash call as a whole, so it may refuse a pipe, list, loop
or substitution that holds a `shoal` command when the `shoal` command alone
would pass. Every Claude agent, chats included, then gets a note before its
next model request. The note tells it to run each `shoal` command the call held
as a call of its own before it reports the refusal or asks the user. A
`PermissionDenied` hook records such a refused call in the agent's temporary
directory, and the `PostToolBatch` hook of its batch prints the note, so
neither asks the daemon. A refused lone `shoal` command gets no note, and Shoal
changes no call before auto mode judges it. The check errs towards a note,
since a needless one costs the agent little. Codex has no auto-mode check and
gets no note.

## Working directories

Every agent, chats included, gets the `agents.dirs` entries as working
directories. It thus reads what the tools it runs leave there, such as in
`/tmp`, without a permission prompt. The agent of a workspace or of a chat
of a repository also gets the repository's workspaces directory. It thus works
in the child workspaces it creates there without leaving its sandbox or
permission rules. A chat without a repository coordinates across
repositories, so it gets the workspaces directory of every repository
registered on its machine. Claude Code runs Git without asking only in
directories it gets so. Shoal reads the repositories at each launch, restart
and resume, so a chat gets a repository registered while it runs at its next
restart. The scope rules, not these directories, decide what a chat may do to
a space.

A chat without a repository works on its machine as a whole, so one whose
mode does not deny `admin` also gets the global config's directory.
`config set` writes the file from the agent's own process, at once or once its
request is approved, and a sandbox would keep it out.
[Working directories](../reference/agents.md#working-directories) lists what
each kind of space gets.

## Trust

Shoal trusts an agent's directories in its AI tool's user config before the
launch, creating the file if needed. Happy launches and Claude and Codex app
handoffs do so too. A tracked agent's restore trusts them again, since it can
get directories its launch did not. The trust covers the repository's checkout, since Claude
Code keys each worktree's trust by it. For Claude, it also covers each other
working directory that the rest leave out, since Claude Code asks about each.
[Trusted directories](../reference/agents.md#trusted-directories) lists them.

The user config is the one the agent reads. A tracked agent's follows its
space's `[env]`, while a desktop app runs with Shoal's environment.

### Trust when a repository moves or goes

Removing or moving a repository, whoever requests it, updates the trust entries
through one daemon operation. A removal drops the entries for the checkout, the
workspaces directory and the worktrees. A move carries each moved path to its
new path. Both keep other project settings.

The operation edits the tools' default configs and each config location an
agent ran with. The daemon records those locations, inherited variables
included, when the CLI trusts its space there. A chat without a repository
records its location for each repository whose workspaces directory it
trusts. It cannot find them later: a
renamed or removed space, or a changed `[env]`, no longer resolves to them, and
the daemon never reads a caller's environment. A removal forgets the locations
after cleanup, when no agent can add one.

A failure is logged and alerts the user, and never fails the removal or move.
A development build changes only the configs in a home that is not the user's
own, and skips recorded locations outside it.

## Instructions

Shoal passes an agent's guidance and templates as its CLI's native
instructions. Happy's Codex gets them as a prefix of its first message instead,
and an ACP agent as its session's system prompt or that prefix. A desktop app
gets none.

Each integration says what its command makes of the words before the first
forwarded option. Most keep them as arguments. Codex CLI accepts them as its
one positional prompt. An ACP agent reads no prompt from its command. With an
explicit prompt, the worker leaves all forwarded arguments alone. Otherwise
it takes those words as task text where the command would not receive them
as its prompt: for Codex when the start has an item, for an ACP agent always.
The worker appends that text to the subject, or makes it the subject of a
start without an item, before rendering the mode's instructions. The queue
keeps the original arguments so the profile that runs the agent decides how
to interpret them.

## Agent Git profile

The agent Git profile reaches tracked agents as Git's environment-level config.
The agent's commands thus use it in any repository, while the worktree's config
and other executions keep theirs. The rewrites that hold or refuse pushes under
the agent's `push` permission travel the same way.

## Where agents run

A [terminal host](terminals.md) runs terminal agents. An app such as Quay
can queue them and display their state through `shoal-client` without
hosting them. Keep desktop handoffs separate from tracked launches.

### Desktop apps

Only `shoal open` hands a space to a desktop app, in the directory its
agent works in. A desktop app, such as the Claude or Codex app or T3, gets no
tracking, scope or instructions. It also gets no agent account, since a handoff
may reuse a process that already runs.

The Claude app opens through the `claude://` link that `claude --desktop`
opens. That command refuses a CLI signed in through an API token or a gateway.

## ACP agents

The execution wrapper acts as the ACP v1 client over pipes. It delegates
protocol details to `shoal-acp` and reports turns in execution scope
through the same path as hooks. Keep the daemon independent of ACP.
There is no terminal to type into. Deliver [updates as prompts](coordination.md#prompts-to-acp-agents)
between turns and route interrupts over the wrapper connection.

Keep the [session file](agent-sessions.md#acp-sessions) under its reporting
space. Agents choose IDs and two spaces can report the same one. Scope
lookups, moves and exports accordingly. Retain the file through the
[removal record](cleanup.md#removal-records) so restore and export still
work.

The agent chooses which calls ask permission. Route those requests through
[`agent_tool_calls`](permissions.md#agent-tool-calls) and elicitations
through coordinator questions. Withdraw pending requests on cancellation
before the wrapper exits. Killing the wrapper can leave them open.

On restore, prefer `session/resume`, then `session/load`. Ignore replayed
history because the file already contains it. A moved transcript may lack
the tool's local state. If resume fails, start fresh with a handoff.
A fork must preserve history, so never silently substitute a fresh session.
Check advertised support and treat conflicting capability records for a
shared ID as unknown.

Validate model and effort against live session options. Apply model first
because it can change the available effort levels. See the
[ACP reference](../reference/agents.md#acp-agents) for user-visible behavior.

## Happy sessions

A Happy session has its own interface but still needs a tracked wrapper
for stop and cleanup. Happy Codex accepts no prompt argument. Deliver the
first prompt through Happy's server with the machine's login, without
storing credentials. Refuse a launch that cannot receive its task and
stop it if delivery fails.

## Agent state

Agent state is the turn state a space's agent reports from its hooks, or its
wrapper reports for an ACP agent: `working`, `waiting` for the user mid-turn,
or `idle` before its first turn and after each. Integrations read it instead
of each inferring it from the terminal.

### State hooks

Shoal's terminal Claude Code and Codex launches, resumed ones included, add the
state hooks to the launch option that carries their alert hooks. The agent's
own configuration thus stays the user's.
[State hooks](../reference/agents.md#state-hooks) says what each reports.

### How long a report lasts

Every report counts from when its hook made it. A workspace keeps the latest
report. A report from a tracked execution shows only while that execution runs,
and ends with its record. A report from outside lasts until another replaces it
or the space goes. A chat's late report counts only while the chat runs the
agent that made it.

Each change and each end of a workspace's state is a journal event. Repeating
the current state is no change, and keeps its start time.

### Reports the daemon misses

A report from a space's own process that the daemon does not receive alerts the
user with the error, which the hooks would discard. The hook keeps its report
on disk until the daemon answers. Neither the alert nor the state thus depends
on the call that failed, or on the hook outliving its time limit. The daemon
finds the reports left, alerts, and records each late, in the order its hook
made them, unless a later report was recorded first.

### Prompt cache lifetime

An idle report that ends a turn also starts the agent's prompt cache lifetime,
which each request renews.

The AI tool's configured lifetime wins, then the one the agent's own settings
give, then the tool's default. Only the agent's hook reads those settings,
since they come from the environment the agent runs with. Codex's default is
the least time its OpenAI models keep a session's cache, which a resume in a
new process reads too, though some models keep it for hours. Other tools'
default is a guess.
