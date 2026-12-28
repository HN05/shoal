# Agents

## Start an agent

```sh
shoal start --issue 42 --prompt "Focus on the migration"
shoal start --mode chat --prompt - < task.md
shoal start --fork --prompt "Check the API docs"
shoal start --agent codex --prompt "Find the release notes" -- --search
```

Choose a tool with `-a` or `--agent`. Otherwise Shoal uses
[agent tiers](#agent-tiers), falling back to `agents.default`. Without
either, choose from the terminal picker. Unattended starts need an
explicit or configured choice. Check that the executable is on
`PATH`. Use [model and effort](#model-and-effort) to override a profile.

Use `--prompt -` to preserve line breaks from standard input. The
[first message](modes.md#what-an-agent-is-told) puts your task after
the issue, PR or CI run and before the mode's instructions. With
`--prompt`, arguments after `--` pass through unchanged. Otherwise
[Codex and ACP](modes.md#how-each-tool-receives-it) can take task text
from them.

A new workspace waits for preparation before its agent runs. If setup
fails, retry with `shoal setup s12`, substituting your space number.
If the agent fails to start, check `shoal queue` and retry with
`shoal resume s12`. The workspace survives a failed launch.

## Start a workspace's own agent

```sh
shoal start --in s12 --mode worker --agent codex
```

Use a ready workspace and a [worktree mode](modes.md#start-in-a-mode).
Omit the number to use the current workspace or a picker. The workspace
keeps its commits, links, blockers and place in the tree. Without a prompt
or forwarded arguments, the workspace's issue supplies the task.
`--prompt` replaces that issue in the first message.

Leave out creation options such as `--parent`, `--name` and `--issue`.
To assign an issue first, use `shoal link i42 assigned --space s12`.

The [queue](queue.md#one-agent-per-workspace) allows one agent per
workspace. Use `shoal resume s12` to continue saved work. **`--replace`
discards the stopped or asleep agent** and starts a fresh one.
For a separate agent with read access, use `--read s12`.

## Where an agent runs

Terminal agents use [zmx](https://github.com/neurosnap/zmx) by default.
Detach with Ctrl-\ or close the terminal. The agent keeps running.
Change [`terminal.default_host`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#terminal)
to use [another host](terminals.md). Disabling the host can leave a
queued start or demo with nowhere to run.

### Run in place

Inside an enabled host's pane or session, Shoal can run the agent in
place. Use `--here` on `start` or `contribute` to keep the launch on this
machine in this terminal. A workspace launch may still attach a zmx
session here. A space without a worktree runs in place. Without `--here`, the
hub may [place](network.md#placement) work elsewhere and attach you remotely.

An in-place run returns the agent's exit code and restores terminal
settings. With [shell integration](install.md#shell-integration), your
shell enters the new workspace on exit. A zmx launch leaves your shell
where it was. For an unscoped caller, `resume --focus` runs in place.

### Detached agents

Ordinary `resume` and starts from scoped callers or without a terminal
use the [agent queue](queue.md). Interrupting the caller leaves the
agent running. For a detached start, `--json` reports the queue entry
instead of streaming agent output.

A scoped `--here` launch with no free slot stays queued. The child runs
under its own scope. [Happy](#happy-sessions) and [ACP](#acp-agents)
always run detached.

### On a terminal no host serves

With zmx as `terminal.default_host`, an interactive `shoal start` on a terminal
no host serves places its launch as it would a tab:

- An agent that starts with input runs setup and the agent in a detached zmx
  session. The start returns with a `shoal attach` hint.
- Any other launch runs here and attaches to its agent's session.

`terminal.focus` overrides that choice, as it does for tabs, and `--here` keeps
the launch in this terminal.

A detached session ends with its agent, whatever its exit status. When the
agent's start fails, the session opens your login shell (`$SHELL -l`) to show
why.

When `done` keeps the workspace, a session Shoal starts for `shoal start`, an
attached agent or a background `shoal resume` ends after the agent's final
turn. `[terminal] close_when_done = false` keeps it open.

## zmx sessions

A launch that would start a zmx session refuses the agent when zmx is missing,
as it does a missing agent executable. It also refuses a zmx older than 1.0.1.

zmx reports no exit status, so these launches exit 0 once the agent exits or
you detach. When the session returns control, Shoal resets the emulator's input
modes on your terminal.

### Session names and labels

A workspace's session is named after the workspace's directory. Without a
worktree, a space's session takes an opaque name, such as `chat-0b9c3a52`,
since nothing is built from its name. A name in use gets `-2`, `-3` and so on.
`zmx ls` and `zmx attach` work with these names.

Each session is labelled with its owner: `shoal.workspace=<id>`, or
`shoal.chat=<id>` once the space is recorded. Sessions Shoal creates are also
labelled `shoal.created=1`. An agent launched in place refuses to start when
Shoal cannot relabel its session.

### End sessions

Removing a workspace ends the sessions Shoal created for it, whatever
`terminal.close_when_done` says. Daemon startup and `shoal cleanup` end the
sessions whose workspace is gone.

A space's agent can start in another place than the one its stopped agent ran
in, as a restore does when that place is not back at its prompt. Shoal then
ends the session it left when all of these hold:

- Shoal created the session;
- nothing Shoal tracks runs there;
- no other stopped agent waits there.

A session you opened yourself stays open, even after a Shoal agent ran in it.
So does a session without Shoal's labels.

### Upgrade zmx

A zmx reaches only the sessions a zmx of its own version started. Before you
upgrade from zmx 0.8 or earlier, stop the agents in zmx sessions with
`shoal stop`. Resume them afterwards with `shoal resume`.

Sessions an older zmx started keep running but are unreachable. A space's
`sessions` section and Shoal's cleanup alerts report them until their processes end. `shoal stop`
ends an agent's.

## Nested zmx sessions

[`[terminal] nested_zmx`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#terminal),
or a host's own `nested_zmx`, runs zmx sessions inside a host's places. An
agent that would run in place in a Herdr pane, Rex block, tmux pane or Zellij
pane then runs in a zmx session attached there. So does a demo a host runs in
its places. The session is named and labelled as
[for any launch](#session-names-and-labels).

The agent looks and works as before in its place. From a terminal that host
does not serve, such as over ssh, `shoal attach` and opening the demo attach to
the zmx session. For a personal Rex server they would otherwise select the
block in the Mac app, and a Rex app on another machine still selects the
block. A block of the dedicated Rex server shows in the viewer's terminal from
another machine, whether or not it has a Rex app. Once no zmx client is
attached, as after a detach in the place, attaching from anywhere attaches to
the session.

Shoal inside the session takes the pane or block for its place:

- starts it queues open beside it;
- a restore runs there again, in a new session;
- `close_when_done`, removal and cleanup close the place and its session.

The session also ends with its agent.

The picker marks the space `attached` while the place shows it or another zmx
client is attached. A launch that would nest is refused when zmx is missing or
older than 1.0.1.

The option changes nothing on a terminal no host serves, or inside a zmx
session. Terminal protocols pass through zmx unchanged, so images and
notifications behave as in the host. A host that reads an agent's turn from its
pane, as Herdr does, sees only zmx there.

## Attach to an agent

Run `shoal attach s12` or omit the space to choose interactively.
Use `--session NAME` to select a session. The picker favors sessions
showing the agent and can also find a shell left after failed setup.

The session view marks attached zmx clients, open Rex sessions and
the focused Herdr tab. Herdr does not count individual clients.

### When a second zmx client ignores a key

With zmx 1.0.2, the first client keeps control when another terminal
attaches. A [nested session](#nested-zmx-sessions) can already have a client
in a Rex block. Typing a letter transfers control and sends the letter to
the program. A mouse drag, a plain arrow key or Ctrl+X alone can have no
effect.

If nano ignores Ctrl+X, press Page Up and then Ctrl+X. Page Up transfers
control without editing the buffer. If you edited the buffer, nano asks
whether to save it before returning to the session.

### When one selection copies text more than once

When Claude Code or Codex copies a selection through the terminal, zmx
sends the clipboard request (OSC 52) to every attached terminal. A remote
Shoal CLI viewer ignores these writes while its terminal reports that it
lacks focus. A direct zmx client or a viewer without focus reports can still
write to the same clipboard on the same mouse release.

In Ghostty, hold Shift while dragging to select visible text locally,
even when another zmx client controls the session. With
`copy-on-select = clipboard`, Ghostty copies the text once on release.
If automatic copying is off, use Ghostty's Copy command.

To keep using the application's selection, detach the other zmx client
with Ctrl-\ in that window. To keep both clients attached on Linux, you
can launch the passive viewer in a separate Ghostty instance with
`ghostty --gtk-single-instance=false --clipboard-write=deny`. That instance
ignores clipboard write requests from every program it displays.

### Places without a zmx session

An agent running in a Herdr pane counts as a session named after its tab.
Attaching focuses the tab. From a terminal outside Herdr, it attaches a Herdr
client to the tab's Herdr session. Inside another Herdr session, it is
refused.

A space without a worktree running in the Happy app, or in a terminal no host
serves, has no session. Attaching says where it runs instead. An agent
launched over ACP has no session either; attaching shows its
[conversation](#attach-to-an-acp-agent).

### Wake and restore on attach

Attaching requests an immediate wake regardless of rank or capacity.
It reuses a waiting wrapper or pending launch. With no session left,
Shoal can restore a saved terminal agent as `shoal resume --now` does.
[Manual sleep](sleep.md#shoal-sleep) still requires `--undo`.

For a workspace without an agent, use [`--in`](#start-a-workspaces-own-agent).
For Happy, open the app. [ACP attach](#attach-to-an-acp-agent) shows
the conversation and leaves a stopped agent stopped.

If a [worktree change](workspaces.md#the-agent-in-the-new-place) moves the
agent, attach waits for the next session and follows it.

### Attach on another machine

`shoal attach <target>` can name a space that another machine of the network
runs, by its number or ID. That machine then runs the same attach for you, on a
terminal of your terminal's size and `TERM`. It wakes or restores the agent and
picks a session there, which `--session` may name. It draws its picker on that
terminal, which yours shows in raw mode.

Every key goes to that machine, so the host's own detach key, such as zmx's
Ctrl-\, detaches. A resize follows too.

A zmx, tmux, Zellij or Herdr session takes a client of its host on that
terminal. For tmux, Zellij and Herdr, the client switches the session's window
or tab for its other clients, as an attach from a terminal outside it does.

A block of that machine's dedicated Rex server shows in your terminal, as
[on that machine](terminals.md#rex). Its server stays private to that machine.
A block of a personal Rex server is selected in your own Rex app, which
connects to that machine's Rex server under the label your machine's Rex
reports. Your terminal gets its shell back. When your app does not connect
there, the attach is refused, naming the address to add in Rex. Without a Rex
app here, the refusal says to open Rex.

When the link drops, that machine hangs up the terminal, so its client
detaches and the session keeps running. Your terminal says so on one line and
attaches again to the same session, without a second wake or restore. It keeps
trying until Ctrl-C, which exits non-zero. A machine that is offline at the
start fails the attach at once, naming the machine.

The attach exits as the one on that machine does. A space's process is refused
it, as on this machine. An app attaches the same way through `shoal-client`,
without a Rex app of its own.

## Stop and resume

Use `shoal resume 3` after an exit or explicit stop. An agent stopped for a
daemon shutdown returns automatically. Use `shoal attach 3` or
`shoal queue start 3` to wake a restore waiting for activity.

A stopped agent's space keeps its links, files, alerts, threads, children and
`TMPDIR`. Its undecided approvals pass up the tree.

## AI tools

Shoal includes Claude Code and Codex, and these tools:

- [opencode](https://opencode.ai), launched over [ACP](#acp-agents) as
  `opencode acp`;
- [pi](https://github.com/badlogic/pi-mono), launched as `pi`, which takes the
  prompt as its first argument;
- [Grok Build](https://docs.x.ai/build/overview), launched over
  [ACP](#acp-agents) as `grok agent stdio`.

Each starts with `--agent <name>` once its executable is on `PATH`.

An
[`[agents.profiles.<name>]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
table in global or repository config adds another AI tool, such as `droid`.
`--agent droid` then starts it, as in `shoal start --in 3 --agent droid`. The
picker and completion offer only AI tools.

`enabled = false` turns a tool's agents off:

- the picker and completion leave the tool out;
- its launches and reviews are refused;
- a stopped agent's restore waits until the tool is on again.

Turning a tool off stops no running agent, and that agent's wrapper may still
restart it in place.

A `base` makes a tool a launch profile of another. For example, a profile runs
Claude on its own claude.ai login while `claude` keeps going through a
[proxy](#retrying-proxy).

## Model and effort

`--model` and `--effort` on `shoal start`, `contribute` and `review request`
override the [configured model and effort](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
for one launch.

A terminal tool receives the values through its `model_args` and
`effort_args`, and an [ACP agent](#resume-fork-and-model) through its session's
config options:

- Claude Code gets `--model` and `--effort`. Shoal also sets
  `CLAUDE_CODE_EFFORT_LEVEL` to the same effort, since that variable otherwise
  overrides the flag.
- Codex gets `-m` and `-c model_reasoning_effort="<effort>"`.

Set `effort` once for every compatible agent and override it by profile.

```toml
[agents]
default = "codex"
effort = "high"
retry = true

[agents.profiles.codex]
model = "gpt-5.5"

[agents.profiles.claude]
model = "opus"
effort = "xhigh"

[agents.profiles.claude-work]
base = "claude"
```

Codex uses `high`. Claude and `claude-work` use `xhigh`, even if you change
`agents.default`. Shoal skips shared model and effort values independently
when the launcher lacks a template. A value you request or set on a profile
or its bases requires the corresponding template.

A Happy session's agent, such as `happy-claude`, takes the values through the
tool it starts. That tool's `model` and `effort` fill in what nothing else
sets.

A restored, resumed or moved agent runs with the values it started with. Its
execution in its space's `usage` section and its recovery records show them. A
`resume_command` gets them before its `--`. An agent whose tool no longer has
the templates for them is not restored until it has them again.

A desktop app takes neither value.

## Agent tiers

`[agents] ranking` lists tiers of profiles, best first. A tier is a profile or
a list of profiles of equal standing.

```toml
[agents]
ranking = [["claude-work", "codex"], "sonnet"]
```

A launch without `--agent` takes the highest tier with an available profile.
Within that tier it takes the profile with the fewest agents running or
starting on this machine. A profile is unavailable while:

- its last launch on this machine failed, until one of its launches starts;
- a usage limit holds the key it would send, as
  [upstream limits](#upstream-limits) say.

A short rate limit, an overloaded API or a server error leaves a profile
available, and the turn retry handles it. A launch whose start forks a
session or names `--model` chooses only among the profiles of its first
choice's harness, the AI tool at the end of their bases.

The queue chooses again on each pass until the launch starts. A launch that a
usage limit holds thus moves to another profile once one is available, and
launches spread across a tier as they start. When no profile of the tiers is
available, the launch keeps its choice and waits for the limit that holds it.

`--agent X` starts on X. A profile outside the tiers starts only through
`--agent`. Without a ranking, `agents.default` is the one tier.

A mode's `[modes.<name>.agents]` overrides `ranking`, `switch` and
`switch_after_minutes` for the mode's spaces. A space's own settings override
the mode's, and a child never inherits its parent's:

```sh
shoal start --issue 42 --agent-tier claude-work,codex --agent-tier sonnet
shoal set s12 --agent-tier codex --agent-switch harness
shoal set s12 --agent-defaults    # Back to the mode's
```

`--agent-tier` takes a comma-separated tier, repeated for each tier, best
first. A start's settings become the space's once its agent starts.

### Avoid an agent family

A family groups the profiles you count as the same agent. A profile's family
is its harness unless it, or a base, sets one. For example, count a Claude
model that runs behind another harness as Claude:

```toml
[agents.profiles.claude-proxied]
base = "codex"
family = "claude"
```

A space that avoids a family takes that family's profiles last within each
tier. An avoided profile still comes before a lower tier, and the space never
waits for another one: when no other profile of the tier is available, it
takes the avoided one.

- `--agent-avoid FAMILY` on `shoal start` and `shoal set` avoids a family,
  repeated for more. `shoal set --agent-defaults` drops it with the space's
  other agent settings.
- `avoid_parent_family = true` in `[modes.<name>.agents]` avoids the family of
  the parent space's agent, which runs there or ran last. The
  [`review` mode](modes.md#the-review-mode) sets it, so Codex reviews Claude
  Code's work and Claude Code reviews Codex's when one tier holds both. A
  top-level space, or one whose parent is on another machine, avoids nothing
  this way. Neither does a start that names a `--model` without `--agent`,
  since the model fits only one harness.

Shoal reads the families when an agent launches or switches, so an agent that
runs keeps its profile when they change.

### Switch when a profile runs out

An agent switches to another profile only when it has a turn to run: its turn
failed on a usage limit, or an alert from the user or another agent woke it
while its profile's usage limit stood. A usage limit is one the
[proxy](#upstream-limits) reports as exhausted usage, or a rate limit whose
reset lies at least 15 minutes away. A sleeping agent with nothing to do never
switches.

`switch` limits the candidates: `any` takes every profile of the tiers,
`harness` only those of the agent's harness, and `off` none, so the agent
waits as the [turn retry](#turn-retry) does. The candidates come in this
order:

1. the agent's harness in its own tier, which resumes the same session
   under the other profile at once;
2. the other profiles of its tier;
3. each lower tier, the agent's harness first.

Within each kind, the profiles of an
[avoided family](#avoid-an-agent-family) come last.

The second and third kinds switch only when the limit's reset lies further
away than `switch_after_minutes`, or when the user's message waits. An agent
on a profile outside the tiers may take any tier. An agent never switches back
to a higher tier on its own. It switches again only once its new profile runs
out.

A profile of the same harness resumes the session: Shoal copies the session's
files where the other profile keeps its sessions, such as another
`CLAUDE_CONFIG_DIR`, and restores the agent there. Another harness takes the
work over as [`shoal convert --agent`](modes.md#hand-the-work-to-another-tool)
hands it, told why. Either way the switch passes the agent queue as a restore
does, and counts as no influence on a reviewer. Its coordinator gets one
alert, such as
`s12 switched claude-work → claude-personal: usage limit until 2026-12-22 09:00`,
and the space's log records the conversion. `shoal status` shows the profile
each space's agent runs, or ran last; a space of another machine shows it
while its agent runs.

When no candidate may take the agent, a message from the user waits with the
turn retry. You are told which limit the agent waits for and until when, and
the message arrives once the limit lifts.

## Turn retry

Enable [`retry`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
to continue after a failed API turn reported by Claude Code's
`StopFailure` hook or a [proxy](#retrying-proxy) that ends the turn.
Check `shoal view s12/sessions` for a pending retry. JSON exposes
`turn_retry` with the failure, attempt, due time and delivery state.

### Backoff

Retries start after 30 seconds. The delay doubles up to an hour for
rate or usage limits and 15 minutes for overload or server errors.
Each wait varies by ±20%. Switching failure categories resets the delay.
There is no attempt limit.

### Upstream limits

For a proxy with its own upstream and key, wait until 30 seconds after
the [shared limit](queue.md#upstream-limits) ends. A successful probe
or request can lift it early. Another limit can extend it.

### Known resets

A proxy or Claude Code error can supply a reset time within eight days.
Shoal waits until 30 seconds after reset. Item updates and automated
alerts wait with the retry. Alerts from you or another agent wake the
agent after Shoal tries a [profile switch](#switch-when-a-profile-runs-out).
If no profile can take your message, it waits with the retry. Messages
from other agents still get through.

### Continue the turn

When due, an alert starts a new turn in the same conversation and can
wake a sleeping agent. Pending retries survive daemon restarts. A new
turn cancels the retry, as do completion, removal and exit without a
pending restore.

### Turns Shoal does not retry

For disabled retry or a permanent error such as failed authentication,
Shoal sends a `turn_failed` alert to the coordinator or user. Further
failures stay quiet until a turn ends normally.

## Retrying proxy

A tool's
[`proxy`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
sends its tracked agents' API requests through Shoal's retrying proxy. The
proxy forwards them to the `upstream` of a
[`[machine.proxies.<name>]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#proxies)
entry. The built-in `retry` has no upstream, and `none` turns the proxy off.
Claude Code and its launch profiles go through `retry` unless config names
another, and other tools through none.

Only Claude Code, Codex and their launch profiles go through a proxy. A launch
of another tool that names one is refused. A launch profile inherits its
base's `proxy`, and its own replaces it. A profile that takes its own login
off its base's gateway thus sets `proxy = "retry"` or `proxy = "none"`.

Every space's agent goes through the proxy. A desktop app that `shoal open`
hands a space to runs without it.

### Upstreams

Claude Code names `/v1` in each request's path. Codex gets the proxy's URL with
`/v1` as its base URL, as gateways such as CLIProxyAPI, LiteLLM and OpenRouter
serve the OpenAI API.

The proxy forwards each request with the agent's own credentials. With the
proxy's `key`, it sends the upstream that key in their place. An agent on its
own login thus reaches an upstream that wants its own key, such as CLIProxyAPI.

Shoal reads a `key` when the agent starts. A variable that is not set, or a
command that fails or prints nothing, fails the launch. A restore whose proxy
names another key command gives that command a minute.

### Proxies without an upstream

A proxy without `upstream`, such as the built-in `retry`, only adds the
retries. It sends each agent's
requests where they would go without the proxy. Shoal finds that address when
the agent launches, from the environment the agent runs with, its tool's
`env_remove` included:

- Claude Code: the `ANTHROPIC_BASE_URL` of the first of its settings that sets
  one, as it ranks them. It ranks the launch's `--settings` first, then the
  sources its `--setting-sources` enables: the workspace's
  `.claude/settings.local.json`, `.claude/settings.json` and the user's
  settings. Else Shoal takes `ANTHROPIC_BASE_URL` from its environment, else
  `https://api.anthropic.com`.
- Codex on a provider of the user's: that provider's `base_url`.
- Codex on its built-in OpenAI provider: `OPENAI_BASE_URL` when its environment
  sets it. Else `https://api.openai.com/v1` when the `auth.json` under its
  `CODEX_HOME` records an API key, and `https://chatgpt.com/backend-api/codex`
  otherwise, as for a ChatGPT login. A provider of the user's without a
  `base_url` goes there too.

Codex then gets the proxy's URL as its base URL, without `/v1`.

Shoal cannot read a login that Codex keeps in the keyring, with a
`cli_auth_credentials_store` other than `file`. Such a launch fails unless the
URL is named. For the built-in provider, set `OPENAI_BASE_URL` in the tool's
`env`. For a provider of the user's, set its `base_url`.

### Point the agent at the proxy

The agent's wrapper runs one proxy on a loopback port for as long as the agent
runs, and points the agent at it.

Claude Code gets the proxy's URL as `ANTHROPIC_BASE_URL` in the settings Shoal
passes, which win over its own settings and environment. Claude Code takes only
its last `--settings`, so the wrapper merges every one the launch has into one.
These are Shoal's, those forwarded, and those in a configured resume command,
each as JSON or as a file relative to the workspace. The wrapper merges objects
key by key, and lists, such as an event's hooks, one after another. It writes
the result to a file only the user can read, which lasts as long as the proxy.
Tokens in a private settings file thus never reach the command line.

Codex gets the proxy's URL as its provider's `base_url`. For the built-in
OpenAI provider, Shoal supplies a replacement that requires an OpenAI login
only when the proxy has no `key`. Custom providers keep their authentication
settings. Shoal reads the selection as Codex does, from these sources in order:

1. the user's `config.toml`;
2. the `<name>.config.toml` of the profile that `--profile` or its `profile`
   names, or a `[profiles.<name>]` table;
3. each `.codex/config.toml` of a trusted project, from the project's root down
   to the working directory, which `-C` may move; `project_root_markers` finds
   the root, `.git` by default;
4. the `-c` overrides the launch has.

Shoal's own overrides come after the launch's, so they win.

### Proxy access

Any local user can reach a loopback port. Each proxy therefore answers only
requests that carry a key it draws when it starts, in an `x-shoal-proxy-key`
header. The upstream never sees that header.

The access key reaches the agent through its environment, which only its user
can read, never through its command line:

- Claude Code gets it in `ANTHROPIC_CUSTOM_HEADERS`, after any headers it has.
  An `ANTHROPIC_CUSTOM_HEADERS` in Claude's own settings replaces the one Shoal
  sets, and the proxy then refuses its requests.
- Codex's provider names `SHOAL_PROXY_KEY` in its `env_http_headers`.

### What the proxy retries

The proxy retries what the agent would otherwise fail on:

- a rate limit;
- an overloaded or failing upstream;
- an unreachable upstream;
- a stream that reports one of those before any content.

It waits a second at first, doubling up to half a minute. It waits longer when
the upstream asks: as long as its `Retry-After` says, until the reset time its
error names, or until Anthropic's `anthropic-ratelimit-unified-reset`. Shoal
reads that header when `anthropic-ratelimit-unified-status` is `rejected`, which
says the usage limit refused the request.

Once an outage has lasted five minutes, or a reset falls further away than
that, the agent gets the failure. Later requests get theirs at once, until one
succeeds. A failure a retry does not fix, or one after content arrived, reaches
the agent unchanged.

When the proxy gives up on a Codex stream, it ends the stream with a
`response.failed` event. The event carries the upstream's own error, such as a
usage limit and its reset. It ends Codex's turn, where an HTTP failure would
make Codex retry on its own. The wrapper reports that turn for
[turn retry](#turn-retry), which waits out rate and usage limits.

The wrapper reports a request the proxy waits to retry, and the space's
`sessions` section shows it.
After an upgrade changes the daemon's protocol, the wrapper reports it through
the installed release. `--json` gives `proxy_retry` with `failure`, `attempt`
and the Unix-seconds `next_at`.

### Claude Code through a proxy

On a claude.ai login, Claude Code treats a proxy's URL as a gateway. It then
leaves out Remote Control and remote managed settings.

Where the proxy has a `key`, which replaces every request's credentials,
Claude Code needs no login of its own. Its settings then get a placeholder
`ANTHROPIC_AUTH_TOKEN`, so that a machine where it never logged in sends
requests instead of showing its login picker. It gets none when its
environment or settings set `ANTHROPIC_API_KEY` or `ANTHROPIC_AUTH_TOKEN`.

Claude Code keeps its prompt cache for an hour only on a claude.ai login within
its usage limits, and for 5 minutes with an API key or auth token. A proxied
Claude agent therefore gets `ENABLE_PROMPT_CACHING_1H=1`, unless the
environment it runs with sets that variable. A lifetime in
`CLAUDE_CODE_PROMPT_CACHE_TTL` or Claude's `promptCacheTtl` setting still wins.

### Resume commands and restores

A configured `resume_command` gets none of Shoal's hooks. It still gets the
arguments that point it at the proxy, before a `--` or at its end.

An agent its wrapper restores in place, as `shoal restart` or an automatic
restore does, runs through the proxy its restore command was resolved with:

- the same proxy keeps running;
- another upstream or key replaces it, and so does another default address for
  a proxy without an upstream;
- a proxy removed since stops.

## Working directories

[`add_dir`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
gives an agent, fresh or restored, other working directories. A sandbox, or a
setting such as Claude Code's `blockReadsOutsideWorkingDirectories`, then lets
it work there:

- every agent gets each `agents.dirs` entry;
- the agent of a space with a repository gets the repository's workspaces
  directory, which holds the worktrees Shoal makes, the spaces'
  [temporary directories](setup.md#temporary-directories) and the local config;
- a space without a repository gets the workspaces directory of every
  repository registered on its machine, as of its latest launch;
- every space gets its temporary directory, where none of these holds it;
- a space without a repository whose mode, with its `--permission`, does not
  deny `admin`, such as a [configure](config.md#set-up-config) space, also
  gets the global config's directory.

## Gate runs

Claude Code's
[`gate`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
prints its JSON result with Claude's `--json-schema`. It loads no user, project
or local settings. It denies every tool but reading, searching and `git diff`,
`log`, `show` and `blame`. It runs commands in Claude's sandbox, so it stays
read-only whatever those settings allow. Without a sandbox on the machine, such
as bubblewrap on Linux, the run fails.

Codex's gate runs `codex exec` in a read-only sandbox with `--output-schema`.

## Launchers and trust

An agent's launcher is the
[`command`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
of its AI tool. Overriding the `command` of Claude or Codex changes only the
executable or flags. Prompt templates, trust setup and exit alerts still
apply.

Claude Code, Codex and their launch profiles get Shoal's hooks and trust
entries. Other tools do without.

### Sandbox and permissions

Claude and Codex run with their own sandbox and approval settings. Every Codex
launch adds `-c sandbox_workspace_write.network_access=true`, so its commands
reach the daemon's socket.

A Claude Code agent may run the `shoal` commands that report on and finish its
assignment. It may also run `shoal stop --processes` and `--leftovers`, with
or without `--json`. The daemon still limits these commands to its scope.

A workspace agent's Claude settings add an `autoMode.environment` entry, after
Claude Code's own (`"$defaults"`). The entry names the workspace's branch, its
commits and its PR as the agent's own work. Auto mode then lets the agent push
the rebased branch with `git push --force-with-lease`. Auto mode still judges
every command, other pushes included.

A workspace at a commit has no branch and gets no entry, and neither does a
space without a worktree. A branch renamed or created while the agent runs
reaches the entry at the agent's next launch.

### Trusted directories

Before a Claude or Codex launch, Happy's included, Shoal trusts the agent's
directories in the tool's user config:

- the repository's checkout, under which Claude Code looks up each worktree's
  trust;
- the repository's shared workspaces directory;
- a workspace placed outside that directory;
- for Claude, which asks about each, every other directory the launch passes
  with `--add-dir` that none of those covers, such as an `agents.dirs` entry;
- for a space without a repository, `root_dir`.

Shoal creates the user config when it is missing, and keeps its other settings.
When the update fails, Shoal warns and still launches the agent.

### Where a tool keeps its config

Claude's user config is `~/.claude.json`, or `$CLAUDE_CONFIG_DIR/.claude.json`.
Codex CLI and app read `~/.codex/config.toml`, or `$CODEX_HOME/config.toml`.
Trust entries follow these variables. Claude's skills follow
`CLAUDE_CONFIG_DIR`, as [agent skill](install.md#agent-skill) says.

For a tracked agent, a `CLAUDE_CONFIG_DIR` or `CODEX_HOME` in the space's
`[env]` takes precedence over Shoal's environment. One in the tool's
[`env`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
takes precedence over both. A desktop app uses Shoal's environment.

Unsetting a variable does not undo one that the agent's own settings file sets,
such as the `env` of Claude's `settings.json`. A separate `CLAUDE_CONFIG_DIR`
avoids that.

### Remove trust entries

Removing a repository removes its trust entries, whichever client removes it
and also for a [contribution](repo.md#contributions). Shoal removes them from
the default files. It also removes them from each file that the repository's
agents and app handoffs ran with, including one that an inherited
`CLAUDE_CONFIG_DIR` or `CODEX_HOME` names. Other project settings stay, and so
do the entries for `root_dir` and for directories outside the repository.

An entry Shoal cannot change, on removal or a
[move](repo.md#move-repositories-to-a-new-root), stays in place with a
`trust_left` alert. The removal or move still completes.

## Desktop apps

`shoal open` hands a space to a desktop app, in the directory its agent works
in:

- a workspace's worktree;
- the checkout a space without a worktree runs in;
- `root_dir` for a space without a repository.

Without `--app`, it opens the space's
[`app.default`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#desktop-apps),
else the only installed desktop app. On a terminal, it offers a picker when
several are installed.

- `--app codex` and `--app t3` run `codex app <path>` or `t3 app <path>` with
  the arguments after `--`. They keep the launcher's output and exit code.
  T3's app must already be running.
- `--app claude` opens the Claude app through
  `open claude://code/new?folder=<path>`, only on macOS. It takes no arguments
  after `--`. The menu offers it once `/Applications/Claude.app` is installed.

Desktop apps get no agent flags. They have no execution tracking, scope token,
port variables or output default, so automatic cleanup cannot see their
activity.

## Happy sessions

Enable [`agents.profiles.happy.enabled`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
and start with `--agent happy-claude` or `--agent happy-codex`.
Open the session in [Happy](https://github.com/slopus/happy). If Shoal
warns that the daemon state is missing, run `happy daemon start`.
`HAPPY_HOME_DIR` overrides `~/.happy`.

The detached launch reports its execution, PID and log. JSON adds
`happy_session_id` and `happy_daemon_recorded`. The session keeps
Shoal's scope and port variables and remains subject to stop and cleanup.

### The first prompt

Claude accepts a prompt argument. For Happy Codex use `--prompt` and
sign in to Happy first. Shoal uses the machine's login to create a
session on Happy's server and waits up to 90 seconds for it to come
online. If delivery fails, Shoal stops the agent and deletes the remote
session. The workspace remains available for recovery.

## ACP agents

Set [`transport = "acp"`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools)
for an [Agent Client Protocol](https://agentclientprotocol.com/protocol/v1/overview)
v1 tool. For example, `shoal start --agent opencode` launches a detached
agent without a terminal. The launch reports the execution, PID and log.
Use [attach](#attach-to-an-acp-agent) to read and send messages.

### The session

The session starts in the space's directory with enabled [MCP
servers](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#mcp-servers)
and [extra directories](#working-directories) if supported. System text uses the
agent's system prompt when available and otherwise precedes the [first
message](modes.md#how-each-tool-receives-it).

### Updates

Alerts and linked issue or PR activity arrive as prompts between turns.
No watch command is needed. ACP accepts one prompt at a time. If the
agent stops before answering, the updates can return on restore.

### Turns

The agent reports `working` during a prompt, `needs input` while waiting
on a request and `waiting` between prompts. Plan updates set
[progress](progress.md) steps. A refusal alerts the coordinator.
A prompt error ends the turn without automatic retry.

### Permission requests

The tool's own config decides which tool calls ask for permission. The space's
`agent_tool_calls` [permission](modes.md#mode-permissions) decides each call
that asks:

- `direct` picks the request's option that allows the call once.
- `gate` has the [gate](approvals.md#the-gate) decide it.
- `propose` makes an [approval request](approvals.md#approval-requests) that
  names the call's title, kind, input, ID and session. It shows the first
  1000 characters of the input. Approving it picks the option that allows the
  call once, and denying it the option that rejects it. The agent's own
  message of the decision is that option.
- `deny` picks the option that rejects the call.

A request without the option its decision picks gets `cancelled`. A call the
daemon refuses to decide, as it refuses a malformed request, is rejected.
Cancelling the turn withdraws a pending approval request and answers
`cancelled`.

### Elicitations

Each elicitation of a form becomes a `question` thread to the space's
coordinator, named after the form's title or the first line of the agent's
message. A form of one choice offers a button per option. Any other form offers
a [surface](threads.md) with an input per field, a `submit` action and a
`decline` action. Each input checks what the field's schema asks: a number's
minimum and maximum, a text's length, pattern and email format, and how many
options a multi-select takes. The answer becomes the elicitation's response,
and the wrapper resolves the thread as answered. The agent reads nothing else
in the thread, so a reply without an answer gets a post that asks for one. An answer that the form's
schema refuses, such as a fraction for a whole number, declines the request.

The agent's request is declined when the thread is resolved without an answer,
when its turn ends, and when it asks for something other than a form, such as
a URL, or for a field the wrapper cannot check, such as a date. A cancelled turn cancels it. Either withdraws the thread.

### The session file

Shoal writes the conversation under
`<state>/acp-sessions/<space-id>/<session>.jsonl`. Apps follow messages
and tool calls from this file. Reported token counts contribute to usage.
The file remains available while Shoal retains the space or its
[removal record](../design/cleanup.md#removal-records).

### Attach to an ACP agent

`shoal attach` on a space whose agent runs over ACP shows the session's
conversation as text, from the start of its file's last page, then as it
arrives: the prompts, the agent's messages and thinking, each tool call with
the first lines of its input and result, and errors. It starts the restore an
[asleep](sleep.md) agent waits for, as any attach does, and waits for an agent
that has not started its session yet. A stopped agent stays stopped until
`shoal resume`.

Each line you type goes to the space as your message, as
`shoal send <space> --wake` sends it, which reaches the agent as a prompt, as [updates](#updates) do.
Ctrl-D detaches; the agent goes on. An attach from another machine
shows the same conversation there, and shows it again after a lost link.

### Stop and interrupt

`shoal stop` sends `session/cancel`, waits up to 5 seconds for the turn to
end, closes the agent's standard input, then stops it as any agent.
`shoal interrupt` sends `session/cancel` alone, which ends the turn and
leaves the agent running.

### Resume, fork and model

`shoal resume` continues a stopped ACP agent's session through
`session/resume`, else `session/load`, whichever the agent advertises. An
agent that offers neither starts a new session, which is told where the old
session's conversation is.

`shoal start --fork` from an ACP agent, and a conversion that forks, start
from `session/fork`. Shoal refuses `--fork` for an agent that does not
advertise it. A conversion of such an agent starts a new session that is told
how the space changed.

`--model` and `--effort` set the session's config options of the `model` and
`thought_level` categories, matched by the value's ID or name. Shoal ends an
agent that offers no such option, or no such value, and tells its coordinator
which values it offers.

## Agent accounts

[`agents.git_profile`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#agent)
names one of the global [Git profiles](repo.md#git-profiles) for agents' Git
commands.

### Forge requests

Issue and PR changes, and other forge writes Shoal makes for a space, use the
agent account. The agent account is the host's
[`agent_token`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#forges),
with `agent_email` for a Bitbucket API token. Without an `agent_token`, Shoal
refuses the change and names `agent_token`. Set
`agent_token = { same_as = "user_token" }` for agents to make changes with your
login.

Changes you make from a registered checkout use your `user_token`.

Processes inside a space read issues, PRs, reviewers, labels, reactions and
the forge's capabilities as the agent account. On a host without an
`agent_token`, they read with your `user_token`. Anyone else reads with your
own logins.

### Git over HTTPS

Git over HTTPS to a host with an `agent_token` also uses that token, as the
agent account. It does so for tracked agents in spaces, and for the pushes
Shoal runs for them: `shoal pr open` and approved pushes. It covers fetches,
pulls and pushes to every repository of that host.

Their Git settings clear your credential helpers for that host only, and add
Shoal's own. Shoal's helper asks the daemon for the token each time, so a
changed token applies at once. A new host applies from the agent's next start.

Git asks Shoal's helper before its first request to that host. With Git 2.46 or
newer, a login for that host in your `.netrc` thus goes unused. Older Git sends
that login first.

The token stays out of the agent's environment and Git config. Your helpers
neither answer for that host nor save the token. While the daemon cannot
answer, as during a restart, Git on that host fails instead of using your login
or asking for a password.

Your own terminal, `shoal merge` and the daemon's fetches keep your login. A
Git profile that sets `credential.helper`, or a credential helper for the whole
host, takes precedence. SSH remotes never ask a helper.

### The agent Git profile

The agent Git profile reaches tracked agents through Git's `GIT_CONFIG_COUNT`
variables, after any inherited entries. It thus overrides every Git config file
for the agent and its nested commands, in any repository. The worktree's config
and other executions keep their settings.

When the profile sets `user.name` or `user.email`, the agent drops the
inherited `GIT_AUTHOR_*` and `GIT_COMMITTER_*` variables for that field. Push
credentials follow profile settings such as `core.sshCommand`. An undefined
profile fails the launch before the agent starts.

Where the agent's [`push` permission](approvals.md#approval-for-agent-pushes)
at launch is `"propose"` or `"deny"`, the rewrites that hold or refuse its
pushes reach it in a system Git config file instead, which
`GIT_CONFIG_SYSTEM` names.

## Agent secrets

[`[secrets]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#secrets)
gives tracked agents values. A value is written in the config, read from the
environment, or fetched by a command from your secret store. Commands run
without input.

### Environment secrets

A launch reads each secret without `tools` before the agent starts, and adds
its value to the agent's environment. Nested commands inherit it. A command
that fails, prints nothing or prints NUL stops the launch.

### Tool-scoped secrets

A secret with `tools` never enters the agent's environment. The launch puts a
launcher for each listed program first on a private `PATH`. Each run of the
program through that launcher reads the value, a written one from the daemon.
The launcher then runs the next program of that name on `PATH` with the value
set, or fails with the command's error. No file of the launch holds a written
value.

Launchers are cooperative: an absolute program path or a reset `PATH` bypasses
them.

A launcher serves the config of its agent's launch. Once a secret's `value` or
`tools` change, its runs fail until the agent restarts.

Other executions fetch no secrets of their own. Hooks started beneath an agent
drop the inherited values and launchers.

### Secret approval

A tool-scoped secret can set `requires_approval = true` and
`approval_lifetime`, as a [protected resource](approvals.md#resource-approvals)
does. An environment secret cannot, because Shoal fetches it before the agent
can ask.

`shoal catalog secret` lists the configured secrets with their tools and
approval settings, without their values. The agent requests access with
`shoal acquire secrets/NAME --reason ...`, and the user decides with
`shoal approvals`.

Each run of a listed tool in a workspace asks the daemon about every secret it
serves, under the current policy. It fetches a gated value only once the
workspace holds a grant for the secret's current `value` and `tools`.
Otherwise the run fails, naming the pending or denied request, or the `acquire`
command when there is none. A run that cleared `SHOAL_SCOPE_TOKEN` fails too.

`shoal release secrets/NAME` cancels the request or ends a lease grant.

## Agent state

Check `shoal list` to see whether an agent is working, needs input
during a turn or is waiting between turns.

### State hooks

Claude Code and Codex report through [hooks](alerts.md#delivery-hooks),
including on resume. [ACP](#acp-agents) uses the wrapper. Happy sessions
supply no turn reports. An interrupted turn counts as ended, so a
restore does not prompt the agent to continue it.

Shoal's Claude Code hooks need Claude Code 2.1.335 or later. An older version
rejects the `Interrupt` hook and then runs none of Shoal's hooks. Codex has no
hook for an interrupted turn and shows `working` until its next turn ends.
Codex has no hook for a permission prompt, so it reports `working` instead of
`waiting`.

Other tools can call `shoal internal agent-state working` from a hook,
or pass `waiting` or `idle` as appropriate. A JSON event on stdin
with a `session_id`, as Claude Code and Codex hooks pass, names the session to
[resume](load.md#restore-commands). The command reads only that first event, and stops waiting
after two seconds without input.

### Subagents

Claude Code's and Codex's `SubagentStart` and `SubagentStop` hooks report each subagent, by the
`agent_id` the hook event names, through
`shoal internal subagent --integration <name>`. A session that starts, resumes
or clears ends the subagents of the session before.

A tracked agent that is idle while one of its subagents runs counts as working
wherever Shoal decides whether to stop an idle agent, since stopping it ends
the subagent. Such a subagent is, for example, a background agent or a
workflow's. [Overload protection](load.md) and [sleep](sleep.md#idle-sleep)
decide this way. The agent's status still shows `waiting`.

A subagent whose stop never arrives counts until the agent's session starts
again or the agent exits. Once the agent's [proxy](#retrying-proxy) has passed a
request of its subagents in the current session, the subagent counts only
until none has passed for an hour.

### State in lists

`list` and status lines show `working`, `needs input` for `waiting`, or
`waiting` for `idle`, since an idle agent waits for the user or for activity
that [wakes it](alerts.md#wake-an-idle-agent). `list --json` gives
`agent_state` with `state` and the Unix-seconds `since` it began.

A state reported from a tracked execution shows only while that execution runs.
An agent whose process died, such as in a reboot, shows none, and the state ends
with the execution's record. A state reported from outside lasts until the next
report or the space's removal.

Without a worktree, a space's state ends when the space stops or is restored. A
report that arrives while the space is stopped is not recorded.

Each change and each end of a workspace's state is a
[space event](log.md#space-events). Repeating the current state is no change.

Agent state never notifies, records completion or affects cleanup.

### Prompt cache

An idle report that ends a turn starts the agent's prompt cache lifetime. Until
the agent works again, the space's `sessions` section shows `prompt cache` with
when the cache expires. Its JSON adds `prompt_cache_expires_at` in Unix seconds.

The lifetime is the AI tool's
[`prompt_cache_minutes`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ai-tools),
else what the agent's own settings give, else the tool's default. The hook reads
Claude Code's settings from the environment it runs in, which is the agent's
own. The first of these that applies gives Claude Code's lifetime:

1. 5 minutes with `FORCE_PROMPT_CACHING_5M`;
2. `CLAUDE_CODE_PROMPT_CACHE_TTL`;
3. `promptCacheTtl` in its user settings;
4. an hour with `ENABLE_PROMPT_CACHING_1H`;
5. 5 minutes with an API key, an auth token, `apiKeyHelper` or another
   provider, such as Bedrock;
6. an hour on a claude.ai login, which Shoal assumes is within its usage
   limits.

### Reports the daemon misses

A space's own process keeps each report it sends in the state directory until
the daemon answers. A report the daemon does not receive, which the hooks would
discard, stays there, even when the hook's time limit ends the hook first.

The daemon looks for such reports at its start, each time a wrapper reattaches
after a restart, and every 15 seconds. For each, it records an
[alert](alerts.md) that names the space and the error. It then records each
report in the order its hook made them, unless a report made later was recorded
first.

### Who reports

A scoped caller reports only for its own space, which its scope names wherever
it runs. `--space` selects another space for an unscoped caller.

## Terminal status

Where an agent runs in a terminal that reads the
[Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status)
(OSC 7501), such as a Rex block, Shoal reports its space's status there. It
reports on a record of its own, `id=shoal` with `app=shoal` and the space's
name as its title. It leaves the agent's own root record to an agent that
reports itself, as Claude Code does.

Before the agent starts, Shoal asks the terminal whether it reads the
protocol, followed by a device attributes request. A terminal that answers only
that request, such as tmux, zmx or Zellij, receives nothing. Neither does an
agent that runs detached. Input typed during the query, before the agent
starts, may be lost.

The first row that holds decides the report:

| Space | Report | Message |
|---|---|---|
| A [thread](threads.md) of the space waits for the user | `blocked`, `kind=question` | the thread's number and the first line of its latest post |
| An [approval request](approvals.md#approval-requests) of the space waits for the user | `blocked`, `kind=permission` | the request's number and what it asks for |
| The agent's turn failed and Shoal does not [retry](#turn-retry) it | `error` | the failure |
| `shoal done` recorded completion, between the agent's turns | `done` | the summary |
| A [ready mark](completion.md#ready-for-review) stands, between the agent's turns | `done` | the marked item |
| Shoal stopped the agent and brings it back on its own | `idle` | why it stopped |
| The agent's hooks report `working`, for an agent that does not report itself | `working`, with the share of its [steps](progress.md) done | its status line |
| The hooks report `waiting`, likewise | `blocked`, `kind=permission` | |
| The hooks report `idle`, likewise | `idle` | |
| Nothing above | `clear` | |

A thread or request that a coordinating agent holds blocks nothing. The report
changes as the space does.

The wrapper reports the agent's exit itself, also while the daemon is away. An
exit with an error replaces the report with `error` and the exit code or
signal. A clean exit clears a report of the hooks' turn.
