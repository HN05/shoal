# Alerts, threads and edits

Use an [alert](../reference/alerts.md) for a one-way notice, a
[thread](../reference/threads.md) for a conversation and an
[approval](permissions.md#approvals) for authority to act. All three
can wake an agent. Keep delivery separate from the state it describes.
For example, announcing a finished task leaves [completion](cleanup.md)
and cleanup unchanged.

## Alerts

### Routing

One alert record serves both user notifications and messages to agents.
Its kind, sender and recipients determine how it travels. Give every kind
one [`Audience`](../../crates/shoal-daemon-base/src/notifications/audience.rs):
the coordinator of the space it is about, this machine, or the user alone.

The alert holds what the sender said: its kind, sender, text, references and
the space it is about. A receipt for each recipient holds what became of it
there: whether it was read, whether it wakes, and its copies of the files. An
alert without a receipt is deleted. Removing an alert first removes its
receipts and delivery IDs. A later operation in the same transaction can
then read receipts or reuse the number safely. A cascade at commit would
leave receipts pointing at a missing alert until commit and could delete
the new alert’s receipts and delivery IDs.

- Route up to the nearest [coordinator](spaces.md#coordinators). When
  that walk ends at the user, deliver only kinds intended for space 0.
  A ready mark already shows in the inbox. Keep upward messages to one
  line so they fit a terminal notification.
- Tell a machine's owner and the agents running on it its
  [news](#machine-news).
- Route a targeted message to the space's own agent. It can contain
  several lines of instructions. If the agent is absent, keep the
  message for its next launch. Routing it to the coordinator instead
  could return the instructions to their author.

### Machine news

An agent can lose its build to its machine's memory pressure, shutdown or
broken runner, whatever its place in the tree. Record a machine's news for
its owner, whom space 0 stands for, and for each agent running there,
wherever their coordinators run. Each hears it once, however many reasons it
has to. The news asks nothing of an agent, so it starts no turn. The one
exception is low disk space, for an agent that can clean its own worktree's
outputs. An agent that read what to run could upgrade the user's Shoal or
resume work that was stopped on purpose. So the news tells only what happened,
and the owner's copy adds what they can do about it.

A protection's stop of an agent, or a disk stop of a space's commands, is an
event of the space and news of the machine. The space's coordinator hears the
event, with how to continue the work. Leave that coordinator and the space's
agent out of the news, which says only what stopped, where and why.

A condition such as memory pressure lasts while readings go on arriving. Keep
whom Shoal told of it, by condition and cause, until it clears, so repeated
readings, a restart or another route add no notice. An agent that starts
meanwhile still hears of it. Clear it only on evidence that it ended: a
missing reading ends nothing, and a reading at the threshold's edge must not
end and begin it in turn.

Keep the news in the machine's [log](../reference/log.md) in the same
transaction. The log holds it for whoever follows the machine from
elsewhere, and for an agent whose inbox is full: the oldest unread news gives
way there, so it never keeps out an alert that needs the agent.

Read which agents run before a stop of the machine's work, which leaves none
to tell. The news then waits for each agent's next launch. A space that went
to another machine is left out.

An event of one space, such as its start without a seed's outputs, is no news
of the machine. Neither is what the hub learns about another member, since the
agents beside the hub don't run there. Both go to the user.

### In the caller's transaction

Capture tracked agents from memory before the write. Then use
`send_up_in` to walk the tree and record the alert in the transaction
that makes the change. A coordinator acting in a space without its own
agent is the sender of an agent event. Route past that coordinator even
across machines.

Other subsystems use `notify_in` for Shoal notifications. Use
`send_up_alerted` when the writer decides whether space 0 should
receive the alert. Both return the wakes to perform after commit and
whether to notify followers of the user's alerts. To find the recipient
of a daemon event without sending anything, use `daemon_event_receiver`.

To tell one space's own agent, use `tell_space_in`. It returns nothing when
that space takes no alert, so the caller decides who hears it instead.

Record local delivery in the recipient's queue or in space 0. For a
remote party, commit an [outbox event](hub.md#pending-daemon-notices).
Only after commit should the daemon wake agents or followers and the hub
forward events and file records. Use the same path for thread posts.
A remote recipient needs the switch reminder only in a workspace.

The writers that route, decide and withdraw an approval request record its
notice in the same transaction. A routing queues the alert for a decider on
this machine and records an event for a decider on another one. A request
that space 0 holds becomes the user's notice, which names the request's key,
so that its withdrawal retracts it. A decider here that refuses the alert
gives the request back to the user in that write. So does a decider on
another machine while this one joined no network. When the decider's machine
refuses the event, the hub returns the event's hand back to this machine. The
transaction that takes it gives the request back to the user, unless the
request was decided, withdrawn or routed elsewhere meanwhile. A store failure
there leaves the hand back for the hub to send again.

A repeated announcement reads the request again and announces it only while
it still waits for the same decider. A decision tells the requester, except
where the requester's command waits for the decision itself. A withdrawal
retracts the user's unread notice. Without one, it tells the decider, or else
the user. The gate, the permission checks and the walk up the tree run before
the write, under the announcement claim, so the write does no I/O.

### A refused alert and a failed transaction

Check the recipient and unread limits before writing. A space that is
gone, being removed or unable to take the whole batch can refuse an
alert. Handle that outcome according to the sender's intent.

| Source | On refusal |
| --- | --- |
| Explicit send | Return the reason to the sender |
| Thread post | Keep the post and log the delivery problem |
| Upward notice intended for the user | Fall back to space 0 |
| Other remote notice | Log the refusal at the hub |

A store error rolls back the originating write as well. Treating it as
a refusal would let a change commit without a durable delivery record.

### Whether an alert wakes

Give every kind a wake default. A decision or finished review can unblock
work. A routine maintenance notice can ride along with the next turn.
Allow an individual alert to override its default, for example when a
load warning tells the agent how to fix the problem.

Ordinary messages wait unless the sender requests a wake. Thread posts
wake because they invite a reply. When collapsing identical unread
alerts, keep the stronger wake request.

A waiting message could strand an agent with no first turn. Track how
its session opens until the first turn is reported. Include queued
messages in the launch prompt or prompt an empty session if the wrapper
supports it. Leave a terminal that requires user input alone.
See [wake behavior](../reference/alerts.md#wake-the-recipient).

A restored session has the same problem. It idles at an empty prompt, and no
activity of its own carries the messages that waited. The transaction that
starts a queued restore therefore has every unread message from the user or
an agent wake the recipient, so terminal and ACP agents open with them by the
usual wake rules. Shoal's own routine notices still wait. Doing this when the
message is sent instead would restore every sleeping agent for it. A message
sent from the resume until the restored agent's first turn wakes it as it is
sent, since the transaction may already have run.

### Alerts stay in the terminal

The CLI shows the user's alerts once, unless asked to keep them unread. It shows
them on request, in a picker, or as a followed stream that raises the terminal's
own notifications (OSC 9). An overview only counts them. Shoal has no desktop
or push delivery of its own.

A machine filter selects the recording machine before the daemon limits
the list or delivers a batch to a follower. It uses the same local records
and hub copies as `m2/a`. The sender and the space the alert describes
can both move without changing which machine recorded the alert.

A completion summary travels with the completion notice. Longer
results belong in [attached files](#attached-files).

### Withdrawal

The sender may withdraw an alert from each recipient that has not read it.
Whoever read it keeps it: deleting it would not unsay it, and a correction
does. Withdrawal deletes the unread receipts, and the alert with the last one.

### Collapsing and retention

A recipient's identical unread alerts collapse into one until read, repeated
polled conflicts among them. An alert to a set takes the place of the
identical one a member has, so that one number still withdraws it for all.

Each cleanup sweep deletes the user's alerts, read or unread, once they are
older than the retention period. An alert left unread that long no longer
concerns the user, and an unread count that only grows hides the new ones.
[Limits and
retention](../reference/alerts.md#limits-and-retention) says which setting
applies.

An alert's holders are its sender and its recipient, as a
[thread's](#thread-lifetime) are. A space-sent alert records the sending
space as the space it is about. Removing a space leaves its alerts in place,
so a restore brings them back. Forgetting a space that sent or received an
alert, at the end of the space's restore window, deletes that space's receipt,
or the receipts of what it sent, unless the other party is a space a restore
may still bring back. An alert to the user stays for the retention period
instead.

Scoped processes read the user's alerts only as their `notifications`
permission allows.

### The agent-exit hook

`hooks.post_agent_exit` shows user integrations a tracked agent's exit, beside
its alert. [The agent-exit hook](../reference/completion.md#the-agent-exit-hook)
says when it runs. A failed hook raises an alert. It changes neither the exit's
result nor completion.

### Alerts on a hub

On machines joined to a [hub](hub.md), the user's alerts are one set. The
machine that records an alert keeps it. That machine stays the alert's
authority, also for collapsing, retention and withdrawal.

Every machine shows every machine's alerts. Each names the machine that keeps
it. Lists order alerts by when they were recorded rather than by number, and a
followed stream keeps its place in each machine's order of recording.

Reading or clearing another machine's alert goes to the hub, or waits for the
link while it is down. The hub's copy takes the change at once. The hub passes
it to the alert's machine, while connected or in the answer to its next report.
The copy keeps the change until that machine reports doing the same, so no
report sent meanwhile undoes it.

A clear covers exactly the alerts the clearing machine knew of. Alerts an
offline machine records after it stay. A read or a clear names each alert by
its number and its place in its machine's order, so one that arrives after
the hub gave the number to a newer alert leaves that alert alone.

Withdrawing an alert goes to its machine, found by its number among the
unread copies.
A sender that moved since thus still finds it. While that machine is offline,
the withdrawal fails at once and names it: a withdrawal that waited could remove
an alert after the user read it.

A space's alerts are listed by the machine that has the space, and each
listed alert names that machine. The read marks after the listing, and a
withdrawal picked from it, go to that machine alone. Once the space has moved,
that machine refuses them instead of passing them on. The machine it moved to
places its alerts in an order of its own, so an alert there can share the
number and place the list showed.

### Alerts to many agents

An alert goes to many agents through a [set](cli.md#sets) of spaces, such as
`s.//s` or `r12/s:-done`, rather than through flags of its own, so the
selector names exactly whom it reaches and the sender filters by state. The
CLI resolves the set and lists its members before it asks, and the request
names each member, so the alert reaches the spaces the sender confirmed. The
daemon checks the sender's scope for each member, and a member it refuses
leaves the others their alert.

The members receive one alert with one number, so the sender withdraws it
without a list of numbers. A set that names a space without an agent holds the
alert there for an agent that starts, as one space does.

Members on another machine read a copy of the alert, which their machine keeps
under the same number. The sender's machine owns the alert:

- It waits for the hub to confirm the number before it sends a copy, since
  a copy cannot be renumbered with it. When the hub does not answer in time,
  it refuses those members.
- It records the machine and a delivery ID before it sends the copy. A
  request that fails may still have arrived, so a withdrawal also asks that
  machine.
- A withdrawal names the copy by its delivery ID, not its number, which the
  hub may have given to another alert since. A withdrawal can overtake its copy,
  such as one the hub still holds for a machine that just reconnected, so a
  machine remembers the deliveries withdrawn there and drops a copy that comes
  after. [`set_alerts.qnt`](../../crates/shoal-coordination/specs/set_alerts.qnt)
  checks these orders.
- The hub holds a copy and its withdrawal for a machine that is offline. The
  withdrawal may wait, unlike one of a single recipient's alert: it takes back
  only what nobody read by the time it arrives, and the command says which
  machine it waits for. The sender hears of each member that a held copy did
  not reach.
- A machine records a copy with all its recipients at once, so once none of
  them has it unread, none will. The machine then returns the copy: it tells
  the owner who read it, and tries again until the owner or the hub has taken
  that. Until then the owner keeps the alert, whatever its age, so its sender
  can still withdraw it.
- A held copy that never gets recorded, as when it expires at the hub, is never
  returned. The sender hears of it, and the owner keeps the alert until the
  sender withdraws it.
- The owner keeps an alert that waits for a machine even after it forgets the
  space that sent it. A member there may still have it unread, and its number
  must name no other alert until then. It cannot tell such an alert from one
  whose held copy was never recorded, so one that its sender left without
  withdrawing stays until that machine leaves the network.
- A machine that leaves the network returns nothing either. The owner checks
  every hour, and at each withdrawal, for machines the hub no longer lists, and
  stops waiting for them. A hub that cannot be asked releases none.

A withdrawal run on a machine that keeps only a copy goes to the owner. The
owner sends no files to other machines, whose agents could not read them, so
an alert with files is refused for members there.

A workspace being removed takes no alert. Removal decides from the alerts the
workspace has and deletes them with it.

An alert to a space without a worktree goes the way the user's own messages to
it go. Its files are the space's.

### Files sent with an alert

The daemon copies an alert's files from paths the CLI checked. It copies them
into the repository directory beside its workspaces, for two reasons:

- Agents get that directory as a working directory, so a sandboxed agent reads
  the files there without a prompt.
- A copy in the worktree would be an untracked file that holds up cleanup.

A copy outlives its alert, since the agent's transcript keeps its path. A copy
is named by the alert and the files' contents. An identical alert with the same
files thus still collapses.

## Delivery to agents

### Deliver once the agent can read

Use the main agent's tool and prompt hooks to push alerts and item
activity. A subagent's context never reaches the main agent. Supersede
a running watch when a hook delivers its updates so the two paths cannot
both consume them.

Batch bursts such as several approval decisions by waiting for a quiet
interval. Bound the wait so continuous input cannot starve delivery.
An explicit alert list bypasses settling.

Never block a delivery hook on cleanup or an item write. The client
discards late hook output, so leave busy items for a later delivery.
See [delivery hooks](../reference/alerts.md#delivery-hooks).

### Waking an idle agent

Claude Code also runs a background hook after a turn ends, normally (`Stop`) or
on an API error (`StopFailure`). It waits for the next update and wakes the
idle agent with it through `asyncRewake`.

The hook tries a failed wait again instead of exiting. A hook that ends leaves
the idle agent with no wait until its next turn. Its waits outlast a daemon
restart, including the time before the next daemon listens and knows the
agent's scope.

The hook exits with Claude Code's process. Claude Code runs hooks outside its
process group, so stopping the agent would otherwise leave the hook behind.

The daemon logs how a wake hook's wait ends without updates. The hook reports
the reasons only it sees, such as its agent's exit or a signal. A missed wake
can thus be traced.

### Wake prompts

Codex has no hook that can start a turn. Its tracked wrapper therefore types a
prompt with the updates into the place it runs in, where its host types into
its places. It does so once Codex is idle with updates, at most once per idle
stretch. A restore of an agent stopped between turns opens with the same
prompt, once the alerts that wait for it settle. Either way, the turn carries
what started it, even when the prompt's hook fails or finds the alerts still
settling.

A new session of an agent whose prompt hook acknowledges them opens the same
way: its first message ends with the wake prompt of the alerts that wait for
it, so a message sent while the agent waited in the queue starts its first
turn. Item activity stays out, since the launch's registration restarts the
space's watches from what its items hold.

The prompt's hook acknowledges the updates. It is the one place that reports
the turn before acknowledging, so an idle stop cannot take updates that a
turn never read. It leaves out what the prompt carried, by the entry text both
render, and delivers the rest. An update the hook fails to acknowledge comes
again with a later delivery, which repeats it rather than losing it.

A wrapper can [reattach](execution.md#reattachment) to a daemon that refuses
its other requests after an upgrade. The wrapper then runs the installed
Shoal to wait for updates or for the agent to take them. The wrapper keeps
the phase of the wait so an upgrade after submission cannot prompt twice.
Dropping the wait ends the helper when the agent exits.

Such a wrapper cannot read the updates its prompt would carry, so the daemon
leaves its wait unanswered. When a wake falls due, it
[replaces the wrapper](agent-lifecycle.md#wrapper-upgrades), and the agent takes
the updates from its new one.

The space log records a wrapper's failed wake attempt with its error. The
agent owns the terminal, so the user may never see the wrapper's stderr. A wait
that a daemon restart cut off is no failure: the client asks the next daemon
again, as for its other waits. That daemon may refuse the scope until the
wrapper reattaches, so only a refusal that outlasts a restart is a failure.

One failure alerts nobody, since the wrapper tries again. Once updates have
waited five minutes after a failure, the coordinator gets one alert for the idle
stretch, naming the command that recovers the agent and saying when that stops
work the agent left running. None goes out while a restart is recorded or the
user may be typing to the agent, which that command would interrupt. The failure
is stored with the turn state, so a daemon restart keeps it and the next turn
clears it. A wrapper that keeps failing reports again every five minutes, so a
failure in a later idle stretch is known too. The log keeps one entry for each
idle stretch. An outdated wrapper may report nothing, so the sweep that cannot
replace it records the failure.

An outdated wrapper of an ACP agent may also never report the end of a turn. An
older release loses the report, and a tool call whose permission request the
daemon refuses keeps the turn open. The daemon cannot tell either from a turn
that goes on, so it neither stops the agent nor counts it as idle. It alerts the
coordinator once for that wrapper, when updates have waited five minutes.

Claude Code's wake hook does not run after an interrupted turn. Its wrapper
prompts it the same way while it idles after one, and at once while it idles at
the empty prompt it opened its session at, where no turn has ended to start the
hook. A launch with a first message is left to that message's prompt hook, so
the agent is not prompted twice for the same alerts. The wrapper also prompts it
once no wait for its updates has run for three minutes. That is longer than the
hook waits between attempts, and an idle agent whose hook ended for any reason
would otherwise wait for the user.

### Prompts to ACP agents

An ACP agent has neither hooks nor a terminal. Its wrapper, its ACP client,
sends its updates as prompts instead: the text a delivery hook gives, from the
same daemon source. ACP v1 delivers nothing mid-turn, so the wrapper waits for
the wake that a wake prompt waits for: an idle agent with updates. It reports
the woken turn before it sends the prompt, as the wake hook does.

No hook reports the agent's turns, so the wrapper tries each report until a
daemon answers, through the installed Shoal once an upgraded daemon refuses it.
A daemon that missed the end of a turn would count the agent as working and
never wake it.

ACP v1 also takes one prompt at a time. The wrapper thus sends prompts one
after another, so updates that arrive during a turn wait for its end and go
together in the next prompt. A turn retry, an alert like any other, reaches the
agent the same way.

### Idle wakes

A missed wake, a needless question or a restore can still leave an agent idle
with work outstanding. A mode's `idle_wake_minutes` backs the wakes up. An
alert wakes an agent idle that long, and again after each further period
without backoff. The alert reaches the agent through the same delivery as any
update. The daemon tells idleness by the state the agent's hooks report rather
than by separate detection.

An agent that legitimately waits says so with
[`shoal sleep`](agent-lifecycle.md#timers-and-shoal-sleep). A done space is
never woken. Of the built-in modes, only `worker` sets `idle_wake_minutes`,
since the modes without a worktree wait for the user by design.

### What Shoal types into a terminal

Besides the wake prompt, Shoal types only two things into an agent's terminal:
the interrupt key that `shoal interrupt` sends, and the fixed prompt
with which `shoal resume` continues the interrupted turn. The daemon never
types. Shoal appends the prompts to anything typed but not yet sent.

The wake prompt carries alert and forge text inside a bracketed paste. It
drops every control character but newlines and tabs, so no text can end the
paste and type keys.

The terminal Codex integration trusts only the hooks Shoal generates for
that launch. It computes each session flag key and hash from the same groups
it passes to Codex. This binds trust to the local command even after a move.
Shoal passes only the hashes as a session override so Codex keeps the user's
enablement choices. Shoal never answers a hook review prompt.

## Threads

A thread has two sides, opener and holder. Keep the current parties
separate from the history of who spoke for them. Forwarding changes who
can act for a side while preserving earlier participants' ability to
reply. The machine that numbers the thread stores it even if its holder
runs elsewhere. A thread goes with the space it is numbered in when that
space [moves](moves.md#threads) to another machine.

### Kinds and outcomes

Validate outcomes against the kind. A question can be answered, a request
can be accepted as done and a [review finding](reviews.md) has its own
outcomes. All kinds allow withdrawal or duplication. Only Shoal sets
`closed`. Check that the resolver can read the duplicate's target on
its owning machine before accepting it.

### Opening and posting

Opening an empty thread reserves a number without notifying anyone or
preventing cleanup. For a post, check [participation](../../crates/shoal-coordination/src/threads/parties.rs)
separately from visibility. A pending review also holds its posts back
from the holder until submission.

Derive the turn from posts made for a side. A participant who speaks
for neither side links the thread but cannot offer or answer a surface
or change whose turn it is. Editors show the outcome after resolution.
For an open thread they show `working` when the holder has switched to
it, otherwise `queued` after an opener post or `waiting` after a holder
post.

Queue delivery with the post. Notify the other side and any current
party someone spoke for. A participant's post reaches both sides.
A waiting client resumes after the same post across upgrades and marks
the reply's alert read when it prints it.

Keep post identity stable through amendments so replies still point to
the right place. Only authors can amend their text. Reactions are
idempotent per party, post and reaction. Neither change sends a new
alert because the original post may already have prompted action.

### Surfaces

A post's text is Markdown. A post may also offer a surface: an interface to
pick or fill in, described in [A2UI](https://a2ui.org). Apps render a surface
natively, and the terminal and agents read it as text. A surface is the only way
a post offers something to pick. `--choice` is shorthand for a standard one.

Shoal pins one A2UI version, 1.0. It vendors the version's schema and records
the version on each surface. Moving to a later version is an ordinary change,
whose store migration rewrites the stored surfaces.

A surface is one `createSurface` message that carries its components and data
model, never a stream of messages. It never changes once posted: an agent shows
new state with a new post.

A surface uses only the components of A2UI's basic catalog, so every app
renders every surface. Its images name files attached to the post. Code and
edits stay on the post as `--code` and `--edits`, which Shoal follows as
code moves, and entities stay in its text as
[references](#entity-references).

The daemon checks a surface when its post arrives, and refuses one it cannot
render, naming what is wrong. [Surfaces](../reference/threads.md#surfaces) lists
the checks.

### Answers

An answer is a post that names an action of a surface: the event of one of its
buttons. It gives values for the inputs the action's context binds. Shoal never
reads an answer from text.

Only the other side answers, as for a reply, never a participant. Only the
latest surface a side posted takes actions. An answer to an older one is
refused, naming the current one.

The answer records the action's whole context: the values given, and the data
model's for the rest. It is the event an app's renderer would send.

### Forwarding

The current party of either side forwards its role. The holder forwards its
own; a coordinator that takes over its child's question forwards the opener's.
A role goes down, to a space the forwarder's scope reaches, or up, to its
coordinator, which may be space 0. It never goes to the other side's party.

The new party reads what came before and receives the posts from then on.
Earlier parties still post, but no longer forward or resolve.

The forwarder stays linked unless it unlinks, since passing a question on rarely
ends its interest in the answer.

A forward is a post that names the new party, with its note as text. The
thread's history thus shows who took part. A forward does not count as an
answer.

A new party numbers the thread in its own space as it joins, and no number
changes. The thread's waiting follows its opener. The holder and the linked
spaces hear who opens it now. A forward moves no thread between machines, so an
opener's role goes only to a space of the thread's machine.

### Inviting

A party in a thread invites spaces it reads, or the user, as participants. A
participant needs no role: it posts on neither side's turn and hears every
post, as a space that linked the thread does. An invite links the thread for
each invited party, which then numbers it.

An invite is a post that names the invited parties, with its note as text, so
the thread shows why each joined. The alert that wakes each invited party
quotes the note, since that is where the party learns of it. A reviewer
invites the user into a finding this way, with a note that names the plan the
finding questions. A thread links only its own machine's spaces, so an invite
of a space elsewhere is refused.

### Resolving

The opener resolves its thread. The holder resolves a thread Shoal opened. The
user may resolve any thread. `--undo` reopens a resolved thread.

Withdrawing takes back the holder's unread alerts of the thread, so nobody is
asked to decide what no longer matters. A holder that read or answered any
post of the thread hears of the withdrawal, since it may already work on the
request. The other side
hears of any other resolution once it has heard of the thread.

A holder's resolve of a reviewer's blocker that disputes it only proposes the
outcome, until the reviewer or the user agrees, as
[reviews](reviews.md#a-disputed-blocker-needs-the-reviewers-agreement) say.

### Reading and linking

A space took part in a thread as the space the thread is numbered in, or as
its opener or holder, now or earlier. A space reads a thread that a space it
reads took part in, as its
[`read_any_space`](permissions.md#reaching-any-space) permission allows. A
space that reads a thread may link it to receive its new posts. Reading
delivers nothing.

### Waiting threads

A thread waits while it is open and its last post from a side came from the
opener's. A waiting thread keeps the space that opened it from unattended
cleanup, since an agent waits on it. It also ranks that space's queued work
after the holder's. The inbox lists the threads whose turn is the user's.

### Completion and removal

`done` closes every open thread the space opened or holds, on any machine,
since finished work waits on no answer. It tells an opener other
than the space that the holder finished. Removing a space does the same.
A move ends the space on one machine without ending its work, so it closes
nothing.

`done --undo` and a restore reopen the threads closed for that cause, without
Shoal's closing posts. A thread something resolved since stays resolved. A
thread a removal closed reopens once every space it involves is back: the
space it was opened in, its opener, its holder and the removed space.

### Thread lifetime

A thread's holders are the spaces this machine keeps that number it, its
current holder and opener where they are spaces of another machine, and the
user once the user opened, held or posted in it. A thread with someone left to
talk to stays. This machine tells a space of another machine by having neither
a record nor a removal record of it, as it does a space it forgot, so a thread
whose opener this machine forgot may wait for the forget of its last space
here.

A removal that leaves a thread one holder or none schedules its removal for
the end of the restore window. When Shoal forgets the removed space, it
deletes the thread with its posts and the edits made for it. A restore before
then, or a space that joins the thread meanwhile, keeps the thread. A thread
also waits while another space that numbers it is removed but restorable, so
the last restore window decides.

A hold keeps a thread whatever its holders, while a space still numbers it. A
thread that no space numbers can no longer be selected, so it goes once the
last restore window ends. `shoal acquire hold s3/t2` places the caller's hold,
and `shoal release hold s3/t2` releases it. A space that places a hold numbers
the thread from then on and so becomes one of its holders. A release deletes
nothing: the thread stays until a removal of a space that numbers it leaves it
one holder or none. Only a removal decides: this machine does not count the
parties on other machines, so a release cannot tell whether they remain.
A space's hold stays while the space is removed but restorable, so a restore
brings it back, and goes when Shoal forgets the space. A review holds the threads of its
findings while it exists. The review goes with its workspace, so the findings
outlast a reviewer that was removed before the work it reviewed. `shoal view`
lists a thread's holds.

## References

A post's references are what it points at: entities its text names, and
places in code. An alert's references are the entities its message names.
`shoal-protocol`'s `Reference` type holds either target, so a client reads
a post's references in one list.

### Entity references

A post's or an alert's text names an entity with a selector between double
brackets: `[[t5]]`, `[[r12/pr42]]`, `[[s3/s:-done]]` or `[[pr.]]`. Bare text,
a selector inside Markdown code and one a backslash escapes, as
`\[[pr42]]`, is never a reference, so a writer can still quote the syntax.
`shoal-selectors` parses them.

Shoal resolves the references when the text is written, through
`shoal-resolver` in the writer's context: `t5` is the writer's space's thread,
and `.` the writer's space. The user's space is the workspace whose worktree
holds their working directory, which the CLI sends with the text, as for the
user's other selectors. A reference to one entity that names none, or
whose entity cannot be read, such as a PR its forge does not have, refuses
the post or the alert, as an unknown or misspelled selector does. A set keeps
its first 20 members of that moment, counts the rest and keeps its selector.
A set without an owner, such as `pr`, keeps the writer's repository or space
as its owner. A reference never follows later changes.

Each entity keeps its whole selector, its kind, its name, its state when the
text was written and its URL, if it has one. A post or review of an issue or
PR has no status line, so it keeps its kind and the issue's or PR's URL. A
thread also keeps the number each space that numbered it then gives it. Each
reader gets the references beside the text in its own numbering: `pr42` for a
reader in that repository, else `r12/pr42`, and a thread by the reader's own
number where its space numbers the thread. A thread's reader gets them when it reads the
thread, and an alert's recipient when it reads the alert. An alert that
quotes several posts, such as one that brings a forwarded or invited party
into a thread, writes each quoted reference by its whole selector, so two
writers' `[[t5]]` stay two threads. It escapes a quoted post's brackets
that name nothing, such as those of a post recorded without resolving its
references, so a quoted reference by the same whole selector cannot give
them its entity. Everything else an alert writes around the texts it quotes,
such as thread names, authors, surfaces and hints, has its brackets escaped
too, and each snippet or edit it shows is a code block of its own, so the
alert holds a reference only where a quoted text does. Two alerts with the
same text but different references are two alerts.

`shoal-protocol` renders a text with its references as plain text, which the
CLI, Quay and the hooks that deliver alerts to agents share: each `[[selector]]`
becomes the selector the reader reads, with what it named, such as
`pr42 (Fix login, open)`, and an escaped one drops its backslash. A reference
to a post or review of an issue or PR is refused when that issue or PR cannot
be read.

A post, note, comment or alert sent to another machine's space, or an alert
passed up to a coordinator there, goes there rendered with whole selectors,
since that machine cannot read the writer's context. The request says it was
written in plain text, so that machine parses no reference in it, even one an
entity's name holds.

Joining and quoting keep each text's code where its writer put it. A text
joined into one line, such as the user's notice of a post or a space's final
message sent up, has its references rendered first, since joining its lines
can change what Markdown reads as code. A quoted post of several lines starts
a block of its own after its author, and one whose backtick pairs with none
ends its paragraph, so the alert's own text cannot make its references code.

A space's final message sent down, or posted in a thread, keeps its first
line's indentation, which can make that line code. A post made from a turn's
final message resolves its references as the turn, when the turn ends. One
that names nothing leaves the post unsent, which Shoal tells the agent.

The forge's comments keep plain text. So do a reviewer's findings, which
Shoal records without resolving their references. Text that Shoal relays
from an agent it runs through ACP, such as a question for the user, is
plain text too, since that agent was never told of references.

### Code references belong to posts

A post may point at code with `--code`: a file or its lines in the worktree of
a space the poster's scope reaches, or of one its space reads. A reference
only reads the worktree.

Code references belong to posts rather than threads. A request about several places,
a reply that points elsewhere and an answer that says where something should go
all attach code mid-conversation. The opening post's references are the
thread's place in code.

A reference points at the worktree's file and does not copy it. It keeps the
file's version as a Git blob, HEAD at the time and a snippet of its lines. The
snippet shows once the code is gone.

### Following code

Shoal follows a reference as its code changes. When a read finds that the file
differs from the version the reference last reached, Shoal diffs that version
against the file now and records where the lines went. It never maps from the
original: many small diffs keep a range exact, where one diff after heavy
editing can misalign it. There is no background pass.

The mapping is a pure function over two texts in `shoal-protocol`. An editor's
language server thus maps a range onto an unsaved buffer as the daemon does
once the buffer is saved.

Git's rename detection finds a file renamed whole. Shoal does not search for
code moved into another file.

### Where versions are kept

The repository keeps the versions under one ref per space. The ref's commit
holds in its tree each blob the space's references keep. A ref per blob would
slow every Git command that lists refs.

The ref leaves out a version the repository no longer has. Git refuses a tree
that names a missing object, so one lost version would otherwise stop the space
from keeping any other, and fail every expiry pass.

As references go with their threads, the expiry pass rewrites the ref. It
prunes the objects as checkpoint expiry does.

## Agents' edits

### Why Shoal records edits

Shoal records the edits of the agents it runs. A thread thus shows the code its
work changed, a review reads per request, and editors read one record, also
after they restart.

Shoal attributes edits itself, and the agent corrects what it cannot tell.
Detecting the writing process instead needs root, or an Apple entitlement on
macOS. Library injection misses the system binaries that shell commands use.

Agents without Shoal's hooks report no tool calls, so they get no record.

### Edits in the checkout

An agent of a space without a worktree works in the repository's checkout,
which the user and every other such space share. Before one of its edit tools
runs, a hook asks the daemon whether the files are in the checkout. The daemon
refuses those and names `shoal worktree add`. A space that adds its worktree
is checked until its agent moves there, which takes the end of its turn and a
setup that succeeds. The space's temporary directory and worktrees inside the
checkout are not part of it.

The hook covers edit tools alone. What a shell command writes shows only once
it has run.

### Edit tools

An edit tool's hook passes the edit. Claude Code's Edit, Write and MultiEdit
pass their structured patch, whose hunks are the agent's. The user editing the
same file meanwhile thus does not confuse the record. A hunk the file no longer
holds where the tool put it is mixed.

### Snapshots

A tool whose payload carries no lines is snapshotted before and after it runs.
Shell commands, Claude Code's NotebookEdit and Codex's `apply_patch` are such
tools. A snapshot is the tree of the worktree's files that Git does not ignore,
without the [untracked files no checkpoint holds](cleanup.md#what-a-checkpoint-holds).
Shoal writes it through a temporary index, as it writes a checkpoint.

After a command, the hook names the untracked files the snapshot newly left
out, each once until a snapshot stops leaving it out, so the agent can add
build output to `.gitignore`. The daemon remembers what it told each agent in
memory only, so after a restart the agent hears of each path once more.

What changed between the two snapshots is the agent's. It is mixed in a file an
editor reported the user edited meanwhile.

Each space keeps one snapshot, which its next edit is diffed against. An edit
tool's version updates it. What changed between the agent's tool calls, such as
the user's edits or a formatter's, is thus someone else's. While one command
runs, every edit is that command's.

### An edit

An edit is one hunk, with its author. Edits are numbered in a sequence of their space's own,
apart from threads and approval requests, so an agent can correct one after its turn.

A generated, binary or large file is one edit without hunks. It counts in no
size and is never asked about.

An edit's lines follow its code through the same mapping references take. They
stay valid once the agent commits the edit.

### Authorship

Most edits belong to no thread, so authorship is its own group of commands:
`shoal edits` lists, claims and unclaims edits. After a command, the hook
lists the mixed edits it left and asks once. Nothing waits on the answer.

### Edits for a thread

The agent says which thread its work is for with `thread switch`. A request can
take several turns, and Shoal cannot infer the thread from the posts it
delivered. A switch lasts until the next one or until the thread is resolved.

Thread alerts remind an agent with a worktree to switch. Without one, it
receives the reply instructions without the reminder. For a remote recipient,
Shoal checks the hub directory after commit. If the directory is unavailable,
Shoal still sends the alert without the reminder.

The daemon of the space whose edits change owns the switch. It asks the
thread's machine to read the thread as the caller. It checks that the thread
is open and the space takes part. When the agent makes edits or asks for the
current thread, the daemon checks the remote selection again. A read shows
no thread if the selected thread has closed, changed identity or stopped
taking that space's edits. Recording an edit clears such a selection in
the same transaction. If the lookup fails, the edits go to no thread and
the selection stays for the next check.

The [switches spec](../../crates/shoal-coordination/specs/switches.qnt)
covers a switch during a remote check. The answer can clear only the
selection it checked. Only a matching selection can receive the edits.
The [replay](states.md#replay) checks the Rust assignment decision against
each commit in the traces.

An edit belongs to at most one thread: an open one its space takes part in, of
any kind.

A thread's history shows an entry per turn and agent between its posts. A
post's alert sums up the edits since the sender's last post. A post may point
at edits as it points at code, which moves nothing between threads.

### Where edits are kept

The machine with the worktree keeps the edits. A local thread has a record
ID on that machine. For a remote thread, the edit's state record keeps the
canonical number, the ID of the space that gave it that number and the thread
ID on that space's machine. Only local IDs enter the local thread index or
keep entries from expiring. A remote assignment appears in the workspace's
edit list. The thread's machine shows only its own edits in the history and
in queries by thread.

Each tool call's edits are one edit entry of the store's
[change log](daemon.md#change-log). The entry holds the call's turn,
execution and commit once, then each file with its kind, size and version,
and each hunk with its number, its lines and the author and thread it was
recorded with. It copies no space's name: the space's record gives it, or
the space's removal while the journal keeps it. A call whose lines would
make the entry too large for the log is split into several entries, in
number order.

An entry never changes, so a block keeps it as written. What changes about
an edit later is its state record, keyed by its space and number: its
author after a claim, its thread after a move, and where following took its
lines. A read merges an edit with its state record, which most edits never
have.

An index record of each entry, by space and range of numbers, finds an edit
by its number without reading the log. It also finds a thread's edits, by
the thread each entry was recorded for and the thread each state record
names. A post points at an edit by its entry and number.

Each index record also names the file versions its entry's edits made. The
space's ref keeps those, with the versions its state records name, so
rewriting the ref reads no entry from the log.

### Expiry

An entry stays while the thread it was recorded for lasts, while a state
record puts one of its edits in a local thread, and while a post points at one of
its edits. Otherwise it expires as checkpoints do, and when this machine
forgets its space. Expiry removes a whole entry, from the log or its block,
with its index record and its edits' state records.

A thread that goes leaves the edits recorded for it, or moved into it, for no
thread, so they expire as any other edit does.

## Posting from the chat

### In-chat posts

An agent posts in its chat with `send <thread> --in-chat`. The turn's final
message, which the `Stop` hook passes, becomes the post. A user talking with
the agent reads the post as the agent wrote it, where a long command line in
the chat is hard to read. A user who is away gets the post where they look.

A prompt the user submits in the chat becomes the user's reply to the post,
carrying its text, since the user answered there. A prompt Shoal submits does
not. Nor does a prompt the agent tool queues itself, such as a background
task's completion: each integration tells those apart.

### Attachment does not tell presence

Shoal cannot tell from a host whether the user is there. zmx counts its own
short-lived probes as clients, and an attach from a connection left open counts
while the user is away. Posts routed by attachment would thus go unanswered.
Agents are therefore not told about attachment, which only orders overload
stops.

### In-chat alerts

`send --in-chat` without a thread makes the turn's final message an alert, for
the same reason. It takes the path every alert takes.

The command resolves and checks the alert's recipients and files when it runs,
so a mistake fails at once. It copies the files when the turn ends, as the
agent left them.

A turn has one mark, a post's or an alert's. A second mark replaces the first
and says so, rather than sending both.

A prompt the user submits during the turn drops an alert mark, since the final
message then answers the user. Shoal tells the agent, which may send it again.
A prompt in the chat marks the space's in-chat alerts to the user read. It
records no reply, since alerts are one-way.

## Numbers

Threads and approval requests share one sequence per space, which their
selectors name with the space: `s3/t2`, `s3/ap4`. Each takes the smallest
number no thread or request of that space holds.

Every space that takes part in a thread numbers it in its own sequence when it
joins: the space it is opened in, its opener and holder, each later holder or
opener a forward gives it to, a participant that posts, and a space that links
it. So `s3/t2` and `s12/t5` can name one thread, and `s12/t` is exactly the
threads space 12 numbers. Output prints the reader's own number, and
elsewhere the canonical one: the number of the space the thread was opened in,
the space the user or Shoal opened it with for theirs. A subscription carries
the canonical number with every party's in `numbers`: its records are keyed by
number, and a subscriber may control several spaces that number one thread. The user numbers no
thread. A space of another machine than the thread's numbers it not, since
its machine keeps its sequence, and reads the canonical number. A machine
reports each thread to the hub under every space of its own that numbers it,
with that space's number, so another machine resolves each of those selectors.

Both kinds share the space's sequence, so a number names one item and says
which space it belongs to. Counting per space keeps the numbers short, because
the user types them.

Inside a space, a bare thread number names one of that space, the common case
for an agent. Elsewhere, and for approval requests, Shoal refuses a bare number
or one of the other kind rather than guessing. It names the form or command to
use. The records keep a separate internal key that is never shown.

A thread keeps each number until that number's space goes, resolved or not. A
late post is thus refused instead of reaching a later thread. A space that
numbers a thread takes part in it for listings, switching and edits, though
posts reach only its opener, holder and the spaces that link it. The thread
itself stays while a space numbers it or the space it was opened in may come
back from a removal record. A wait finds its thread by its space's ID, which a
renumbering of the space leaves alone, then follows the thread itself. The
space that absorbs another's work takes over the threads numbered there and
the roles the absorbed space held. It links the threads the absorbed space
linked and numbers the others it took part in, keeping the number it gave each
already, and the absorbed space's posts there name the copies of their files.

A thread numbers its posts from 1 in the order they arrive, so
`s3/t2/post4` names one post in every party's numbering of the thread. A new
post takes the number after the highest the thread holds. Only Shoal's
closing posts, which a reopen drops, ever leave the thread, so a dropped last
closing post is the only number a later post takes again.

A request that binds a commit and no longer applies stays as outdated until its
workspace goes. Its number is thus never reused, and a decision meant for it
cannot approve a newer commit.

A proposed issue outlives its space. The space's number thus stays reserved
until the last such proposal is decided, keeping the number the user was told.
Core keeps that reservation beside the proposal's record, since the numbering
of spaces reads it.

An agent may withdraw a pending request it no longer needs, as it may a thread.
The request stays as withdrawn on the same terms. A proposed issue is the
exception: it would outlive the workspace, so it goes as a decided proposal
does.

## Attached files

### Retention

[Attachments](../reference/files.md) belong to the space, including
spaces without a worktree. Withdrawing an alert or resolving a thread leaves
its files available. A restored session can refer to any of them, so keep them
under the same retention policy as checkpoints after removal.

Reference files by record. This survives a repository move, avoids
ambiguous names and lets deleted files disappear from messages. Show
local paths to agents. For remote files give the machine and a copy
command with the record ID. A thread reader may have access to that
record alone, so copying by ID must work without listing the space.

### Reading another machine's files

Fail a path request visibly if a fetch fails. Silently dropping a file
could leave a coordinator deciding from an incomplete report. Stream
copies to the caller the same way for local and remote files.

For `files add --from`, route to the source machine. It checks source
read access and destination control, then sends the bytes directly to
the live destination. The caller may be on a third machine. The
destination cannot initiate the read because the caller's machine
vouches only for the original request.

For a local upload or a pasted image, the caller's daemon sends the
bytes to the destination, which checks access. Stage by name to
deduplicate identical uploads. In both paths verify the byte count
before recording the file. A broken stream can end like a complete one.

### Fetched copies

A copy fetched here of another machine's file stays for the same retention
after its fetch or last change. Its age alone decides. This machine cannot
always learn when the source's space goes, and a fetch happens only while that
space exists. An unchanged copy thus never outlives the source's retention,
while a later fetch of a living space's file makes it again. An edit keeps the
copy that long again, since its changes exist nowhere else.

Disk space cleanup deletes fetched copies first, since their source machine
keeps them. It spares a copy the user changed since its fetch and one a fetch
is still writing.

### Owners

Files are keyed by the ID of the space that owns them. The owner is gone when
no space has the ID. A record of its own says how long its files stay. It is
apart from a workspace's removal record, which a disposable workspace lacks.

### Who attached a file

Each attached file records who attached it: the user, or the agent whose
process tree sent the request. It names the agent by two things:

- its execution, which pins the run;
- the session it reported, which outlives a restart or resume and names the
  conversation a client shows the file in.

An agent runs as an execution of its space, with a worktree or without one. A
request forwarded from another machine names the agent its machine vouches
for, since its execution runs there. Like scope, this is cooperative.

### The journal

The journal records each file's record as it is added and deleted. The
writer of each change journals it, as [the journal](daemon.md#journal) says.
The journal carries the owner's ID from the record, because a removed space
has no record left to supply it. Clients showing files follow the journal without polling.

### Titles

A file's optional title rides on its argument as `PATH#TITLE`, the form forge
attachments use for alt text. Attach flags repeat, and a separate title flag
could not say which file it names.

## The crate's boundary

The `Coordination` service sends, routes, reads and withdraws alerts. It keeps
threads with their posts, code references and the edits agents make for
them. It records approval requests and routes each to the party that
decides it. It computes a space's permissions and grants, and resolves the
caller a scope token stands for and the spaces its scope reaches.

The crate's interface reaches what it routes between: the spaces with their
files, the agents and their queue, the hub, the repositories, the
reviews and the links. Confining each request to its caller's scope stays with
the daemon's request dispatch.

### Its records

The crate keeps all it records as record kinds of the store's
[live state](daemon.md#live-state), and no tables of its own. Each record
goes with what it belongs to, such as a post with its thread and a scope
token with its space.

Core keeps each thread's canonical number as a record of its own, since
other schemas' records refer to a thread, and the thread's record goes with
its number. The numbers its other parties give it are records that go with
the thread. A record
that a client names by an ID the store gives, such as a post, takes it from
its kind's sequence, which never gives an ID twice, so an ID a client holds
never names a later record. Threads and approval requests take their
[numbers](#numbers) from their space instead.

A scope token's record is keyed by the token's digest, so the token's text
appears in no key the store prints.
