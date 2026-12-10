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

A space is blocked while it has a blocker of its own, or while every open step
has one.

### Blockers on the forge

People who follow work on the forge see why an issue stalls. So an issue or PR
blocker of a space with an assigned issue also shows there, as a "blocked by"
dependency of that issue, as
[Blockers on the forge](../reference/progress.md#blockers-on-the-forge) says.
Space and CI run blockers have no forge item to depend on, so they show in the
issue's body instead, as [Blockers in bodies](#blockers-in-bodies) says. A
space without an assigned issue has no issue to hold back. A blocker that is
the assigned issue it would hold back stays in Shoal only: an issue that
depends on itself tells nobody on the forge why it stalls.

A blocker holds back one assigned issue. Most spaces have one, so the
dependency goes there without asking. Where a space has several, Shoal cannot
tell which the blocker concerns, so the agent names it. A step carries no
issue of its own: its blocker names one the same way.

Each blocker records where it is recorded: the dependency's issue and whether
Shoal wrote it, or why it stays in Shoal only. Shoal removes only what it
wrote, since a dependency that existed before the blocker belongs to whoever
made it. Blockers that name one item tie the same dependency, and so do
spaces that link one issue, whatever URL names them: forges match repository
paths in any letter case, and GitHub and Forgejo number PRs with issues, so an
issue's and a PR's route to one number reach one item there, unlike on GitLab.
The dependency keeps its issue's URL as the space links it, which its
watches name, and its claim names the issue as every URL of it does. When several blockers tie a dependency, one owns it, and the ownership
passes to another when its blocker goes, so a dependency stays while any
blocker needs it. Each machine records only its own blockers, so a dependency
whose issue a space on another machine of the network works stays on the forge,
as the agent account does on such an issue: that machine's blockers may tie
it. A blocker that clears, or goes with its space's removal,
takes its dependency along as one removed in Shoal does, so an issue never
stays blocked on the forge by a dependency nobody owns.

A dependency removed on the forge lifts its blocker, whoever wrote it: the
person who removed it decided the work may go on. A dependency added by hand
never becomes a blocker, since Shoal cannot tell what its agent should wait
for; the agent hears of it and adds the blocker itself.

The forge's answer arrives after the blocker is recorded. So a new blocker
records its dependency as being written, and the write follows the commit.
Shoal records each write it asks the forge for before it asks, so a retry that
finds the dependency there after a crash knows Shoal wrote it. A write whose
blocker went meanwhile answers for itself: what it added goes, and what it
found there stays. An attempt nothing answers for, as one a crash cut off, is
queued for removal once its issue's claim shows no write under way. A
blocker still waiting for its own write never takes over a queued removal,
which may be a dependency Shoal only tried to write; its write settles it. A
removal is queued in the transaction that removes its blocker, and the forge
request follows. The blocker check retries both, so a crash or a failed request
between the two steps leaves nothing behind.

Changes to one issue's dependencies hold the issue's `issue_dependencies`
[claim](daemon.md#claims): writes, removals and the check that reads which
dependencies the forge lost. A removal under way thus marks its dependency as
started, and a blocker added meanwhile writes it anew instead of taking over
one about to go. The check holds the claim until it has cleared the blockers
it read, so no dependency Shoal writes meanwhile reads as removed, and a
blocker whose dependency is being written never clears as removed on the
forge. A watch's poll reads the claim as Shoal's own change under way, and
Shoal records each dependency it adds or removes as every space's own edit
of the issue, so no watch reports it back.

### Blockers in bodies

Where no dependency can record a blocker, the assigned issue still shows it,
and the user still lifts it there. Such a blocker is a space or a CI run, or
an issue or PR the forge refuses, such as a PR on GitHub. It becomes a line
of a "Blocked by" section that Shoal owns at the end of the issue's body, as
it owns [the progress section of draft PRs](#the-section-belongs-to-shoal).
Dependencies come first, since the forge shows them on both items and in its
own views. A line names the item by its URL, which the forge links, or the
space by number and name, with the agent's reason.

Deleting a line lifts its blocker, as removing a dependency does: whoever
deleted it decided the work may go on. A blocker records whether its line
was written, and only a line Shoal wrote reads as deleted. Shoal writes a
section from the blockers of every space, so a write could put back a line
the user just deleted. It therefore leaves out each line a section showed
that the body lacks, and the blocker check lifts its blocker.

The blocking issue or PR gets a "Blocks" section that names the assigned
issue, since no dependency shows it there. Shoal writes it only on items of
the assigned issue's repository, since agents change no other repository's
items. The section is a notice: the blocked issue's section is the one that
decides, so editing it lifts nothing. Shoal posts no comment, which would
notify every watcher of the item on each change.

A change of blockers queues the items whose sections it changes, in its own
transaction, so a crash leaves no section stale. A background writer edits
each item at most once a minute and writes its latest sections in the end,
as for draft PRs. An item a change queues again while its write runs stays
queued. A write and the check that reads a section hold the item's
`blocker_sections` [claim](daemon.md#claims), so no write lands between the
check's read and its clearing. A watch's poll reads the claim as Shoal's own
change under way, and Shoal records each edit as every space's own. Each
rewrite of a body through Shoal, a section's or an agent's edit, holds the
item's `item_body` claim from its read to its write, so none loses another's.

Each machine writes the lines of its own blockers, so a space of another
machine of the network that works the same issue rewrites the section with its
own. Where one does, deleting a line there lifts no blocker of this machine,
since a line that is gone may be one that machine left out.

### Issue blockers

Planned work carries its order on the forge, where every machine and every
person sees it. So an agent records that one issue blocks another on the
issue itself, with `shoal issue edit` and `shoal issue open`, apart from any
space. An issue blocker is a fact about the issue: it outlives the space that
recorded it, and holds back an agent that starts on the issue, as forge
dependencies already do. It never stops an agent that already runs, which a
space's own blocker does.

An issue blocker is a dependency where the forge records one. Elsewhere it is
a line of the issue's "Blocked by" section, written by the same writer as a
space blocker's line, with its "Blocks" notice. A record that no space owns
backs the line, keyed by the identities of the issue and its blocker, so each
rewrite keeps it. Its line names only the item, since no space gives it a
reason. Deleting the line drops the record, as deleting a space blocker's
line lifts that blocker. An issue launch reads the lines of the section
alongside the forge's dependencies, so a line holds the agent on any machine
of the network.

The issue's word on its blockers decides over a space's. Adding a dependency
or line that a space blocker wrote takes it over for the issue, so the
blocker leaves it on the forge when it goes. Removing one removes it whoever
wrote it, and lifts each space blocker tied to it at once, as a removal on the
forge lifts it. Both hold the issue's `issue_dependencies` claim.

A change of an issue's blockers counts as the acting space's own edit of the
issue, so only other spaces' watches report it. Each machine keeps the lines
of its own issue blockers, as it does those of its spaces' blockers.

No permission governs an issue's blockers, as none governs `issue edit`: the
issue is of the space's own repository. Any issue or PR may block it, except
the issue itself. Cycles are the forge's to refuse.

### When a blocker clears

One resolver serves [queued launches](queue.md) and spaces. Each poll looks
up each forge blocker once, each blocking run's workflow on the default
branch once, the dependencies of each issue that carries one Shoal tied to a
blocker once, and the body of each issue whose section shows a line Shoal
wrote once. A space blocker clears as admission decides it for a launch.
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

An idle agent in a blocked space stops only once no waking alert is unread
for it, Shoal's own notices included. A restored agent reports itself idle
before its first prompt delivers its alerts, and a stop in between would only
restore it again. An unread waking alert starts an idle agent's next turn
anyway.

Whether a blocked stop's restore is due, and whether an idle agent in a
blocked space stops, are pure decisions over whether the space is blocked and
whether a waking alert is unread.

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
