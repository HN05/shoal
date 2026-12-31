# Progress and ready marks

| Signal | What it tells the coordinator | Lifetime |
| --- | --- | --- |
| [Progress](../reference/progress.md) | Where the work stands | Until replaced or the space goes |
| [Ready](../reference/completion.md#ready-for-review) | The agent needs review or an answer | Until withdrawn, unlinked or removed |
| [Blocker](#blockers) | Which dependency prevents work | Until cleared or removed |

## Ready marks

A mark covers a linked issue or PR, or the space if nothing is linked.
It records a need for the user independently of completion and cleanup.
New commits leave the mark in place. While the agent works on a reply,
`working` takes precedence and the inbox hides the mark. It reappears
when work stops. `needs input` also takes precedence over `ready`.

Check PR eligibility **when marking**. A workspace can retain links to
old PRs and reviewers can only see commits on the forge. Skip closed
PRs and heads that differ from HEAD, giving a reason for each. A space without
a worktree can mark any linked open PR because its checkout need not track the
PR.

Marking normally takes a PR out of draft so review bots see it.
Withdrawing normally leaves it open for review while more changes go
through CI. Preserve marks on a forge failure so the command can retry.
Journal marks and withdrawals. Run `hooks.post_ready` after explicit marks
under the [completion hook rules](cleanup.md#the-completion-hook).
A failed hook sends a notification and leaves the marks intact.

## Progress

Keep the status and plan on the space so a coordinator can inspect them
even after the agent exits. Integrations translate plan tool events into
whole plans or changes by task ID. The daemon owns the resulting list.
Journal changes like [agent state](agents.md#agent-state) because they can
be just as frequent. Coordinators read routine updates on demand.

## Blockers

### What a blocker is

A local wait names a space, issue, PR or CI run. A space waits if it has
a space-wide blocker or if it has unfinished steps and every one is
blocked. [Assigned issues](#issue-blockers) can independently prevent
work. Use threads and approvals for decisions that need a person.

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

Local waits belong to one space. Publishing them as issue dependencies
would affect other workers and would be ambiguous when a space has
several assignments.

### Editing space blockers

[Removing unfinished work](queue.md#blockers) leaves its ID in progress.
A restore follows that ID again. A coordinator can release or replace the
wait in one edit, even after Shoal reuses the removed space's number.

The owner combines progress blockers with the non-setup waits of the
queued or failed launch. Each target appears once by kind and stable ID
or URL. A queued agent names the space it opens as soon as the queue
knows that space. This includes a space that opens later.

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

A blocked agent must still answer its coordinator, the user and agents
below it. Use the same waking-alert decision for stopping and restoring.
An agent can report idle before its first prompt delivers unread alerts.
Stopping it in that interval would cause a restore loop.

After a turn, wait for the agent's own work and any
[user engagement](agent-lifecycle.md#interaction) to end. With no unread
waking alert, use [idle sleep](agent-lifecycle.md#idle-sleep). Restore
when work clears or a waking alert arrives. Keep ordinary watch updates
and idle reminders for the next restore. Otherwise every failed CI run
could wake every agent waiting for a fix to main.

An alert leaves blockers intact. Tell the restored agent what still
blocks it and how to clear obsolete waits. Apply the stop decision again
after the reply. See [blocked agent recovery](../reference/progress.md#a-blocked-agent)
for manual resume, stop and completion.

## Progress in draft PRs

### The section belongs to Shoal

[Publishing progress](../reference/progress.md#progress-in-draft-prs)
is opt-in. A status line written for `shoal list` can distract reviewers
from the PR description. People who follow agents on the forge can
enable it for drafts.

Replace only the marked section. Record the edit as the space's own
to prevent its watch from reporting the change back.

Read the draft state on each update. A ready mark can outlive a commit
and the forge can change draft state independently. Update the section
on an open draft, remove it on an open PR that left draft and leave
closed or merged PRs alone.
