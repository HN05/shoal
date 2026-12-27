# Links and watches

`shoal-links` records what each space works on and what activity it has
seen. The [forge](forge.md) supplies item data. The daemon connects links
to space lifecycle, approvals, the queue and agent delivery.

Keep three decisions separate. A link says who owns work. A poll records
what happened. A watch records what reached a particular agent. Several
spaces can share one read and still need different updates.

## Links

Keep one relation per space and item. Promotion to assigned preserves the
cursor. Require explicit unlinking before replacing an assignment. Only
`done` records completion. See [relations](../reference/links.md#relations)
for which items a space follows.

A related PR receives the same activity as an assigned one without giving
the space authority over its checks or responsibility for its merge.
Only assignment supplies the default PR for failed logs. A workspace can
own several PRs with different heads. Bind any manual cleanup
acknowledgement to the exact workspace HEAD.

### CI runs

A run can outlive the PR or have none. Follow explicitly linked runs
independently. A PR already reports its checks, so linking it need not
link each run. A run cannot complete an assignment.

### Assignment delivery

When a running agent takes on an existing item, it needs the whole item.
Skip this update for repeated assignments and items the agent just
created. Record pending delivery with the assignment. After commit, start
the watch and read as the agent under the space's item claim.

Queue the item or a lookup failure and clear pending delivery together.
A failed lookup leaves the assignment intact. Recovery rechecks pending
assignments under the claim so a removed assignment cannot reappear.
See the [assignment model](../../crates/shoal-links/specs/assignment.qnt).

### The recorded opening

Record the caller's scope, workspace, options and push restrictions.
Persist each phase before its effect. A replacement worker can repeat
the phase. After restart, recheck push permissions and alert the caller's
space or coordinator with the outcome.

1. Push to the [configured destination](git.md#pushes). Repeating a push
   of the same tip sends nothing. Cancellation here can leave a published
   branch. Run `shoal pr open` later to use it.
2. Once opening starts, finish even after cancellation. Look for the
   branch's existing PR first. Read attachments at opening time because
   the record holds paths. Persist a newly posted PR with any remaining
   edits so recovery can finish applying labels and other fields.

A crash after posting but before recording the response can leave a PR
linked without its follow-up edit. Check the result after recovery.
The [opening model](../../crates/shoal-links/specs/pull_openings.qnt)
covers cancellation, restart and worker replacement.

## Links without a worktree

Key links and deliveries by space ID so spaces without a worktree share the
workspace path. A space without a worktree owns no branch. Its checkout's
current branch cannot select CI runs or justify keeping a completed space for
an unmerged PR. Assignment still prevents idle cleanup of the space.

## Workers of an issue

Count unfinished spaces with assigned links. Forge assignees can represent
many agents. Ignore ancestors and descendants of the claimant because
they can coordinate one effort. Reserve planning separately through a
plan space's starting issue so planning and implementation can overlap.

Check a claim before creating a space and again when recording the link
to settle local races. Include workers from the
[hub directory](hub.md#issues-across-machines) when reachable. Warn on a
local-only check. A move or restore preserves existing work. Notify both
sides and their coordinators of new overlaps, including confirmed ones.

Record overlap alerts in the link transaction so a rollback sends none
and a crash after commit loses none. Queue remote coordinator events in
the hub outbox. A space's own alert waits for its agent. Log a refusal
without blocking other recipients and route refused coordinator alerts
to the user.

## Assignees on the forge

Reconcile [forge assignees](../reference/links.md#assignees-on-the-forge)
in the background. A slow forge or failed write must leave the local link
usable. Reconcile again if a poll sees an assignment disappear, and store
that request in the poll's transaction, since the committed snapshot no
longer shows the removal. Keep other settle requests in memory, since their
cause stays in the records. At startup, serve the stored requests and
reconcile each issue whose records disagree on whether an agent here works
it, including issues the agent account stays on after their space's
removal.

Record which user logins Shoal added. Remove only those and only after
the last relevant link goes away. A queued start in the hub pool can
already own an assignment. Transfer that responsibility with the grant
or move before confirming it so a handoff cannot strand a login.

## Polling

Poll even when agents sleep. While preparation waits for a worktree,
read assigned issues through the checkout so a dependency edit can unblock
it. Defer delivery and branch checks until ready.

### Choosing what to read

Reuse complete reads in memory. Read in full after restart, takeover,
failure, a partial result or conflicting watch activity. Otherwise list
repository changes with overlapping time windows. Compare fields as well
as timestamps because several edits can share a second. Fall back to full
reads if listing fails.

Scan older pages too. Deleted items vanish from change lists and comment
deletion or label renaming can leave timestamps unchanged. Check open PRs
separately because a new base can change mergeability. Refresh pending
checks and revisit settled checks on evidence of new runs or status
writes. A hidden run list can delay discovery until another full read.

### Shared polls

Followers announce items and intervals. Machines with usable logins
offer to poll hosts. The hub relays reads and announcements. Each machine
ranks eligible pollers identically, preferring followers and breaking ties
with a stable hash of item URL and machine ID.

Stagger fallback by rank. Share partial failures and let another poller
try promptly. Keep a fallback turn even for a failed poller because
machines can disagree about who failed. Read locally when nobody can
poll or a different release supplied an incompatible result.

Compare read start times to avoid counting the same result twice. Send
elapsed time instead of relying on synchronized clocks. The allowance
for transit can underestimate age on slow links.

### Reads

Polls and watches use the user's logins through the
[shared request layer](forge.md#repeated-reads). Bound concurrency and
perform I/O outside completion serialization. Recheck membership before
saving so a cancelled watch cannot recreate its cursor.

Keep reading merged PRs for late reviews and checks until completion.
The poll baseline can record the end and notify a coordinator while the
watch still owes the agent an earlier update.

## Open items

A subscription lists open issues and PRs independently of space links.
The hub or standalone machine reads each origin while subscribed. Serve
the last list during refresh and expose failures alongside stale data.
Join local links, queued launches and blockers only for spaces the caller
can see.

## What a watch reports

### A cursor per item

Persist one cursor per space and item. Baseline discussion at link time
and again before a fresh agent session. Preserve pending state changes,
failures and conflicts. A first read without a baseline reports existing
activity.

Order reads by start, since a slow earlier read can finish last. Advance
the cursor and record the accepted read together. Persist deliveries
until successful output is acknowledged. Hooks and watches share pending
updates. A newer wait supersedes an older one, so an old acknowledgement
cannot consume the newer wait's updates. See the
[cursor model](../../crates/shoal-links/specs/cursor.qnt).

Suppress echoes only for fields and individual set members the actor
changed. Another edit in the same poll still matters. Hold passing PR
checks while others on the head are pending to avoid waking the agent
for every pass. Release them on a non-pass or completion and drop them
on a new head. The activity log still records each check.

### Merge conflicts

A forge can report a conflict while recalculating. Verify it with a
[trial merge](git.md#trial-merges) when possible. Trust a clean result
only against the fetched base tip. Otherwise require two consecutive
reports at the same commits. Request sync for missing objects.

Deduplicate local branch conflicts by message. An assigned PR supplies
ordinary conflict reports, leaving local checks for sensitive files.
With `ci.cancel_on_conflict`, only an owning workspace cancels unfinished
runs attributed to that PR at the confirmed head. Preserve push and tag
runs and ignore speculative conflicts between unfinished branches.

### Failed lookups

Missing evidence cannot clear a conflict or pass a check. Preserve the
last snapshot and report a forge outage once per source until sustained
recovery. A watch of an explicitly requested item fails directly.
Rate limits and [stalled directories](repositories.md#stalled-directories)
need a user alert instead of repeated agent wakeups.

## Merge runs

With `pr.watch_merge_runs`, persist a lookup keyed by published commit
when an owned PR merges or a local merge pushes to a forge. Use a saved
merge even if assignment comes later. Keep completed lookup records to
prevent duplicate starts. Begin each linked run with an empty baseline
so a fast finish still reaches the log. Hold cleanup through discovery
and unfinished runs.

When CI supersedes older runs, follow each workflow to a run containing
the merge. A superseded cancellation cannot settle the result. Use local
ancestry, request sync for unknown commits and bound that wait in case
a force push removed them. See [merge runs](../reference/links.md#merge-runs).

## The merge queue

### Queueing a PR

Read the queue and merge method from the last fetched remote default
branch. Local overrides would let a PR disable its own checks. Resolve
an unknown default branch before merging and fail if lookup fails.
Refuse local merges because they would bypass the batch checks.

[Queue membership](../reference/issues.md#through-the-merge-queue)
depends on who last added the label. Only the user's login counts.
Order open labelled PRs by addition time, then number. Share this rule
between status lines and the `queued` filter.

For an approved request, verify the head before and after adding the
label. Remove it if a push raced the edit. Reapply a stale or unverifiable
label because adding an existing label creates no new timeline entry.
Check required forge capabilities before admission. Always allow removal
from the queue even if the PR no longer qualifies.

### The driver

`shoal-links` drives the queue of each registered repository whose
committed settings turn it on. The forge refs hold the queue's state, so
another machine or a restart continues from them. Every 30 seconds a
round reads the queue, asks the decision for the next step, builds each
candidate it asks for, takes the step and reads again until the decision
waits. A round reads the labelled PRs with each label's head from the
PR's history, each PR's state, head, base, draft flag and checks, whether
the merge review `shoal merge` requires covers its head, and the default
branch, queue branch, record and PR heads in one fetch.

A PR that does not read, such as one deleted on the forge, fails only its
own read, and so does one whose label history does not. A failed read says
nothing of the PR, not even that it is gone, so the queue keeps its label
and goes on without it. A batch that would otherwise go on waits while it
holds the PR and the list of queued PRs still names it. A landed batch
marks the PRs it reads and keeps its record until the rest read, since the
record alone names what to mark merged; until then the queue merges
nothing. A PR gone for good leaves the user to delete the record, after
which the queue goes on without marking it. A record that cannot verify,
since the PR's head is gone too, marks none of its PRs, so the alert names
those still open for the user to mark merged or unlabel first: the queue
would otherwise batch them again.

Each kind of trouble, a failing round or a PR that does not read, reaches
the user once it has lasted five minutes, with each PR and its error and,
for a waiting landing, the record to delete. It is news again only after
it ends: a round that completes ends the kinds it did not meet, while a
failing round tells nothing of the PRs, and one that stops, such as on a
refused step, nothing at all. The store keeps which kinds the user heard
of, as a [lasting condition](coordination.md#machine-news), so a restart
repeats none. Only the machine that drives the queue tells of the PRs it
cannot read. A standby that hears of another driver keeps when each kind
began, so it tells at once should it take over; one that hears of none,
as while the hub is away, tells of them itself. Each machine tells of its own failing rounds.

Act with the user's login for every push, mark, label and comment. A PR
that leaves the queue gets one comment naming the reason, and for a
failed candidate the check and its run, with the failing step and up to
five failed tests where the job's log names them. Names from a log go in
code spans, so they mention no one and keep the comment's Markdown. A
log the forge does not serve within 20 seconds names nothing, and the
label comes off without it. Comment before removing the label, so a
crash repeats the comment rather than drop it.

Each such comment ends with a hidden marker. Whichever machine reads the
PR for its space turns a new comment that carries the marker, and whose
author is the user's login for the forge, into one update with the
comment's text, in place of the count of new comments. What the PR's
agent hears then does not depend on the machine that drives the queue.
Anyone can write the marker, so a machine that cannot tell the user's
login counts the comment as any other. PRs of a failed batch that were
not at fault get no comment and hear nothing.

Run no queue on a forge that cannot mark a PR merged or tell who added a
label at which head; tell the user once why. A machine without the
user's login leaves the queue to others, and tells the user only once no
machine has announced it for five minutes. While the hub is away, the
machines it last heard announce it still count.

A queued PR's status line says `in batch` while the batch this machine's
driver last verified, and has not landed, holds it. A machine that drives
no queue shows every queued PR as `queued`.

Each machine with the user's login announces the queues it may drive, by
forge host and path, with its [shared polls](#shared-polls). Every
machine ranks those machines, itself included, by a stable hash of the
queue and machine ID. The first in rank takes each step. When a
machine's rounds have decided the same step for five minutes, it takes
the step if it ranks second, or k-th after k − 1 such periods, so the
queue goes on when its driver stops. Waiting for checks or the forge is
no step, so a slow check never hands the queue over. Once a machine
takes a round's first step, it takes the rest of the round. A machine joined to
no network drives its own queue. A machine of a network cannot know its
rank before its link brings the hub's first roster, or while the link is
down, so it then waits as the last in rank would among the machines it
last heard, and at least one grace period. A link that drops for a
moment resets no wait, since the rounds count it. Before the machines
hear each other's announcements, or while they are cut off, two can take
a step at once. Leased pushes
let one win, and the
[queue model](../../crates/shoal-links/specs/merge_queue.qnt) checks the
decision on two machines.

Count a cancelled check on a PR's head as pending, since it judged nothing.
Such a PR holds back no other. Count a cancelled check on a candidate as
failed: the queue waits for its one candidate, so a check nobody reruns would
hold back every queued PR.

With `[review] require_for_merge` on, a PR joins a batch only while the
reviews `shoal merge` asks clear its head. They live on the machine of
the PR's workspace, or of its top-level reviewer. So each machine
announces a verdict on each queued PR whose reviews it holds: the PR,
its head, whether an owner or a reviewer gave it, and whether it clears
that head. It works them out whatever its own `[review]` settings say,
and announces an owner it cannot look up as not cleared. Until its first
round, and for a queue whose PRs it could not read, it announces its
verdicts as not worked out, which differs from none. Where its settings
require a merge review and they stay so for five minutes, it tells the
user once. Every machine
decides by one rule: each announced owner must clear the head. Only a PR
without an announced owner goes by its reviewers, and only once this
machine has heard every connected machine's verdicts on the queue. A PR
held back meanwhile keeps its label for a later round. A machine that
leaves the network takes its verdicts along: its PRs wait for it, while
a batch that already holds them goes on. One limit remains, as for
`shoal merge` on the reviewer's machine: while the owner's machine is
offline, a top-level reviewer's clearance lets its PR in.

`merge_queue::decide` takes a snapshot and settings. Verify recorded
candidates by rebuilding them from their inputs. A build leaves out the
first PR that conflicts with the candidate before it, or that changed a
[sensitive file](git.md#files-changed-on-both-sides) the candidate before
it changed too. The check reads only commits and the `[conflicts]
sensitive` list committed at the candidate's base, so every machine leaves
out the same PR, and a record still verifies after its batch changed the
list. Anyone with push access
could forge a record. Finish a verified landing before dropping ineligible
PRs, continuing a current batch or proposing a replacement. Split failed
batches to isolate a failing PR. Only land the exact tip whose required
checks passed.

Every [leased push](forge.md#leased-branch-updates) must change the record.
Git can skip checking an unchanged ref. Move the default branch and mark
the record as landing atomically so a stale replacement cannot erase
evidence needed to finish marking PRs merged.

Keep the record at `refs/shoal/queue/<default branch>`, outside
`refs/heads`, so no forge lists it as a branch or runs CI on it. It is a
commit on the candidate's tip whose message names the base, the method,
whether it is landing, the newest run before the push, and each PR's
number, head, replayed last commit and squash message. Take each squash
message from the record, not the PR's current text, so an edit of its
title or description leaves the batch and its landing as they were.
Treat a record that does not read as none: replace or delete the batch,
still expecting the record's commit. Delete a branch that already holds
the next candidate before pushing it, since a push that moves no branch
starts no CI.
Leave queue branches out of
`shoal branch ls`, `shoal branch delete` and `shoal cleanup branches`,
since only the queue changes them.

Deleting the queue branch stops none of its CI, so once nothing else is
left to do, a round cancels the unfinished runs of candidates that left
the branch without landing. The step names the runs, which the round lists
before it fetches the refs, so a batch pushed in between keeps its own.
Finished runs and those of a landed commit stay as they are. The next
round lists again and cancels what a crash or a refusal left.

The same PRs on the same base give the same commit, so a PR labelled again
can bring back a candidate whose checks were cancelled. Such a candidate
counts as untested and is pushed again. The record names the queue
branch's newest run before the push, and only a cancellation of a later
run fails the batch. A PR that sits on the default branch's head can be
its own candidate, so leave the checks of the queue branch's runs out of
the PR's own.

After marking a landed PR merged, delete its branch as the repository's
own merges do, unless an open PR is based on it. Stop the queue on a step
the forge refuses until someone changes something: a declined push, such
as to a protected branch the user's login may not push to, or a mark where
the repository disallows marking PRs merged. Forgejo's repository read
omits that setting, so only the refusal shows it, after the default branch
moved. Keep the record, so a landed PR stays named by it, tell the user
once and try again each round until the forge takes the step. The model
covers these refusals.
