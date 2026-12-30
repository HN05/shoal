# Alerts

Use `shoal send` for a one-way notice. To collect a reply, open a
[thread](threads.md). From a workspace or chat, omit the destination
to reach your coordinator or name the space that needs the message.

```sh
shoal send "Tests pass"
shoal send "Crash on launch" --attach shot.png
shoal send s12 --body-file plan.md
shoal send s12 "Stop the dev server" --wake
```

[Check delivery](#output) after sending. You can
[withdraw](#withdraw-an-alert) an unread alert or send a correction
after it has been read.

## Wake the recipient

| Situation | What to expect |
| --- | --- |
| Ordinary message | Arrives with the next tool call or turn |
| `--wake` | Starts an idle agent's turn or restores one sleeping for updates |
| Agent awaiting its first turn | Becomes part of the first prompt when Shoal can prompt the agent |
| Agent you [resume](load.md#shoal-resume) | Starts its turn with the messages people and agents sent it since it stopped |
| Thread post | Wakes the other side automatically |

Use `--wake` if waiting for the next turn would stall work, for example
when another agent holds a port you need. Claude Code, Codex and ACP
agents can receive a first prompt even if you sent the message while
they were queued.

Shoal wakes agents for decisions, reviews, completed commands, failures
and removed blockers. Routine notices such as cache cleanup or a moved
blocker wait. A load warning wakes the agent if it names a remedy the
agent can apply.

## Send up

From a space, `shoal send` without a space first sends the alert up. It goes to
the space's [coordinator](create.md#coordinators): the agent of the nearest
space above with one, on this machine or another [joined machine](network.md), or
else the user.

An alert sent up is one line of at most 512 bytes, without control
characters.

## Send down

From your terminal, omit the destination to pick a space. For a group,
use a [set](../design/cli.md#sets) such as `s.//s` for descendants or
`r12/s:-done` for unfinished spaces in repository 12. Shoal takes the
membership at selection time, excludes the sender and spaces outside
scope, then lists the recipients and asks for confirmation. Check the
selection before using `--yes`, which is required without a terminal.

An alert sent down is at most 8 KiB. It may hold newlines and tabs, but no
other control characters.

Queued, stopped and reconnecting agents receive messages when they
next run. A space without an agent keeps the alert for a future agent.
Offline machines receive messages on reconnect. See [wake behavior](#wake-the-recipient)
for when Shoal can start a turn.

A set receives one alert with one number. Its recipients are the set's
members when you send it, and each reads it on its own. Files attached to it
reach only the members on this machine.

If a member refuses delivery or disappears, the command exits 1 and lists the
affected spaces under `refused` or `missing`. Check those lists before
retrying. Other members still receive the message.

## Reference entities

An alert's text names entities with `[[selector]]`, as a
[post's](threads.md#reference-entities) does. Shoal resolves each reference
when the alert is sent, and refuses the alert when a reference to one entity
names none. The recipient reads each reference in its own numbering, and
`--json` lists them as the alert's `references`. In an alert that quotes
posts, such as a forward's, each reference's `written` is the key its text
holds: the whole selector, followed by `~2`, `~3` and so on for each other
snapshot by that selector. An alert to a space on another machine arrives with
its references already in plain text.

## Attach files

`--attach FILE` sends a file of at most 100 MiB with the alert. Repeat it for
up to 20 files. An alert may be its files alone.

Shoal copies each file as an [attached file](files.md). An alert sent down
attaches it to the recipient's space. An alert sent up attaches it to the
sender's space, and the coordinating agent receives it with the alert.

## Output

The command prints the alert's number and where the alert went: to the user,
to the coordinating agent, or to the spaces it reached. It groups those spaces
by when their agents receive the alert:

- `now`: the agent runs connected;
- `on_start`: the agent receives it once it next runs;
- `without_agent`: the space has no agent, and the alert waits for one to start
  there.

Check whether the output says the message wakes the agent or waits
for its next activity. A connected agent can still have a waiting
message.

With `--json`, each group lists its spaces, each with its `number`, `id`,
`name` and `worktree`, whether it has one, and `wakes: true` when the alert
wakes the space's agent. `refused` lists the spaces that refused the alert,
each with its `number`, `id`, `name`, `worktree` and `error`.

## Withdraw an alert

The sender withdraws an alert by its number until it is read:
`shoal alert withdraw <number>`. An alert to a set is withdrawn for every
member that has not read it, on every machine. The command lists the spaces it
took the alert back from and those that had read it. It fails once every
recipient has read the alert.

`--space` withdraws the alert only for that space, on the joined machine that
has it. On a terminal, Ctrl-W in the `alert list` picker withdraws an alert you
sent for the recipient of its row.

A machine that is offline withdraws its members' alert once it connects, and
the command names it. If a machine fails to withdraw the alert, the command
says so and exits 1. Run it again to retry. A machine that left the network
keeps its copy, and the alert no longer waits for it.

On the machines of a [network](network.md), alert numbers come from one sequence.
Once every recipient has read an alert, or it is withdrawn, its number is
given again seven days later, the smallest free number first. An alert numbered while its
machine could not reach the hub may take a new number once it can. The sending
space's agent hears of the new number while the alert is unread.

## Send the final message

`--in-chat` makes the final message of the agent's current turn the alert. The
agent writes the alert in its conversation, where the user reads it as written,
and it still reaches its recipients. It takes no text and no `--body-file`.

`--in-chat` takes a space or a set first, `--attach` and `--wake` as a plain
alert does. The command resolves and checks them at once. It prints whom the alert
goes to, as `mark` with `--json`. A turn has one mark, a post's or an alert's,
as [threads](threads.md) says, so the command also prints the mark it
replaced, as `replaced`. An alert's `to` has a `kind`:

- `user`;
- `coordinator`;
- `coordinator_on_another_machine`;
- `space`;
- `spaces`, with each member.

When the turn ends, Shoal sends the final message the way `shoal send "<text>"`
sends text: as one line up, or as lines down, each shortened to fit. It
attaches the files as they are then. The alert gets its number then, which the
sender's [`shoal log`](log.md) names. A turn without a final message sends
that the agent wrote in its chat.

A prompt the user submits during the turn drops the alert. The agent's next
delivery then says the alert was not sent. It says the same, with why, when a
marked post or alert fails to send at the end of the turn. A prompt in a chat
also marks read the user's unread alerts that the chat sent with `--in-chat`.

## Shoal's alerts

Shoal sends its own alerts, each naming the space it concerns. It sends the
user what the user would otherwise miss:

- a resource or simulator request that found no capacity, naming the
  workspaces that hold the pool;
- a preferred port in use;
- a tracked agent's stop or exit that needs someone, as
  [Agent stops and exits](#agent-stops-and-exits) says;
- an agent's failed [turn-state report](agents.md#agent-state);
- [agent queue](queue.md) starts and failures;
- the [machine's news](#machine-news);
- workspaces it removed or retained on its own through PR, merge or idle
  cleanup, and automatic cleanup that starts failing;
- a workspace config file it ignores, and a directory whose file access
  stalled;
- when the daemon starts or reloads its config: a missing tool on its `PATH`,
  a `root_dir` it cannot write, a checkout with `core.bare` set, or a global
  rule that repeats Shoal's guidance.

It sends a space's agent answers, approval decisions, reviews, idle wakes and
the news of the machine it runs on. [Wake the recipient](#wake-the-recipient) says which of them
start the agent's next turn.

An event about a space with a coordinating agent goes to that agent instead of
the user. Shoal records no alert for `shoal run` commands or for a `shoal rm`
you run.

### Machine news

You and every agent running on a machine hear what happens to the machine:

- memory, disk or CPU load near a protection's limit, each agent that a
  protection stopped, and the commands that disk protection stopped;
- caches, kept files and build outputs removed for disk space;
- its shutdown, its daemon's stop and the spaces it handed over;
- a [sleep inhibitor](machine.md#sleep-inhibitor) that failed;
- failures of its [runner](ci.md#runner) and of a
  [cache warming](setup.md#warmed-caches);
- CI jobs that Shoal [cut off](ci.md#cut-off-by-sleep-or-shutdown) there;
- a failed update, and a version the [hub](network.md) doesn't take.

Each of you hears of a lasting condition, such as memory pressure or low disk
space, once until it clears, as does an agent that starts meanwhile. This news
starts no agent's turn, except a disk warning for an agent whose worktree has
build outputs to clean. Where there is something for you to do, such as an
upgrade to run, only your copy says so. `shoal log` outside a space keeps the
news as `machine_news`.

### Agent stops and exits

An agent's stop or exit alerts its coordinator only when it needs it. The space's [log](log.md) records every stop and exit as
`agent_stopped` or `agent_exited`, and `shoal list` shows an asleep agent with
why and what wakes it.

A stop alerts when:

- the agent stopped idle and nothing its space waits on will restore it. A space
  waits on a `shoal sleep` timer, a turn retry, a `shoal run` command that
  outlived the stop, an open PR or unfinished CI run it watches, the
  [runs of its own merge](links.md#merge-runs), a thread it opened that waits
  for its holder, a request that waits for a decision, and a space below it, on
  any machine of the network, whose agent runs or waits in the agent queue. A
  space below without an agent of its own passes the activity of what it watches
  up, which counts too. The alert says that nothing will restore the agent.
- the agent stopped idle without a turn since its restore, though the restore
  had something to start one with: a message, another update or an unfinished
  turn. The alert says that it started no turn, whatever its space waits on.
- protection stopped the agent in a turn, for memory or disk space.
- the agent has no automatic restore, such as when the store could not record
  its stop.

A stop alerts once the agent's wrapper reports that the agent paused, so a
stop that never reaches the agent alerts no one. A stop for a turn retry, for
a blocked space or by `shoal restart` alerts no one. A blocked space's notice already told its coordinator.

An exit alerts with its code, or with a note to run `shoal stop` when it left
processes behind or disconnected, and counts OOM kills. A chat's clean exit
alerts no one, since the user saw it end.

Once the space is done, no stop or exit alerts. Nor does an end that
cleanup's removal of the space, or of a space above it, asked for, whether
the agent ended for that stop or exited before the stop reached it, since
cleanup announces the removal itself. The end of an agent that a `shoal rm`
or `shoal cleanup` you run stops still alerts its coordinator.

## List alerts

```sh
shoal alert list --unread --keep-unread
shoal alert list --space s12
shoal alert list --all
shoal alert list --follow
```

Viewing one recipient's alerts marks them read unless you pass
`--keep-unread`. The `--all` view leaves them unread.

`shoal alert list` shows your own alerts: the user's from the user's terminal,
and its own space's from a space's process. `--space` shows those of a space
your scope reaches. `--all` shows those of every recipient you may read.

[`shoal alert list --machine m2`](network.md#inspect-one-machine) prints
the user's alerts recorded on m2, even from inside a space. A scoped caller
needs the `notifications` permission to read them. With `--all`, Shoal
filters the alerts available here for every recipient you can read.
The hub copies only the user's alerts. Shoal filters before applying
`--limit` and marks only the alerts it shows. `--follow` keeps the filter
while m2 is offline and prints new copies when they arrive.

On a terminal, it opens a picker, newest first. Enter prints an alert with its
files. `-p`/`--print`, `--json` or output that is not a terminal lists the
alerts instead, oldest first. The list holds the newest `--limit` alerts,
50 by default, or with `--unread` the oldest unread ones.

### Records

Each row shows the time, number, sender, recipient and text. For an
attachment, use the local path or the [copy command](files.md#copy-files)
printed for a remote file.

In JSON, check `kind`, `sender` (`user`, `space` or `shoal`) and
`recipient` (the destination space, absent for the user). The fields
`space`, `space_id` and `number` identify the sending space or the
space the alert concerns. Each file has an `id`, `space`, `name`,
`title` and either `path` or `machine`.

**`shoal alert clear` deletes the user's alerts, including unread ones.**
On a [hub](#alerts-on-a-hub) this affects multiple machines.

## Follow alerts

`--follow` keeps printing the user's alerts as they arrive. On a terminal, it
also sends each one as an OSC 9 terminal notification. iTerm2, Ghostty,
WezTerm and Kitty show it as a desktop notification, and tmux needs
`allow-passthrough`. Other terminals ignore it.

## Alerts on a hub

On the machines of a [network](network.md), every machine shows the user's alerts
from all of them. While this machine cannot reach the hub, it shows another
machine's alerts as the hub last sent them. Lists order alerts by when they
were recorded.

A row, a followed line and its terminal notification name the machine that
keeps another machine's alert, as `on <machine>` after its sender. `--json`
gives it as `machine`, with its `id` and `name`. Following on several machines
notifies on each machine for an alert still unread when it reaches that
machine.

Reading another machine's alert reads it there too. `alert clear` deletes the
alerts of every machine this one knew of. Each machine deletes its own once it
connects, and keeps those it recorded since. A machine the hub revokes, or that
leaves, takes its alerts with it.

`alert withdraw` finds another machine's alert by its number, such as for a
space that moved since it sent the alert. While that machine is offline, the
withdrawal fails at once, naming the machine and when the hub last saw it.

`alert list --space` for a space on another machine names that machine in
each row. The listing marks its alerts read there, and Ctrl-W in its picker
withdraws there. Both fail once the space has moved to another machine since
the listing; list its alerts again.

## Limits and retention

Identical unread alerts to one recipient collapse into one: conflicts, cleanup
failures and messages, until read. An alert to a set replaces an identical
unread one that a member has. Every agent exit is listed.

A space holds at most 50 unread alerts. They take at most 40 KiB as its agent
receives them, with their files' names and titles. The oldest unread
[machine news](#machine-news) gives way to an alert that doesn't fit; the log
keeps it. A space being removed takes no alerts. Removing a space gives the
user the unread alerts its agent received in the user's place, about the spaces
below it, and marks them read.

A space's alerts, those it sent and those it received, stay while a restore
can bring the space back, so `s12/a` lists them. Once its restore window
ends, Shoal deletes them, except an alert to the user, which stays for the
user's retention, and one whose other party a restore may still bring back.

Shoal drops read alerts older than the newest 500. Every alert for the user,
read or not, expires after
[`[cleanup.restore] retention_days`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup).
The setting comes from the repository of the space the alert is about. For an
alert about no space, or about a chat without a repository, it comes from the
global config.

## Scope

Scoped commands read, clear and follow the user's alerts only as their space's
[`notifications` permission](modes.md#permitted-actions) allows.

## Delivery hooks

Claude Code and Codex agents that Shoal starts register
`shoal internal deliver` for the `PostToolUse` and `UserPromptSubmit` events.
So do their restores, automatic or by `shoal restore`. After the agent's next
tool call or prompt, the hook gives it as additional context:

- its new alerts, each with its kind and sender;
- the activity on its linked issues and PRs that the daemon has queued for the
  next watch;
- the [leftovers](daemon.md#untracked-processes) of its workspace or chat that
  it has not been told about, with their PIDs, commands and running times and
  `shoal stop --leftovers`;
- when its own memory, outside the commands its space runs, rose more than
  2 GiB above what it held at the call's start, as a build or test it ran
  directly makes it, how far, and to run them through
  [`shoal run`](run.md#waiting-for-memory), at most once an hour per space.

A delivery through the hook replaces a running watch in the workspace, which
ends with `superseded: true`. A watch ends early for an alert that
[wakes](#wake-the-recipient), and delivers those that wait with its next
updates. A subagent's tool call, which the hook input
names as a subagent's, delivers nothing.

On a [wake prompt](#wake-prompts), the hook leaves out the updates the prompt
carries and acknowledges them with the rest.

On a prompt, the hook reports the agent `working` before it delivers, as the
[wake hook](#wake-an-idle-agent) does, since the state hook that reports it
too may run later. A stop of the agent that came first leaves the delivery
unread for its restore instead.

Activity queued while cleanup or another item change runs comes with a later
delivery. When the hook has no answer from the daemon within 5 seconds, such as
while the daemon waits to restart with an update, it prints nothing and leaves
the delivery to the next one.

The hook reads the event from stdin and prints nothing when there is nothing
new. Its failures go to stderr and never fail the agent.

When Shoal starts or resumes Codex in a terminal, it trusts its own hooks
for that launch, even after a move. Disabled hooks stay disabled. Codex can
still ask you to review other hooks or a Shoal hook whose command or
identity no longer matches. Shoal saves no hook approvals.

Other agents whose hooks accept Claude Code's
`hookSpecificOutput.additionalContext` output can run the same command. An
[ACP agent](agents.md#updates) receives the same text as a prompt. The rest
rely on `shoal alert list` and `shoal watch`, which Shoal's guidance mentions.

## Wake an idle agent

Claude Code launches also run `shoal internal wake` as a background `Stop` and
`StopFailure` hook with `asyncRewake`. After each turn, including one an API
error ended, it waits up to a week for the next alert or item activity. It
then prints the update and exits 2, and Claude Code starts the idle agent's
next turn with it.

While a [turn retry](agents.md#known-resets) waits for a rate limit's known reset, the hook
waits for the retry's message or an alert from the user or another agent
instead.

No other hook reports the woken turn starting, so the wake hook first reports
the agent `working`. A stop of the agent that came first leaves the update
unread for its restore instead.

The wait outlasts a daemon restart, including its handover to the installed
release after an upgrade, until the agent's wrapper reattaches. The hook tries
a wait that fails otherwise again, after a delay that doubles up to a minute.
A random spread adds up to as much again, so the hooks of a restarted daemon
do not all ask at once, and a lasting failure is tried every one to two
minutes. It prints only the first failure. The daemon's diagnostics record why a wake
hook ends without starting a turn.

The hook's command passes Claude Code's process ID as `--agent "$PPID"`, and
the hook exits with that process.

## Wake prompts

A hook cannot wake Codex. When a Codex in a place of a host that types into its
places reports its turn finished with unread alerts or activity, Shoal types
a prompt that carries them into the session and submits it:

```text
Shoal started this turn with these updates:
New Shoal alerts for this workspace:
- message from the user: Rebase onto main before you push.
New activity on this workspace's issues and PRs:
- https://forge.example/team/repo/pulls/7 [comment]: Comments or reviews changed
```

Each alert shows its kind, its sender and its text, and each item update the
form the delivery hook gives it. The prompt leaves out control characters,
other than newlines and tabs, that a terminal would take as keys. Updates past
16 KiB stay out of it, and a last line counts them.

Shoal does so once until Codex starts another turn. Codex's prompt hook then
acknowledges the updates the prompt carried and delivers the rest. The wrapper
keeps waiting across daemon restarts and upgrades, which the log does not count
as failures. An agent that has idled since before an upgrade that changed the
daemon's protocol restarts instead, and opens with the same prompt.
If a wait or submission fails, the wrapper retries with backoff and reports
the first failure it can to the [space log](log.md#entries). When updates
still wait five minutes later, the space's
[coordinator](create.md#coordinators) gets a `recovery_blocked` alert with the
error and the command that recovers the agent: `shoal restart`, `shoal stop`
and `shoal resume` for an [ACP agent](agents.md#acp-agents), or `shoal attach`
for an agent Shoal cannot resume. The alert says when that command stops work
the agent still runs, and waits while you may be typing to the agent. An agent
that Shoal cannot restart after such an upgrade alerts the same way. So does an
ACP agent that was in a turn during the upgrade, once updates have waited five
minutes, since Shoal may not see that turn end. The turn may still go on, so
look at the agent before you stop it.

Claude Code's wake hook does not follow a turn `shoal interrupt` ended.
Shoal wakes such a Claude Code the same way while it idles after one, and at
once while it idles at the empty prompt its session opened at. It also
does while Claude Code idles with updates after no wait for them has run for
three minutes, as when its wake hook has ended.

Shoal appends the wake prompt to any text typed but not yet sent, and submits
both.

A restored agent that stopped between turns opens with the same prompt while
updates wait for it. The restore first waits for unread alerts to
[settle](#settle-alerts).

## Chats

A chat registers the same alert and [turn-state](agents.md#agent-state) hooks,
and for Claude Code the wake hook. A chat's agent runs outside any workspace
scope. Its hooks and `shoal alert list` deliver the chat's alerts about the
workspaces it [coordinates](create.md#coordinators), and those Shoal sends it for the user.
An idle Codex chat receives a [wake prompt](#wake-prompts) like a workspace.

## Settle alerts

The hooks, `shoal watch` and the wake prompt hold a workspace's or chat's
unread alerts until none has arrived for
[`[alerts] settle_seconds`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#alerts).
They hold them at most six times as long after the first. A run of alerts, such
as several approval decisions, then reaches the agent in one delivery.
`shoal alert list` shows them at once. A `settle_seconds` of 0 delivers each
alert as it arrives.
