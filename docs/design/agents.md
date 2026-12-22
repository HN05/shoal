# Agents

This file covers `shoal-agents`' AI tools, how agents launch with their
settings, and the turn state they report.
[Agents](../reference/agents.md) says what each part does.

## Agent follow-ups

Writers return ordered calls to other subsystems alongside local wakes and
restart answers. After [commit](daemon.md#transactions), `Agents::follow_up`
runs each call in order. It combines local wakes and delivers restart answers
at the first local wake or answer. Events such as a failed exit hook use the
same dispatcher.

Operations keep guards and steps that determine subsequent work. For example,
a restore releases admission before reopening the space and settling assignees.
Execution completion passes on approvals, settles assignees and releases ended
leases before disconnecting the wrapper. Disconnection determines whether to
wake the queue. Completion then dispatches wakes and restart answers, closes
the demo session and wakes the job runner.

### Alerts in the agents' writes

A writer records the alert its change causes in the same transaction, through
`Alerting`. Coordination routes it as it routes its own: up the tree for a
kind that goes to the coordinator, and otherwise to the user. The route reads
the agents that ran here as the write began and the conversions the write
reads. These alerts commit with their change:

- a launch's failure or expiry, about its space when it has one and by its
  name otherwise, and an expired restore's;
- a restore that recovery leaves to `shoal resume` while it is disabled;
- the first of a run of turns Shoal does not retry;
- an agent's stop or exit, or else its failed restore that is queued again.

Other effects follow the commit:

- A notice of a hook's, session's or process's result follows that result,
  such as a failed exit hook, a process scan that cannot prove an end, a
  failed restart or a stop at shutdown.
- A protection stop's alert follows the stop's delivery to its wrapper, which
  no write records. A daemon that stops in between loses the alert, and no
  pass sends it later. Lists still show the agent stopped with its cause, and
  the wrapper's pause records the stop in the space log.
- A blocked space's notice to its restored agent goes before the restore,
  and an identical unread one is not queued twice.
- A released approval request commits to space 0 with the change. Passing it
  on to a party above follows the commit. A registration that waits for
  approval announces its request after the registration is refused.
- Lease release checks live acquirers and cleans up resources. The cleanup
  pass calls `release_leases_of_ended_executions` for a release a stop cut
  off.
- Usage readings follow an agent's turn or end. The daemon's start makes up
  for a lost one: it reads every session that holds bytes no reading read, as
  [usage](usage.md#when-sessions-are-read) describes.
- A space's activity time follows an execution's registration or
  reattachment. A lost one changes no cleanup decision, since cleanup keeps a
  space while it has an execution and counts its agent's recorded stop as use.
- Assignee settlement follows an agent's start or end. The link records keep
  what it settles, but a lost request waits for the space's next one.
- Viewers, demo sessions, the job runner and the merge records that a
  `shoal merge` command's end updates from Git follow the commit.

## AI tools

Shoal runs built-in and custom AI tools as agents. Each named profile
under `[agents.profiles.<name>]` can configure the tool's launcher, resume
commands, argument templates, skill directory and proxy. The
[configuration stack](config.md#one-schema-for-every-file) resolves each
option at each path before Shoal follows a profile's bases.
Only a proxy's definition, its upstream and key, belongs to the machine, under
`[machine.proxies.<name>]`.

### Configuration and integrations

Configuration holds the arguments a launch passes, such as a tool's
instruction, resume and extra directory arguments. Shoal builds them in for the
tools it includes. An integration, keyed by the tool's name, adds only what
configuration cannot express: hooks, trust entries, waking an idle agent, or a
launch of its own, such as a desktop app's or a Happy session's. Commands thus
never name a tool. A tool without an integration gets no tool-specific setup.

A tool's `transport` chooses the ACP integration instead, whatever its name or
its bases: every tool that speaks the Agent Client Protocol runs with the same
one. A new such tool thus takes only a config table.

### Launch profiles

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

## Agents are not commands

Every agent starts through `shoal start` or `shoal contribute`, and
`shoal resume` and `shoal restart` bring a stopped one back. A launch thus
always passes the agent queue, takes a mode and meets the rule of one agent per
workspace. A command per agent would skip all three. `shoal run` runs only
`[commands]`, as [Run](../reference/run.md#agents-are-not-commands) describes.

## Model and effort

`agents.default` selects a profile when the caller omits the agent. Every
new launch, including chats, reviews and gates, resolves model and effort
independently. Explicit launch values override the profile and its bases.
Shoal passes the values unchanged through `model_args` and `effort_args`.

A shared value applies only when the launcher can pass that argument. A
missing template for an explicit or inherited profile value prevents the
launch. This lets users share effort across tools with different capabilities
while catching a request that a specific tool cannot honor.

The execution and its recovery records keep the values the agent started with.
Restores, `shoal resume` and reports thus use those values, not the
configuration of the time. A restore that cannot pass them waits, as a launch
is refused.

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

Shoal retries a turn that an API error ended. No failure that a retry can fix
has a deadline: an agent waits out an outage or a weekly quota and then carries
on. [Turn retry](../reference/agents.md#turn-retry) gives the backoff and the
defaults.

### Integrations report, the daemon decides

Retry scheduling knows no AI tool. An integration that can report why a turn
failed maps the tool's error to Shoal's failure, and reads a reset from the
failure event. The daemon decides what the failure means. It persists the retry
and asks the idle agent to continue through an alert. Agents that hooks wake
and agents that a prompt wakes thus get the retry alike.

### Known resets

The agent's proxy may learn a reset from its upstream, and a rate limit's error
may state one. The retry holds until the reset has passed, by whichever of the
two reports arrives first.

### Waiting for a limit's key

A turn that a limit of a proxy's own `upstream` and `key` ended waits for that
limit's [key](queue.md#upstream-limits) to lift, instead of its backoff. The
key lifts at the limit's end, or earlier once a probe or any agent's request
of the key gets an answer. The retry then fires once, on the lift, so the
conversation holds the original error alone. A later limit of the key, met by
any agent or a probe, holds the retry past its new end.

The retry's record names the key. Its wait thus outlasts a daemon restart,
which forgets the limits in memory, and the agent's sleep. A failure reported
before its proxy's limit takes the key once the limit arrives. A proxy that
forwards each agent's own login names no account, so its turns back off as
other failures do.

### Updates wait with the retry

While a retry waits for its key or a known reset, the agent's updates start no
turn and restore no agent. That turn would fail as the last one did, and each
failure notifies. The updates arrive with the retry's alert instead. An alert
from the user or another agent still wakes the agent, as it wakes any asleep
agent, after the daemon tries to [switch](#switching-a-limited-agent) it to
another profile. A user's message that no profile can take waits with the
retry.

### A retry never competes

A retry belongs to the execution that reported the failure. Any new turn
cancels it, so it never competes with the user or with another delivery. It
outlasts its execution only while a restore of it waits: Shoal puts an agent to
sleep while its retry waits, and the retry's alert restores it.

### Turns Shoal does not retry

Shoal does not retry a turn when the tool's `retry` is off or no retry fixes
the failure. Such a turn notifies once per execution, until the agent ends a
turn normally. An idle agent whose turns fail is thus never silent, and a run
of failures is one alert.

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

Agents always start as CLI agents. A host, such as zmx or Herdr, runs Shoal's
tracked agents, chats and demos and shows them, as
[Terminal hosts](terminals.md) describes. An external app, such as Quay, is a
UI and not a host: it reads and acts on Shoal's state through `shoal-client`.
It holds a workspace while it shows it, and queues agents. The daemon starts
those agents detached in `terminal.default_host`, which never names an external
app.

### Desktop apps

Only `shoal open` hands a space to a desktop app, in the directory its
agent works in. A desktop app, such as the Claude or Codex app or T3, gets no
tracking, scope or instructions. It also gets no agent account, since a handoff
may reuse a process that already runs.

The Claude app opens through the `claude://` link that `claude --desktop`
opens. That command refuses a CLI signed in through an API token or a gateway.

## ACP agents

ACP is the launch for tools without a terminal integration, such as opencode
and Grok Build. It gives them what Claude Code's and Codex's hooks give those
tools: turn state, a session to record and a plan to show. It does not replace
those integrations: users attach to their terminals, and their hooks deliver
updates mid-turn, which ACP v1 cannot. Shoal builds on ACP v1, since v2 is not
frozen.

An ACP agent has no interface of its own, so its launch is detached, as a
Happy session's is: no terminal host and no place. The tracked execution
wrapper spawns the agent with pipes on its standard streams and is its client.
The daemon never speaks ACP. `shoal-acp` knows the protocol and no Shoal code,
like `shoal-proxy`, and builds on the protocol's official SDK.

The launch hands the wrapper what the session starts with in a file: the
agent's other directories, the MCP servers, the mode's instructions and the
first prompt. The wrapper gives the instructions as the system prompt where the
agent advertises one, and otherwise ahead of the first prompt.

The wrapper reports the agent's turns through the path the hooks use, in its
execution's scope, so the daemon reads them as any hook's. A failed prompt is a
failure no integration can classify, so it takes the path of
[turns Shoal does not retry](#turns-shoal-does-not-retry).

The wrapper sends the space's updates to the agent as prompts, as
[Prompts to ACP agents](coordination.md#prompts-to-acp-agents) says.

The wrapper writes the conversation to a session file under Shoal's state,
named by the session's ID in a directory per space. The directory stays while
the space or its [removal record](cleanup.md#removal-records) does, so a
restore or an export of the removed space finds the file where the agent
wrote it. The cleanup sweep deletes it once neither is left.
A lookup finds it only in the directory of the space that reported the
session, so a space never reads another's conversation through an ID they
share. A move or an export carries the file of each space it carries, which
goes to that space's directory on the other machine.
Shoal stores no conversation otherwise. The file is the session's transcript,
which `agent-sessions` reads as it reads Claude Code's and Codex's, so apps,
usage and other machines follow it through the same paths. The wrapper joins
the chunks of a streamed message into one line, so each message is one event.

`shoal attach` on an ACP agent follows those events and shows them as text. A
line the user types there goes to the space as the user's message, the path
Quay's messages take. The view needs no terminal host, so an attach from
another machine runs it on the viewer's terminal there, as any attach does.

The agent's permission requests and elicitations have no terminal to ask in,
so Shoal decides them as it decides other actions. The tool's own config
decides which tool calls ask. The daemon decides each call that does by the
space's `agent_tool_calls` permission, as
[Agent tool calls](permissions.md#agent-tool-calls) says. An elicitation
becomes a `question` thread to the coordinator, the party that answers the
agent's other questions. A request that waits ends with the turn: a cancel
withdraws its approval request or thread. The wrapper waits for its
requests to withdraw what they leave open before it exits, whether it stops
the agent or the agent exits by itself. A wrapper that is killed leaves them
open to the user.

A stop cancels the agent's turn and closes its input before it stops the
process, so the agent ends its turn cleanly. An interrupt reaches the wrapper
as a control over its daemon connection, since there is no terminal to type
into. The interrupt or stop records the cancelled turn's end, so the wrapper
reports none for it.

A restore of an ACP agent is a launch whose opening file names the session
to resume. A restore command would need a terminal and a command line, which
an ACP agent has neither of. The wrapper resumes the session with
`session/resume`, else `session/load`, whichever the agent advertises. It
drops the history `session/load` replays, since the session file holds it. An
agent that offers neither, or answers with an error, starts a new session. A
moved space carries only Shoal's session file, so an agent on the new machine
may lack the session's own state. Its first prompt tells it
where the old session's file is, as a handoff to another tool does. An agent
that stopped before it saved a session ID starts anew, told the commands
that stopped with it. A queued
restore of an ACP agent needs no terminal host, since the agent runs detached.

A fork works the same way through `session/fork`, which ACP v1 still marks
unstable. Whether an agent forks depends on what it advertises, not on
config, so the check reads the agent's advertisements before the launch. The
wrapper records the agent's answer to `initialize` in each session file.
Agents choose their session IDs, so files in two spaces can share one; where
their records disagree, the check reads none. A fork of a session whose file
records no fork support is refused, and a
conversion starts a new agent told how the space changed instead. Without a
record, the wrapper refuses the fork itself, so a fork never starts a new
session in silence.

The model and effort go to the session's config options of the `model` and
`thought_level` categories. The agent advertises its options only once the
session exists, so the wrapper checks the requested values there. It sets the
model first and looks up the effort among the options the agent offers after
that, since the efforts can depend on the model. A value that no option takes
ends the agent, and the coordinator hears why.

## Happy sessions

Happy is an optional integration, off until `agents.profiles.happy.enabled` turns it on.
A Happy session is an agent like any other, started with
`--agent happy-claude` or `--agent happy-codex`. It serves the phone-driven
flow: a console session that Happy's daemon started outside any workspace
creates workspaces and starts sessions in them.

Shoal launches `happy <agent>` with Happy's daemon's own flags, so the session
registers with Happy and appears in its app. The session runs detached from the
terminal but inside the tracked wrapper. It thus stays stoppable and visible to
cleanup.

Happy's Codex takes no prompt argument. Shoal therefore delivers the first
prompt as the Happy app does, through Happy's server, with the machine's own
Happy login. Shoal reads Happy's credentials only for this and stores none.

A session that cannot receive its first message is no working launch. Shoal
refuses a launch that Happy cannot seed, and stops one whose delivery fails.
Nothing is left on disk for the user to send.

Shoal launches each Happy session itself. It takes no request for a workspace
from a hook that Happy runs before it spawns one.

Unlike an [ACP agent](#acp-agents), a Happy session has an interface of its
own, the Happy app, and reports no state to Shoal.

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

### State in lists

Lists name each state by what the user does: `working`, `needs input` for
`waiting`, and `waiting` for `idle`. An idle agent waits for the user or for
activity that wakes it. A done space whose work stopped shows `finished`: its
agent has nothing left to do, and `stopped` would ask the user to resume it.
A row's marker groups statuses by what they ask of the user, in a shape that
reads without color. [Statuses](../reference/workspaces.md#statuses) gives
their order.

### What state affects

Like a ready mark, agent state is a signal for integrations. It never notifies,
records completion or affects idle cleanup. Overload protection reads it only
to stop idle agents first.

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
- A restart's decision claims its space across the agent's stop. Carrying out
  a recorded restart claims it until the restart ends, so the daemon begins
  each once.
- A place's close claims the place while it reads the owner and closes it.
  Recording who owns a place waits for that claim.
- A pause claims this machine's stop until its hand-over ends, and an unpause
  is refused meanwhile. A pause and an unpause also claim the pause's change,
  so an unpause never resumes admission under a pause that began meanwhile.

## The crate's boundary

The `Agents` service owns the agents' records, the executions' and the
queue's among them. It:

- tracks the executions that wrappers register and relay,
- admits, starts and restores agents through the agent queue,
- stops, restarts and interrupts agents, and stops them for overload, disk
  space and shutdowns,
- recovers what a daemon restart left,
- keeps the agents' sessions, places and stopped work,
- records the turn state hooks report, the reports a hook left behind and the
  subagents agents run,
- retries the turns an API error ended,
- queues an agent's alerts and delivers them once a run of them settles,
- follows the user's engagement with each agent,
- wakes the agents idle for their mode's period, and fires the timers of
  `shoal sleep`,
- keeps the agents' tools' trust in a repository's paths as it moves or goes,
- holds the machine awake while agents have work.

The crate keeps its records as record kinds of the agents schema, held in the
store's [live state](daemon.md#live-state). A record that belongs to a space
or an execution, such as a sleep, a timer, a protection stop or a subagent,
is keyed on it and goes with it. Core keeps each space's reported turn state
and turn retry as kinds of its own, which the journal and the tree's walks
read and this crate alone writes; the crate's records of the rest extend them
and go with them. A record of the machine, such as its pause or caffeine, is
the one of its kind. A record that must outlive its space, such
as a place Shoal created or a reply time, refers to nothing and goes as its
own rule says. Each change of a kind is small, so the log keeps little for
the changes hooks report most often.

The crate's interface reaches what stays with the daemon: the spaces agents run
in, with their lifecycles and settings, and the alerts that tell of them. So do
the leases, CI jobs, demos, merges, links and conversions that end or wait with
an agent. The daemon builds the snapshot the queue's policy ranks, which reads
the spaces' labels and areas. Until they move into the crate, the launches that
create a space for an agent stay with the daemon too.
