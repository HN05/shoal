# Links and watches

This file covers `shoal-links`: the issues, PRs and CI runs spaces link, the
polls that read them and the watches that report them. It also covers the
open items of repositories, which subscriptions follow. The
[links reference](../reference/links.md) says what `link`, `unlink`, `view`
and `watch` do, and the [CI reference](../reference/ci.md) what the `ci`
commands do.

## Links

### Relations

A space links an item under a relation. `assigned` items are the work the space
exists for, and they drive completion and cleanup. Shoal records `opened`
for the issues, PRs and CI runs it creates.

A workspace or chat follows assigned issues, the related issue it started
on, assigned and related PRs and every linked run.
Related PRs use the same cursor, background baseline and
agent delivery as assigned PRs. An open PR of either relation counts when
the agent waits for activity and when Shoal decides whether to keep the
machine awake.

Following a related PR gives the space no responsibility for it. Only an
assigned PR supplies the default for `view --check`, changes local branch
conflict reporting or sends a separate end notice to the coordinator.
Only spaces that own a PR through assignment or creation can publish review
status, cancel conflicting CI or follow its merge runs. A related PR
affects neither completion nor cleanup.

`link` and `unlink` always name a relation, so no link becomes an assignment by
default.

A space links each item under one relation, so every list, watch and cleanup
rule reads one answer for it. Assigning an item replaces its opened or related
link and keeps its watch cursor. An assigned item refuses another relation
until it is unlinked. Linking an item again under its relation changes nothing.

