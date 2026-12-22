# Progress and ready marks

This file covers ready marks, progress, blockers and the progress section of
draft PRs. The [progress reference](../reference/progress.md) says what
`shoal progress` does, and
[Ready for review](../reference/completion.md#ready-for-review) what
`shoal ready` does.

## Ready marks

### What a mark means

A ready mark is the agent's signal that it needs the user before it can go on.
Either its work is ready for review, or it has a decision or answer to ask
them for, as a plan chat does once it has checked its issue. The shared `work`
rule says so, so every built-in mode marks the same way.

A mark is a status signal for integrations, apart from messages and
completion. It never notifies, records completion or changes cleanup.

### What a mark covers

A mark covers a linked issue or PR, or the space when nothing is linked.

A mark carries no commit. It waits for the user, not for a revision, and a
chat's checkout rarely moves. So new commits leave a mark as it was. It lasts
until it is withdrawn, its item is unlinked or the space goes.

Only an open PR whose head on the forge is HEAD takes a mark. A branch that
opens several PRs in turn leaves the merged ones linked, and nobody can review
a PR at a commit it lacks. Marking skips the other PRs with their reasons
instead of failing the rest.

### Marks and draft PRs

Marking a linked draft PR takes it out of draft by default, since forges and
review bots often skip drafts. Withdrawing a mark leaves the PR ready by
default. An agent usually withdraws a mark to push more work that still
needs CI and review.

A failed forge change fails the command and keeps the marks, so the agent can
retry it.

### Mark events and the ready hook

Each mark and withdrawal is a journal event. `hooks.post_ready` runs after
each explicit mark, under the rules of
[the completion hook](cleanup.md#the-completion-hook). A failed hook notifies
and keeps the marks.

### Marks in chats

A chat marks as a workspace does, except that its checkout is not on a PR's
branch. So it marks each linked open PR whatever its head on the forge. Its
marks show it `ready` in lists and the inbox.

### Marks while the agent works

A working agent never waits for the user. So its own `working` state outranks
its space's `ready`, as `needs input` does, and the inbox leaves out the marks
of a space whose agent works.

The mark stays recorded and shows again when the turn ends. A space thus shows
no `ready` while its agent works on the user's reply, and the agent need not
mark itself again.

## Progress

### What progress is

Progress is where a space's agent is in its work, beside its turn. It is a
status line in the agent's own words and the steps of its plan.

Progress outlives the agent until the space goes, so a finished space shows
where its work ended. Like [agent state](agents.md#agent-state), it never
notifies. Coordinators read it on demand.

### Steps from plan tools

Agents already keep their steps in their plan tools. So Shoal reads the steps
through `PostToolUse` hooks instead of asking agents to report them.

Each integration only turns its hook event into a change, and the daemon keeps
the list. A tool that writes the whole plan replaces the steps. A task tool
changes one task by its ID. Agents without a plan hook set the steps from a
task list.

### Progress events

Each change of progress is a journal event of the space. The journal keeps
them as it keeps turn states, since plan tools change progress as often.

## Blockers

### What a blocker is

A blocker is part of progress: it says why the work does not move. It sits on
the space or on one step. It names a space, an issue, a PR or a CI run, with a
one-line reason.

Threads and approval requests already cover waiting for a person, so nothing
else blocks.

### How agents set blockers

The hooks of plan tools cannot carry blockers, so agents set them with
`shoal progress`. A step's blocker follows the step by its tool's key, or by
its name when the tool gives none. The blocker goes when the step goes.

A plan tool that writes the whole list, such as `TodoWrite`, gives no keys,
so a renamed step would read as one dropped and one new. Agents rename steps
to record corrections, and a blocker lost that way can leave the space
unblocked with nothing to restore its agent. So a step renamed in place, in a
plan of as many steps, keeps its blocker: its old name goes, and the step at
its place takes a name the plan lacked. Anything else, such as a step
inserted beside the rename, cannot be told from a replacement, so the
blocker goes.

Neither guess is certain, so the write that changes the plan tells the
agent of each blocker that moved or went, with the command that undoes it.
A blocker that went starts the agent's next turn, since its turn may
otherwise end with the space unblocked. A blocker that moved waits for the
next turn or update.

A space is blocked while it has a blocker of its own, or while every open step
has one.

### Blockers stay in Shoal

A space's blockers are one person's local waits, such as a CI run, another
space or an agent's reason. So they hold back the space's agent and show in
Shoal: in `shoal list`, in status lines, in the `blocker` section and, with
`[pr] progress`, in
[the progress section](#progress-in-draft-prs) of the space's own draft PRs.
They write nothing to an issue, neither a dependency nor a line of its body:
a shared issue would otherwise carry one person's waits, and a space with
several assigned issues would have to say which one each blocker concerns.

The forge records the order of issues through
[issue blockers](#issue-blockers) instead. A space blocker lifts through
Shoal, as `shoal progress --remove-blocker` and `shoal done` lift it, or when
its item clears. No edit on the forge lifts it.

### Editing space blockers

[Removing unfinished work](queue.md#blockers) leaves its ID in progress.
A restore follows that ID again. A coordinator can release or replace the
wait in one edit, even after Shoal reuses the removed space's number.

The owner combines progress blockers with the non-setup waits of the
queued or failed launch. Each target appears once by kind and stable ID
or URL. A queued agent names the space it opens as soon as the queue
knows that space. The same rule applies to a chat that opens later.

`shoal set` resolves items in the target space's repository. The owner
checks each removal against the original set, removes every matching
source and records additions in progress. A step keeps its own blockers.
The agent's space-level progress operations use the same edit. The owner
orders edits with admission through the queue claim and checks progress
again when claiming a waiting preparation.

The owner commits the edit with any name and priority changes. It journals
the individual edits and the final progress together. Only a transition
into blocked work records the blocked notice. The same write tells a
running or sleeping agent about external changes, and Shoal wakes the queue
after commit. The notice alone never wakes the agent. The agent can finish
its turn before the ordinary blocked sleep and restore rules apply.

For a [pooled start](hub.md#the-pool), the hub keeps reasons and local
exceptions with the launch. A machine that claims the start applies the
exceptions when it reads the assigned issue again. It transfers them to
progress even if every blocker has cleared. It keeps each reason only
while the launch still waits for that target. The machine journals those
blockers and the resulting progress in the same transaction.

### Local exceptions to issue dependencies

Progress keeps the URLs of issue dependencies the space ignores. The blocker
poll applies those exceptions in its write transaction, after the forge
lookups. It reads the current launch there too. Otherwise a poll that began
before a local removal could put the dependency back. The exception belongs
to the space and travels with its progress, even when no blockers remain.
Adding the item explicitly creates a local wait with its own reason.

### Issue blockers

Planned work carries its order on the forge, where every machine and every
person sees it. So an agent records that one issue blocks another on the
issue itself, with `shoal issue edit` and `shoal issue open`. The blocker
outlives the space that recorded it.

An [implementing mode](modes.md#implementing-an-issue) waits when it has
assigned issues and every one has an open blocker. The launch checks the
forge directly. The blocker poll uses the latest watch observations and
checks the blocking items alongside the local blockers. A failed lookup
keeps a known wait. A cleared assignment lets work continue on that issue.

The progress record keeps these waits by assigned issue, separate from the
blockers the agent controls. The waits survive restarts and
[machine handovers](hub.md#hand-over). The destination restores the links
before the waits so a poll cannot mistake a partial list of assignments
for the work the agent has left.
A local blocker can name the same item independently. Either source can
keep the space blocked. A change tells the agent which issues are waiting
or that issue dependencies no longer hold it. The usual
[blocked sleep and restore](#a-blocked-agent) rules apply.

An issue blocker is a dependency where the forge records one. Elsewhere it is
a line of the issue's "Blocked by" section, as
[Blockers in bodies](#blockers-in-bodies) says. Changes to one issue's
dependencies hold the issue's `issue_dependencies`
[claim](daemon.md#claims), which a watch's poll reads as Shoal's own change
under way.

A change of an issue's blockers counts as the acting space's own edit of the
issue, so only other spaces' watches report it.

No permission governs an issue's blockers, as none governs `issue edit`: the
issue is of the space's own repository. Any issue or PR may block it, except
the issue itself. Cycles are the forge's to refuse.

### Blockers in bodies

Where no dependency can record an issue blocker, such as a PR on GitHub or a
repository with dependencies turned off, the issue still shows it. It becomes
a line of a "Blocked by" section that Shoal owns at the end of the issue's
body, as it owns [the progress section of draft PRs](#the-section-belongs-to-shoal).
The line names the item by its URL, which the forge links. A record that no
space owns backs the line, keyed by the identities of the issue and its
blocker, so each rewrite keeps it. An issue launch reads the lines of the
section alongside the forge's dependencies, so a line holds the agent on any
machine of the network.

Deleting a line drops its record, as removing a dependency on the forge
drops that: whoever deleted it decided the work may go on. A record notes
whether a section Shoal wrote showed its line, and only such a line reads as
deleted. Shoal writes a section from every record of the issue, so a write
could put back a line the user just deleted. It therefore leaves out each
line a section showed that the body lacks, and the blocker check drops its
record.

The blocking issue or PR gets a "Blocks" section that names the blocked
issue, since no dependency shows it there. Shoal writes it only on items of
the blocked issue's repository, since agents change no other repository's
items. The section is a notice: the blocked issue's section is the one that
decides, so editing it changes nothing. Shoal posts no comment, which would
notify every watcher of the item on each change.

A change of an issue's blockers queues the items whose sections it changes,
in its own transaction, so a crash leaves no section stale. A background
writer edits each item at most once a minute and writes its latest sections
in the end, as for draft PRs. An item a change queues again while its write
runs stays queued. A write and the check that reads a section hold the
item's `blocker_sections` [claim](daemon.md#claims), so no write lands
between the check's read and its forgetting. A watch's poll reads the claim
as Shoal's own change under way, and Shoal records each edit as every
space's own. Each rewrite of a body through Shoal, a section's or an agent's
edit, holds the item's `item_body` claim from its read to its write, so none
loses another's.

Each machine writes the lines of its own records, so a space of another
machine of the network that changes the same issue's blockers rewrites the
section with its own. Where one does, deleting a line there drops no record
of this machine, since a line that is gone may be one that machine left out.

### When a blocker clears

One resolver serves [queued launches](queue.md) and spaces. Each poll looks
up each forge blocker once, and each blocking run's workflow on the default
branch once. A space blocker clears as admission decides it for a launch. The
same poll reads the body of each issue whose section shows a line Shoal wrote
once, to find the lines someone deleted.
[When a blocker clears](../reference/progress.md#when-a-blocker-clears) says
what clears each kind.

A CI run blocker also clears once a later run of its workflow on the default
branch passes. A merge that fixes a broken default branch thus releases every
agent it blocked, without anyone touching them.

### Blocked notices

Becoming blocked is the one blocker event that notifies. It goes the way a
`done` notice goes, so a coordinator learns of it once.

### A blocked agent

A blocker holds back the agent's own work, not its answers to the spaces below
it, its coordinator or the user. So once its turn ends, Shoal stops it as an
[idle stop](agent-lifecycle.md#idle-sleep) does, and its restore is due once
nothing blocks the space or an alert that wakes the agent is unread. Such an
alert is a thread post, a message from the user or the coordinator, the
agent's own `shoal sleep` timer, or a ready mark, completion or blocked notice
of a space below. A chat comes back the same way, through its automatic
restore.

Activity on the agent's own issues and PRs restores no blocked agent. Holding
it back is what a blocker is for: a blocker on a broken default branch keeps
every red CI run from waking the agents it blocks. That activity arrives with
the next restore something else causes. The user releases a blocked agent
through its blockers instead.

Shoal's reminder that an agent has stayed idle restores no blocked agent
either. It asks the agent to continue its work, which a blocker holds back, so
it would only restore the agent once a period to stop it again.

An agent an alert restores stays blocked. Its first message names what still
blocks it and how to drop a blocker that no longer applies. Once its turn ends
with the space still blocked, Shoal stops it again as a blocked stop, so a
conversation with a space below takes one restore per turn.

The user's engagement holds a blocked stop back. An agent the user is
[engaged](agent-lifecycle.md#interaction) with, such as one they woke to read
it, waits for them as an idle agent they are engaged with does, and then
stops. Stopping it at once would put it to sleep while the user reads it. A
turn whose wait passes without the user ends their engagement, so the next
turns stop at once again.

An idle agent in a blocked space stops only once no waking alert is unread
for it, Shoal's own notices included. A restored agent reports itself idle
before its first prompt delivers its alerts, and a stop in between would only
restore it again. An unread waking alert starts an idle agent's next turn
anyway.

Whether a blocked stop's restore is due, and whether an idle agent in a
blocked space stops, are pure decisions over whether the space is blocked and
whether a waking alert is unread. Whether the agent stops also takes whether
an engaged user's wait still runs.

`shoal done` removes the blockers and cancels the restore.

## Progress in draft PRs

### The section belongs to Shoal

With `[pr] progress` on, an open draft PR the space opened or was assigned
shows the space's progress. The progress fills a section at the end of the
PR's body, which belongs to Shoal.

The daemon writes the section through the forge edits it makes for the
space's other changes. It records each edit as its own, so the watch does not
report it back. It limits how often it edits a PR and always writes the
latest progress in the end, as
[Progress in draft PRs](../reference/progress.md#progress-in-draft-prs) says.

### The section follows the draft state

The section follows the PR's draft state, not its ready mark. A draft is the
work in progress. Reviewers read a PR out of draft, and they read its
description, not a live plan.

Each update reads the PR. It writes the section to a draft and removes it from
any other PR. So a PR takes the same path whether it leaves draft through
`shoal ready`, `shoal pr edit` or the forge, which Shoal's own edits and the
background poll report.

### Why it is opt-in

A status line written for `shoal list` reads as noise in a description written
for reviewers. So only someone who follows agents on the forge, and opens their
PRs as drafts, turns it on.