Links neither complete a space nor withdraw its completion. Only `done` does,
as [What completes an assignment](cleanup.md#what-completes-an-assignment)
says.

### Assignment delivery

When a workspace or chat takes on an existing issue or PR after its agent
starts, Shoal queues one `assigned` update with the whole item. Promoting
an opened or related link counts. So does `pr open` finding an existing PR.
Creating and assigning an item in one command skips the update because the
agent already knows what it wrote. Repeating an assignment or linking an
item as opened or related sends no assignment update.

The link writer records a pending assignment in the same transaction as
the link. After commit, its follow-ups start the watch, then read
the item with the agent account while the caller still holds the space's
item claim. The update uses the [first message](modes.md#when-an-agent-learns-what)
renderer and its limits. A failed read leaves the assignment in place and
queues a `lookup_failed` update. Hooks and watches share the pending
delivery and its acknowledgement.

Queuing the update clears the pending assignment in the same transaction.
After a restart, the background poll takes the space's item claim and
rechecks pending assignments before resuming their reads. Unlinking or
demoting an assignment cancels an unfinished read.

### Link events

Linking and unlinking append a `linked` or `unlinked` event in the same
transaction as the change. The event carries the item's kind, canonical URL and
relation. Integrations thus follow links without polling the spaces.

### Item selection

A link stores the item's URL, resolved against the workspace's `origin`, so it
stays bound to that repository.

A bare number takes the kind of the linked item with that number. Otherwise it
takes the kind the forge's issue read reports, where issues and PRs share one
sequence. Where they do not, an unlinked number needs its kind, since Shoal
could only guess between two reads.

Run numbers overlap issue and PR numbers, so only a number after `ci` names a
run.

### Assigned PRs

Assigned PRs accumulate without duplicates. A PR's head need not be the
workspace's branch, since an agent may push stacked PRs from its worktree on
other branches.

A done workspace waits for its assigned PRs as
[Watched PRs](../reference/completion.md#watched-prs) says. Shoal looks the PRs
up only once the assignment is done, and a confirmation proceeds to cleanup.
The confirmed HEAD persists, so a restart does not query the same PRs again.

A manual acknowledgement binds to exactly the recorded HEAD. Registrations tell
watches from acknowledgements. Shoal rejects ambiguous records and conflicting
actions.

### CI runs

A CI run is a linked item of its own kind. It is never assigned, because a run
cannot complete an assignment.

Watches follow a run until they deliver its finish. A dispatched Forgejo run
belongs to no PR, and a run can outlive its PR's watch.

A PR's runs are not linked for it, since its checks already cover them.

### Opening a workspace PR

Before the worker pushes, the daemon verifies the worktree and recorded
branch, checks that the workspace accepts links and checks push permission.
A remote branch already at HEAD needs no push approval. The review gate for
HEAD, required labels and `pr_open` permission apply only to new PRs.
When one of those rules would refuse, the daemon looks for an open PR from
the mapped branch in the push repository. A match allows linking. A failed
lookup stops the push. Otherwise the original refusal stands.

The check records nothing. After the worker pushes or holds the push for
approval, the daemon claims the workspace's items, repeats the common
checks and looks up the PR afresh. It checks the new PR rules only if the
lookup finds no match. A held push goes into the new PR proposal or gets
its own approval request after linking an existing PR. When only the PR
needs approval, the worker pushes before the daemon records the proposal.

#### The recorded opening

`pr open`'s push and PR opening is one of `shoal-links`'
[operation records](daemon.md#operations-recorded-in-the-store). It keeps the
workspace, the PR's options, the space that asked and whether the push was
held. The daemon records each state before its step: `pushing` before the
worker checks and pushes, `opening` before the daemon finds or opens the PR.
The worker reports what each step did and takes the next step from the
answer. The record keeps no copy of the files the options attach. The daemon
reads them when the PR opens.

Both steps are safe to repeat. A push of what the remote has sends nothing,
and the opening links the branch's open PR before it opens one. The registry
thus [replaces a worker](daemon.md#replacing-a-lost-worker) that exits before
the opening ends, and the replacement takes the recorded step again under
the same operation ID. The daemon keeps its answer to the worker's request to
open the PR. An opening whose worker exits before reporting that answer ends
with it, without a replacement.

A restarted daemon starts a new operation for each opening an earlier run
left, which takes the recorded step again. Its worker acts with the scope of
the space that asked, in the daemon's environment, and the check before the
push runs again with the permissions of that moment. No caller follows a
resumed opening, so an alert tells the space that asked, or else its
coordinator, how it ended, with the warnings of the PR it opened.

A forge takes some of a new PR, such as its labels, only in an edit after the
PR is posted. The record keeps the posted PR with that edit until the forge
took it, so a repeated step finishes the PR instead of linking it as one that
was open already. A daemon that exits between the forge's answer and that
record leaves a PR that the repeated step links without the edit.

The PR starting to open is the point of no return. A cancel during the push
is recorded and interrupts the worker. The worker's next report ends the
opening as cancelled, as does its exit or a restart before that report. A
branch the push sent stays on its remote, and `shoal pr open` opens its PR
later. A cancel once the PR opens changes nothing, and the opening finishes.

`crates/shoal-links/specs/pull_openings.qnt` models the opening: its steps,
cancels, restarts and replaced workers. Its invariants hold an opening to one
PR, send nothing for a held push and open nothing once a cancel ended it.

## Chats' links

A chat holds links as a workspace does. The link records name the space, a
workspace or a chat, by an ID from their shared namespace, and the links go with
the space.

A chat's assigned items neither complete it nor clean it up: only its own
`done` records its completion. An assigned PR keeps a chat from idle cleanup, but
not a done chat from completion cleanup. A chat has no branch whose work an
unmerged PR would keep.

A chat's checkout branch is not its own. Its CI commands therefore default to
its linked PR's head, and `ci run` to the default branch, as
[Where the commands act](../reference/ci.md#where-the-commands-act) says.

The activity Shoal polls for a chat's items waits on the chat's own cursor. The
chat's hooks deliver it with the chat's messages, which wakes its agent. A
watch in the chat and those hooks share one delivery, so the newest takes what
is pending.

## Workers of an issue

An issue's workers are the spaces that link it as assigned and are not done,
workspaces and chats alike. `done --undo` makes a space a worker again. The
workers come from Shoal's own records, never the forge's assignees, since
every space may act as one forge account.

Spaces on one ancestor line are one effort, so none of them counts against
another. A coordinator that holds an issue thus starts a worker on it below
itself. Every other worker counts, inside or outside the caller's scope.

A plan chat reserves planning separately. Its related starting issue counts
for [triggers](runner.md#an-issue-nobody-works-on-is-a-source) and a second
plan start checks the hub directory for planners on other machines and in
the pool. The transaction that records the subject checks local planners.
A move or restore carries the subject with the related
link and restarts its watch. A copy starts without a subject. A planner
and a worker can start alongside each other.
An ordinary discussion or a link added later reserves no planning work.

### The claim

Assigning an issue that other spaces work is refused, and the refusal names
each other worker by number, name and PR. The caller confirms the claim to
share the issue: `--yes` sends it, and on a terminal the CLI asks first. A
caller without a terminal, such as a trigger's start, fails without `--yes`.
The confirmation needs no permission of its own.

Every command that assigns an issue makes the same claim: a start,
`worktree add` and `link i… assigned`. A start checks the claim
before it records the space, so a refused start leaves nothing behind. The
check in the transaction that records the link stays, and decides a race
between two claims.

A restore or a move never refuses the issues the space brings back, since
the space already worked them.

On a machine joined to a hub, the claim also counts the other machines'
workers, which the hub's directory lists, as
[Issues across machines](hub.md#issues-across-machines) says. A hub that cannot
be reached never blocks a claim: the claim then counts this machine's spaces
and warns that it did.

### Shared issues

Once a space comes to share an issue with other workers, through a confirmed
claim, a restore or a move, Shoal tells both sides. Sibling agents cannot
reach each other, so each space's agent hears of it, and so does its
coordinator, or else the user. Two spaces with the same coordinator tell it
once. The alert names the issue, the other space's number, name and PR, and
what made the overlap. A space hears once of each new link that makes an
overlap. The hub tells the spaces of two machines that work one issue.

The link's writer records these alerts in the link's transaction, from the
workers and coordinators that transaction reads. A space's own alert waits
for its agent, which reads it once it runs. A space that refuses one, as
when its alerts are full, is logged and the others still go. A coordinator on
another machine gets an event in the hub's outbox, and one that refuses the
alert leaves it to the user. A link that rolls back thus records no alert,
and a daemon that stops after the commit has recorded every one.

## Assignees on the forge

An assigned issue shows on the forge who works it, through its assignees. Every
forge has assignees, while a label would need one per repository.
[Assignees on the forge](../reference/links.md#assignees-on-the-forge) says
when each account is assigned.

Every Shoal that acts as the same account shares that assignee. Each Shoal
therefore records the issues it put or kept the account on, and takes it off
only those. It leaves the account on an issue another Shoal's agent may work.
It reads the forge for whether the account is there, and settles assignees in
the background, so a slow forge holds back no start or stop. Once the
background poll sees an issue lose an assignee, the spaces that link it settle
the account again. An issue another Shoal took the account off thus gets it
back while an agent here works it.

Shoal records, per issue, each of the user's logins it added. It takes back
only those, and only once no space links the issue for them, never a login the
user assigned themselves.

A space's links carry whether an agent assigned each issue, and the user's
login Shoal added. A restore or a move thus assigns as before and keeps Shoal's
ownership. A moved space leaves the agent account to the machine it moved to.

A start that waits in the hub's pool has no space record, so the links of the
hub's machine keep its issues in records of their own, which the pool's
transactions write with its record. Each counts as a space that links its issue
with its agent queued, under the hub's config for the start's repository. Its
grant carries the user's logins Shoal added to the claimer, as a move's
package does, and the hub adds none from then on. The claimer takes them on
before it confirms the grant, and the confirmation hands them over as a move
does. The claimer's space then stands for each login it took on, whatever its
own config assigns, so its removal takes the login back. A start that leaves
the pool without a claim settles as a removed space.

Assigning never refuses or undoes the link or the transition. Other assignees
and forge failures come back as warnings or alerts.

## Polling

### The background poll

The daemon polls the linked items of ready workspaces, and of the chats of a
repository, every 30 seconds. While a workspace waits for its worktree,
Shoal follows its assigned issues through the registered checkout so a
dependency edit can release preparation. The poll updates the issue
baseline. Delivery to the agent, branch checks and merge tracking wait
until the workspace is ready. Shoal polls spaces whether or not their agents run,
through one path, so an asleep space hears what wakes it. On a hub, it
takes the reads the other machines share, as [shared polls](#shared-polls)
says.

Each pass shares one read per item across this machine's spaces. Each
space compares the result with its own baseline and watch cursor.
The read carries the head branch of a PR from the same repository,
including when a machine shares the read. Shoal uses the branch to
find the review owner without looking up the PR again. For a fork,
it finds the workspace by PR.

The poll keeps an activity snapshot of each item. It appends an
`item_activity` event for each newly observed comment, edit, completed check,
conflict, closure, merge, reopening or lookup failure. Watch acknowledgements
do not affect this stream.

The watch's read of a newly linked item sets the baseline, or else the first
observation does. A PR that merges or closes before the first background poll
thus still appends its event. For an assigned PR, Shoal also
[tells the coordinator](spaces.md#activity-of-the-spaces-below).

The same poll queues each change on the space's watch cursor and wakes a
running watch. An agent thus receives activity without watching for it, as
[Alerts, threads and edits](coordination.md) says.

### Choosing what to read

Each machine keeps the complete issue and PR reads it made in the last
pass in memory. It reads an item in full after a restart, after a failed
or partial read, when a watch saw different activity, or when the
machine takes over polling the item. Linked CI runs keep their own
reads since a finished run can start another attempt.

For the other items the machine lists changes once per repository. It
starts two minutes before the previous pass began to allow for clock skew
and updates during that pass. It reads every page. The poll compares
timestamps and listed fields in the overlap so it can catch two edits
in one second without reading the same update twice. A failed list
makes the poll read the repository's items in full.

A deleted item drops out of the change list. Forgejo can also delete a
comment without advancing the issue or PR timestamp. The poll scans
issues in every state and PRs that have closed or merged. Forgejo and
GitHub list both together. GitLab and Bitbucket list them separately.
Each pass reads one page of each list that covers a followed item.
Each scan starts over once it finds all the items it tracks or reaches
the last page. The poll reads missing items directly to report lookup
failures.

The poll compares listed details and comment counts with the last full
read, including on the open PR list. A difference triggers a full read.
For example, renaming a repository label on Forgejo changes the label
name on each item without advancing the item's timestamp.

The poll also lists open PRs. A push to the base can change a PR's
mergeability without changing its timestamp. Where the list reports
mergeability, the poll uses the listed result at the listed commits.
A new head, a new base branch or a PR that left the list calls for a
full read.

A change to an item or its discussion calls for a full read. Otherwise
the poll reads only the head checks of an open or merged PR while any
are pending.
It checks a settled head again when Shoal acts on its checks or posts a
status, or when the repository's 50 newest runs show a new or changed
run on that head. A forge can hide the run list. An outside status posted
without a visible run or a change to the PR then waits for another read,
such as a watch.

The poll uses the last complete read for the rest. A cursor waiting
for acknowledgement can thus catch up on the next pass even if the
item stays unchanged.

### Shared polls

On a machine joined to a hub, each linked item is read by one machine of the
network at a time, and its read reaches every machine whose spaces follow it. A
machine that cannot reach a forge, or has no login for it, thus still hears
of its items. Without a hub, each machine polls its own items.

A machine takes two roles, and announces each in its own message, since they
change at different times:

- A *follower* is a machine whose spaces follow an item. Each background
  poll announces the items it looked up, with the interval it wants them
  read at.
- A *poller* is a machine that polls a forge host for the others. It
  announces each host it has a login of its own for, and withdraws the host
  while the forge limits its requests or since the forge refused its login,
  for ten minutes.

The hub relays and decides nothing. It tells every machine each machine's
announcements, and passes each read to the item's followers and the pollers
of its forge. It keeps an item's latest whole read in memory, while a
follower follows the item, for a machine that starts to follow it.

Every machine ranks the pollers of an item's forge alike: the pollers that
also follow the item first, then by a hash of the item's URL and the
machine's ID. The hash is fixed in the code, never seeded per process, so
every machine and release computes the same order, and no read needs a
message to claim it. The first in rank is the item's poller. It reads the
item once its interval has passed since the latest whole read. The
follower's polls run at that interval, so a poll within half an interval of
the time reads.

When no read arrives, the k-th poller in rank reads k intervals after the
latest whole read, so the grace period is one interval. A read that fails,
or reads only part of the item, shares its failure, and its reader moves to
the end of the item's ranking until a whole read comes, so the next poller
reads at once. A failed poller keeps its turn: a machine that missed a
failure, such as one that joined after it, ranks the pollers otherwise, and
would wait on a poller that waits on it. A poller that drops off the hub
leaves every ranking at once. Activity is thus delayed, never lost: a
follower records each read it takes as it records its own.

A follower takes the latest read in each background poll, and waits while
none came yet. That is the latest whole read, unless a read failed since:
the follower then takes the sources the read could not read, with their
errors, as a [failed lookup](#failed-lookups) of its own, so a follower that
cannot reach the forge still hears of its failures. A space takes a read onto its
watch cursor, or onto the background poll's baseline, only when it began
after the space last recorded the item there, and after the daemon started.
A read it recorded, which may come again, as when a link reopens or the
daemon restarts, began before then, and observing one read twice would
confirm what only that read saw, such as a passing merge conflict. It reads the item itself when no machine polls the
item's forge, as a [failed lookup](#failed-lookups) then reports where it
cannot, or when a read came from another release of Shoal, whose snapshot it
refuses.

A shared read carries how long before it was sent it began, which each
machine measures on its own clock until it sends the read, so the machines'
clocks need not agree. No clock measures the links' transit, so a receiver
counts a read as begun a fixed allowance earlier still; a link slower than
the allowance makes a read look newer than it is.
A machine compares a taken read with its space's own changes, and with the
reads its watches' cursors took, by when the read began. Two machines' reads
of an item may cross on their way, so a machine and the hub keep the read
that began last, and ignore one that began before it.
`crates/shoal-daemon/specs/polls.qnt` models the turns, the relay and the
links that drop.

Every read a background poll makes is shared, and restarts the item's
interval. A watch's reads stay its own: the background poll of its space
could otherwise take one between the watch's read and its recording, and
record it twice. A read is shared whichever account made it: a snapshot holds the item and its
authors, nothing about the reader, and the hub trusts its machines as one
user's. Writes stay with the machine that makes them.

### Reads

Polls and watches read with the user's own logins. Their reads go through the
forge's request layer, which sends conditional requests where supported,
as [Repeated reads](forge.md#repeated-reads) says.

A poll reads spaces, their items, an item's independent parts and the agent
queue's issue dependencies with bounded concurrency. One slow forge thus holds
back none of the rest.

Activity lookups run outside completion serialization. Saving their results
checks the watch set again, so a cancelled watch cannot recreate its cursor.

Watches and background polls keep reading merged PRs until the space is done.
Reviews, comments and [head checks](forge.md#commit-statuses) can arrive
after merge.

Once the space is done, a watch skips each item its cursor records as merged,
closed or finished. The background poll skips the item once its baseline
also records the end. The baseline lets Shoal log the end and tell the
coordinator even while an earlier delivery holds the cursor.

## Open items

A subscription follows the open issues and PRs of registered repositories,
beside the items spaces link. Each item comes with what Shoal does about it:
the spaces that link it and how, the queued launches that start on it with
what holds them, and the spaces whose blockers name it. A client thus lists a
repository's work and starts on it without reading the forge. Reading it
itself would take a forge client per forge and platform, logins of its own,
and Shoal's state to join onto what it read.

### The reader

One machine reads each repository's open items: the hub, or a machine joined
to none. A joined machine follows the hub's read over its link, and a device
subscribes on the hub's machine. Repositories match by origin, as the hub
matches them, so one read serves every machine that registers the origin. No
member is given the reads, so none can hold back another's lists.

The reader reads a repository only while a subscription follows it, on its
own machine or a member's. It reads again every 30 seconds, through the
forge's request layer, so an unchanged list costs a conditional request, as
[Repeated reads](forge.md#repeated-reads) says.

The reader reads with the user's own logins. Without a token for the host, it
reads anonymously, which reaches public repositories, and a failed read names
the missing setting. A joined machine never reads in the hub's place, even
while the hub cannot be reached. Its lists go stale instead.

### What a subscriber gets

The reader keeps each repository's last list in memory, with when it was read.
A new subscriber gets that list at once, then the fresh one once the first
read returns. A failed read keeps the last list and reports why it failed.

Any caller follows any registered repository, since every caller reads any
repository's forge. The machine that serves the subscription joins its own
spaces and agent queue onto the list. A scoped caller sees only the links,
queued launches and blockers of the spaces it sees.

On-demand reads, such as an item's details, its comments and searches, stay
requests of their own.

## What a watch reports

A watch reports comments and reviews, edits, an issue's dependencies, completed
CI checks, new merge conflicts, closing, reopening and merging.
[What a watch reports](../reference/links.md#what-a-watch-reports) gives each
update.

### Edits

An edit is a change to what the item's own read reports besides its state: its
title, description, labels, assignees, milestone and, for a PR, its draft state
and base branch. One update per poll names them.

Comparing what that read already returns costs no request per kind of event, as
following the forge's timeline would. It also works the same on every forge.
Changes no read reports, such as requested reviewers, are not followed.

### Dependencies

An issue's poll also reads the items the forge records as blocking it, its
"blocked by" dependencies, and reports those added and removed as an edit that
names each item. Each full read lists them as a set, so a
dependency added and removed between two polls goes unreported, as an edit
undone in between does. The blocker poll reads these observations and the
issue body to decide [when the agent waits](progress.md#issue-blockers).

A forge that records no dependencies, or a repository that turned them off,
reports none. A failed read reports the failure and keeps the items seen
before, so it reports no dependency removed.

### Changes a space made itself

The edits a workspace makes through Shoal, and Shoal's retargeting of a stacked
PR, count as seen on its cursor, as its own comments and state changes do. They
also count as seen on the cursors of the spaces below it whose activity its
agent receives. A coordinator thus does not hear its change to a child's PR
back, while a child's own agent does.

Only what the edit changed counts as seen: each field it changed and, of labels,
assignees and dependencies, the names it added or removed. A dependency Shoal
writes for an issue's blocker is such an edit. Another edit read in the same poll
is thus still reported. Only edits count, since what the reads around any other
action show changed is someone else's.

A space that comes below the acting space during or after a change has no record
of it. Its cursor holds the change as someone else's once its own poll reads
it, so its new coordinator can hear the change back once. Shoal accepts that
echo. Holding the gates of the spaces above for every move into a subtree would
make each move wait for their forge requests. It would still miss what the
joining space polled earlier, since a cursor records what changed, not who
changed it.

An assignee Shoal adds or removes on its own, as an agent starts or stops or a
link comes or goes, counts as seen on every cursor of the issue. It is nobody's
activity.

Shoal changes such an assignee under a [claim](daemon.md#claims) on the
issue's assignees, not on the spaces' items. Callers that link, unlink and
remove spaces already claim one space's items, and could not claim the others'
without deadlock. A poll that records an issue while its assignees are claimed
reports none of its details or state as changed: the transaction that records
the poll reads the claim. What it read before Shoal recorded the change thus
stays unreported, and another edit it read arrives with the next poll.

### Held checks

Passing checks wait on the cursor while another check on the PR's head commit
is pending. A pass asks nothing of the agent until the rest finish, and each
wake costs it a turn.

A check that does not pass delivers the held passes at once, and the last
pending check delivers them with itself. A new head drops them. A check that
never finishes keeps them held, and `view` shows them meanwhile.

Checks are held where the poll queues activity, so watches and agent hooks
report the same updates. Only a PR's checks are held. The `item_activity`
stream reports each check.

### Merge conflicts

A forge's conflict belongs to the head and base commits it was seen at. The
forge says only whether the PR conflicts, so a push or base change that leaves
it conflicting is reported again.

Forgejo shows a PR it is still checking as not mergeable, and its recheck
against a base that keeps moving can outlast several polls. A forge's conflict
at commits the space's repository has is therefore settled at once by a
[trial merge](git.md#trial-merges) of them. A conflicting merge reports it. A
clean merge drops it only where the base is the base branch's fetched tip:
GitHub reports the tip from the PR's last update as its base, though it checks
mergeability against the current tip. Otherwise a conflict is reported once two
polls in a row see it at the same commits, since the forge shows the previous
result until it rechecks. A commit the repository lacks also requests a sync of
the repository, once per head and base, so that the next poll can run the trial
merge.

An unfiltered watch without an assigned PR runs the
[`conflicts`](git.md#conflicts) check on each poll, as a cursor item named by
the branch. Work without a PR thus still learns of conflicts. The check leaves
out a target that already has HEAD's changes, as merged cleanup decides, since
merging could only repeat them. `conflicts` itself still reports them.

Decision: a branch's conflict is reported once for as long as its message
stays the same, whatever commits the check ran at. The message names the
target and the files, so a conflict that gains or loses files is reported
again, as is one that comes back after a clean check. Each new commit on the
default branch would otherwise wake the agent with nothing new to do.

An assigned PR leaves ordinary conflicts to the forge, which avoids duplicate
reports. The watch and the background poll then check the branch only for
[files changed on both sides](git.md#files-changed-on-both-sides), which no
forge reports, and only where the repository lists such files.

Once the assignment is done, neither the watch nor the background poll checks
the branch. The work is finished, and a failed check would only wake its agent.

A check of a head that an assigned PR merged at reports nothing. The default
branch has that head's work, though a rebase or squash merge took it under new
commits, which no Git comparison of the branches proves where the merge
resolved a conflict.

Each check against the default target is kept per workspace with its head and
target commits.

A conflict with another unfinished workspace's branch, which
[conflicts between spaces](git.md#conflicts-between-spaces) finds outside any
watch, is queued as a `merge_conflict` update on the workspace's branch. It
thus reaches the workspace's agent, or the coordinator that receives its
activity, through the same delivery. A workspace with an agent of its own also
alerts the agent of the nearest space above it, which coordinates the work.

### Cancel on conflict

A PR whose head conflicts with its base must be rebased before it merges, so
its CI at that head spends runners on results nobody uses. Decision: with
`[ci] cancel_on_conflict` on, the background poll that reports a PR's conflict
cancels the runs the forge attributes to the PR at that head that have not
finished. A push or tag run on the same commit names no PR, and its result may
still count, so it stays. It goes by the reported conflict,
never the forge's first guess, which a recheck may reverse. A conflict between
two unfinished branches does not count, since either could merge first.

Only a workspace assigned the PR, or that opened it, cancels, so a chat or a
parent that follows the PR spends no requests on it. The background poll thus
reads a PR the workspace opened for its conflicts too, as it does for its
merge. Its daemon is the one that
polls it. A cancel that fails is logged and not retried: the conflict is
reported once, and the runs it leaves only cost runner time.

### Failed lookups

An unavailable activity source is an explicit failure, never a passing check or
proof that a PR merges cleanly.

A failed read of a linked item keeps the item's last snapshot and reports
`lookup_failed`. An outage thus never fails the watch, or the Stop hook's wait
that reports it. A watch of an item named on the command line still fails, so a
mistyped item does not wait silently.

A local merge check reports a failure when the previous check succeeded or
reported a different error. The first check also reports any failure. A long
gap between checks gives no evidence of recovery.

A forge source's lookup failure reaches the agent once per outage, since each repeat
would start an idle agent's turn with nothing new. An outage varies its error,
as a request that times out becomes a host that does not resolve, and passes
between polls, so the error a failure names does not count. It reaches the
agent again only once its source recovers and fails anew. A source recovers
once it has not failed for the report interval, so a read between failures,
such as a forge host that resolves only at times, does not count.

A forge's rate limit makes polls wait instead of reporting lookup failures, and
the user gets one alert. A lookup failure would ask an agent to act on what only
time fixes.

A branch check whose worktree's directory
[stalls](repositories.md#stalled-directories) reports nothing either: the last
observation stands, and the daemon tells the user of the stall. Heavy memory
pressure can stall checks for hours, and each failure would wake an idle agent
with nothing to do.

## Cursors

### A cursor per item

A watch keeps a persistent cursor per space and item, and reports what
changed between its reads.

Linking an item starts its cursor from a read made then. An agent that begins a
new session, rather than continuing or forking one, registers as such. Before
its command runs, the daemon starts each followed item's cursor again from a new
read. The watch treats discussion and edits through that read as seen.
The agent gets its subject in its first message and later assignments
through [assignment delivery](#assignment-delivery). The watch still
reports failed checks, conflicts and changes to the item's state.

The daemon numbers its reads in order. A poll that began before the latest
read a cursor took, from a new start or another poll, is dropped whenever it
finishes, since it may show the item as it was before that read. A read taken
from another machine tells only the second it began in, so it orders against
the cursor's reads by time, and one that began in the same second counts as
later.

The write that records a poll checks and notes the reads the cursor took, so
they change together, even when the wait that queued the write times out. The
background poll forgets the reads of spaces that are gone, but keeps those
noted since it listed the present spaces.
`crates/shoal-links/specs/cursor.qnt` models this order, and its invariant
keeps a cursor from going back to an older version of its item.

A watch of an item the space does not follow, or whose first read failed,
reports existing activity on its first read. Cancelling the watch discards that
cursor.

### Deliveries

Unacknowledged deliveries persist with the cursor, so a timeout or disconnection
cannot discard unseen updates. The CLI acknowledges them after successful
output.

Shoal stores deliveries apart from what the cursor saw of each item.
Hook deliveries and wake checks read queued updates without reading
discussion history. To recognize a [merge result](queue.md#bookings) waiting behind
an earlier delivery, the queue also compares the cursor's item state and
run finish time with the background poll's.

### Waits

Waits in a workspace share its cursor, so a newer wait supersedes the running
one before it takes updates. An acknowledgement that arrives while a newer wait
runs leaves the updates pending for it. Competing waits would consume updates
the agent never reads.

Waiting neither resumes stopped agents nor grants merge permission. Agent
instructions direct agents to handle updates and wait again.

## Merge runs

An agent that slept or finished never heard that its merge broke the default
branch, and two agents then found and filed the break twice. Decision: with
`[pr] watch_merge_runs` on, Shoal follows the default branch's CI runs for the
merge of each PR a space links as assigned or opened.
[Merge runs](../reference/links.md#merge-runs) says what the space sees.

The background poll reads an opened PR, which no watch follows, only until it
sees the PR merge or close. It neither reports nor logs the PR's other activity,
since an opened link does not ask for it.

The first read that sees the merge while the space owns the PR starts a
persisted lookup of the merge commit the forge reports. Assigning a merged
related PR starts the lookup even if the agent already acknowledged the merge.
The background poll can start the lookup while the watch holds older updates.

A space can take ownership of a related PR after the cursor or background
baseline recorded its merge. If the assignment read fails or the link changes
to `opened`, cleanup waits for the background poll to start the lookup from
the saved merge. This works even when the space has stopped reading the PR.
Shoal keeps each lookup record after the lookup ends so later polls cannot
restart it.

The background poll lists the commit's runs for a fixed ten minutes, since a
run that has not started by then is not coming. It links each run as related,
so the linked run's watch reports its end through the paths every update takes.
Shoal starts the run's activity baseline empty when it links the run. The log
then records the finish even if the first poll already sees a finished run.

The lookup and its unfinished runs keep the space from unattended removal. A
done space thus stays to hear them, however long a run waits for a runner.

Lookups are keyed by their commit, which a PR or a push names.

### Superseded merge runs

Under `[ci] cancel_superseded`, a newer default-branch head cancels the
older heads' runs, so a merge commit's runs may never finish. Decision: such a
lookup lists the default branch's runs and takes, of each workflow, the first
run on a commit that contains the merge, which a later merge's run does. A
cancelled run that a later one follows was superseded, so it neither fails nor
ends the wait. The checkout's history tells which commits contain the merge,
since no forge lists runs by ancestry. The lookup goes on listing past its
window while a run it linked has not finished, since a cancel can come at any
time before then.

A listed run on a commit the checkout lacks, such as one another machine's
merge pushed, has unknown ancestry. The lookup asks for a sync and keeps listing
for up to an hour after the merge, so it neither misses that run nor holds the
space for a commit that never arrives, such as one force-pushed away.

### Local merges

A repository that merges locally hears of a broken default branch through the
same path. A `shoal merge` that pushes the default branch starts the same
lookup for the commit it published. It starts once the merge's push step
publishes the commit, or once a [recovered merge](git.md#recorded-merges)
finds that the remote branch holds it.

The lookup lists the runs on the forge of the first URL Git pushed to on a
network host, so a push only to local repositories starts none. A poll that
cannot find that host's forge tries again until the window ends, then ends the
lookup. A host that serves no forge thus never keeps the space.

## The merge queue

With `[merge.queue] enabled`, a repository's PRs reach the default branch
only through a batch whose gating checks passed on the exact commit the
default branch moves to. [#6085](https://git.henriknordvik.com/HN05/shoal/issues/6085)
holds the whole design. No daemon stores the queue's state. The forge holds it:

- A PR is queued while it carries `[merge.queue] label`, added by the user's
  login. Queued PRs are ordered by the time the label was added, then number.
- The branch `shoal/queue/<default branch>` holds the batch in flight, a
  candidate that replays PRs onto the default branch's head.
- The queue's record names the candidate's tip, its base, each PR's head and
  replayed last commit, and whether it is landing.
- The commit statuses on the tip say how the batch did. A candidate passed
  once every context in `[merge.queue] checks` succeeded, and failed once one
  failed.

### Queueing a PR

Every machine must read the same queue, so Shoal reads `[merge.queue]` and
`[merge] method` only from the repository config on the remote default branch,
as the checkout last fetched it. A workspace's own file or a machine's local
config would let an agent's branch turn the queue off for its own merge.
Until a fetch records which branch is the default, a merge looks it up on the
remote and is refused when that fails, so an unknown branch never lets a merge
pass the queue. Status lines read no queue until then.

`shoal merge` of a PR, and `--auto`, add the label instead of merging, and
`--cancel-auto` removes it. Decision: the daemon adds the label with the
user's login, whoever asks, since the queue counts only that login's label. An
agent's merge still passes its `merge` permission first, bound to the PR's
head, and the label goes on only while the head is the approved one. Shoal
reads the head again once the label is on, and takes the label off and fails
when a push moved it meanwhile. A label carries no method, message or branch
deletion, so a merge that asks for one the queue would not apply is refused
rather than dropped.

Adding a label the PR carries records no new addition, so a label that should
count again must come off first. A PR keeps its label, and with it its place in
the queue, only while the label counts and the forge's timeline shows it was
added at the PR's current head. A label another login added, one a later push
outdated, or one whose head the forge cannot tell comes off, then goes on again
with the user's login. A push resets the PR's place, since the queue would
otherwise test a head nobody approved at that place.

Only an open, ready PR into the default branch joins the queue, since the
queue merges into the default branch alone. A forge must offer every
capability in `merge_queue::CAPABILITIES`, the one list the driver checks too,
or `shoal merge` refuses and names the one it lacks, rather than leave a label
for a queue that never runs. `--cancel-auto` takes the label
off any PR, so a PR that left those conditions can still leave the queue.

A local merge into the default branch is refused, since it would put commits
no batch tested there.

A PR is queued while its label counts: the open PRs carrying the label whose
last addition the user's login made, ordered by that addition's time, then by
number. Status lines and the `queued` set filter read this through
`merge_queue::queued`, which the driver shares. Which PRs a batch in flight
holds comes from the driver's record.

### The decision

A pure function in `shoal-links`, `merge_queue::decide`, takes a snapshot of
that state and returns the next step. It reads no store, forge or clock, so
every machine takes the same step from the same state. Building a candidate
is no forge write, so the decision asks for each candidate it needs with a
`Build` step, and the caller replays it, reads its statuses and decides again.

The record is a claim. Anyone who can push may write it, and the driver lands
with the user's login. So the decision trusts a record only once the caller
has rebuilt the candidate from the record's inputs and found the same tip and
the same replayed commits. A record that has not matched is stale, and it
never lands a commit or marks a PR merged.

The decision takes the first step that applies, in this order:

1. **Finish a landing.** When the default branch contains the record's
   verified tip, it marks each recorded PR merged at its replayed last commit,
   then removes its label without a comment. A PR whose head moved after the
   land is not marked merged: its label goes with a comment that names the
   commit its earlier head landed as. Parts already done are skipped. The
   queue branch and the record go last.
2. **Remove a label.** A labelled PR leaves the queue, with a comment, once
   its head moved after the label was added, its own checks failed, it is a
   draft, its base is not the default branch, or it closed unmerged. A PR
   that merged outside the queue loses its label without a comment.
3. **Continue the batch** while it is current: the queue branch is at the
   record's tip, the record's base is the default branch's head, and every
   recorded PR is still open, labelled at the recorded head and free of a
   removal reason. A PR admitted later, a check pending again or a changed
   `batch_size` leaves it current. A passed batch lands. A failed batch is
   replaced by the candidate of its recorded PRs' front half, and a failed
   batch of one PR removes that PR's label.
4. **Start or replace a batch** from the first `batch_size` admitted PRs. A
   PR is admitted once no check on its head is pending or failed and the
   gates `shoal merge` applies hold; until then later PRs pass it. A
   candidate with a failed gating status is never pushed again: the decision
   halves it until one has not failed, and removes the label of a PR whose
   candidate alone failed or whose replay conflicts. Without a PR to batch, a
   stale queue branch and record are deleted.

A rerun that passes on a failed candidate lets that candidate land, since the
decision reads the statuses on that commit.

### The record is the queue's lock

Each push names the value it expects of each ref it changes, so two machines
that act at once cannot both succeed. Git checks no expected value of a ref
the push leaves unchanged, so the record is the queue's only lock: every push
that starts, replaces, lands or deletes a batch changes the record and
expects it as the snapshot read it. The land fast-forwards the default
branch, expecting the record's base, and rewrites the record as landing in
the same atomic push. A replace decided before the land then fails rather
than overwrite the landed record and lose its PRs.

A queue branch moved without its record makes the batch stale, and a landing
finishes from the record whatever the branch holds. The record's ref and
format belong to the daemon's queue driver.

### The driver

The machines that register the repository and hold the user's login for its
host rank themselves as [shared polls](#shared-polls) rank pollers, by the
same fixed hash of the repository's URL on its forge and the machine's ID.
Each machine's own remote may spell the URL otherwise, so the rank never
hashes it. The first in
rank takes the steps. The k-th takes over after k grace periods without
progress, and continues from what the snapshot shows.

[The merge queue spec](../../crates/shoal-links/specs/merge_queue.qnt)
models the decision on two machines, with restarts that drop a decided step,
pushes of the PRs, labels the user removes, a default branch that moves
outside the queue, and a forged record. Its invariants:

- The default branch moves only to a candidate whose gating checks passed,
  unless the user moved it.
- A PR is marked merged only at a commit the default branch holds.
- A queued PR never leaves the queue without its label being removed.
- A candidate that failed is never pushed again.
- A PR whose head landed is merged, or its landing record still names it.

## Views

Item views let agents read issues and PRs without knowing the forge. The daemon
reads them through the forge's API with the account a read uses, or anonymously
without a token.

Views include the logs of failed CI jobs where the forge serves them. The
daemon fetches them with the workspace's agent account and returns bounded
tails with the job's URL, so scoped callers never need forge credentials.

### Frame-sized responses

No response outgrows a protocol frame. The daemon sends a view whose discussion
exceeds a frame in pieces. Viewing a run reads every page of its jobs, and the
daemon sends them, and listed runs, in frame-sized pages. Each failed job's log
is one request, named by job ID, as for a PR.

## CI actions

Agents rerun failed and cancel running CI jobs through the daemon, as the agent
account and under their scope. Each action is recorded as an `item_changed`
event.

Each forge's own job API carries the actions out. Shoal does not sign in to a
forge's web UI, so it uses no web UI route, even where the API lacks an action,
such as Forgejo's approval of a waiting run.
[Rerun or cancel](../reference/ci.md#rerun-or-cancel) says which forges do
what. Forgejo's API reruns jobs only from release 17, which Shoal reads from
the server's version.

### Started runs

Agents also start workflow runs on the branches whose runs they act on, on every
forge. A started run is not a rerun of a PR's checks. On Forgejo it has no head
commit or event, so it cannot replace the rerun Forgejo lacks before 17.
Elsewhere only a run on the PR's head commit reports checks there.

### Scope

A scoped process acts on the runs
[What an agent acts on](../reference/ci.md#what-an-agent-acts-on) lists. The
daemon reads a run's branch from the run before it acts.

A run of another repository follows the rule for
[other repositories](forge.md#other-repositories): anyone reads it, and only
the user acts on it, with the user's own logins.

### Runs that wait for approval

Forges hold the runs of fork and first-time contributors' PRs for approval,
which leaves such a PR without checks. `view` reports the waiting runs beside
the checks, and a PR's status line counts them as pending. The checks stay exactly what the forge reports, so
watches and their wake-ups do not change.

Approving lets outside code run. Like merging, it is therefore the user's, with
their own login. A scoped process approves as the agent account only as its
`ci_approve` permission allows.

## The crate's boundary

The `Links` service keeps the watches' running waits. It finds where a
request comes from and the repository it acts in, and reads the forge. It also:

- links items to spaces under their relations, and keeps the spaces' PR
  watches, merge acknowledgements and merge runs,
- polls linked items, in watches and in the background, and takes its turn
  in the polls a network's machines share,
- starts, reads, reruns, cancels and approves CI runs,
- lists and deletes the forge's branches, and reads failed check logs and item
  views,
- applies actions to linked items as the space's own changes, with the
  warnings, bindings and review gate of their merges,
- moves the workspaces stacked on a base once the base's work merges,
- opens issues and PRs and reverts merged ones, or proposes them where a
  permission asks, and runs the pushes an approval starts,
- delivers the activity to agents, or through the hub to coordinators on other
  machines.

The approvals subsystem calls the service to decide a proposal or finish its
push. The spaces, permission checks, the agents' records and messages, the
approval requests' records and routing, the reviews and the hub stay with the
daemon, which the crate's interface reaches. Whether an idle agent is due a
wake is the agent queue's.

The crate keeps what spaces link, and what their watches and polls saw of
each item, as record kinds the store holds in memory, as
[live state](daemon.md#live-state) describes. A space's records go with the
space. The records of Shoal's own assignees on an issue belong to the issue,
which no space owns. A read takes the live state, or a `Read` where it also
reads another subsystem's tables. Other subsystems call the crate's record
functions in their own transactions.
