# Reviews

A review binds a commit to a set of findings. [Local review](../reference/reviews.md)
collects the findings, [review gates](#review-gates) enforce coverage
and [publishing](#publishing) shares the result on the forge. The
[approval gate](gate.md) decides whether an agent may take an action.

## Reviewers

Run the reviewer as an ordinary queued agent so the user can attach,
discuss findings and resume it. Keep the built-in mode light because
a worker may occupy a heavy slot waiting for its review. Repositories
can extend the review rule in `.shoal/rules/review.md`.

Give the reviewer a separate checkout at the requested commit, with
read access and a hold. Skip branch creation and setup. This isolates
uncommitted edits and keeps every finding tied to the version reviewed.
The daemon moves the checkout between rounds. A read-only reviewer
cannot remedy a [disk warning](protection.md#warnings), so skip that wake.

Return from a request once the review is recorded. Creating a checkout can
wait for the Git gate or a seed build for as long as the machine is busy,
and a caller that gives up then cannot tell whether a review exists. So the
request records the reviewer's workspace without its worktree, reads the
reviewed commits from the repository's checkout, and leaves creation to the
preparation its reviewer's launch begins, as for any new workspace. A wake
before the worktree exists rewrites its creation plan in a transaction that
finds the creation claim free, so a later creation reads the new commit. A
creation under way already read the old one and may wait as long as a seed
build, so a request then starts a new reviewer instead of waiting for it.

The [queue](agents.md#agent-tiers) chooses a new reviewer's profile after the
request returns. A pending review therefore shows the agent its reviewer has
now, and the write that ends the review records the agent that wrote it.
A reviewer that never finished a review holds no findings, so a retried
request lets the queue choose again.

For an explicit start, put the review request before any extra prompt
and append mode instructions. Record a prompt from another space as
[influence](#influence) before launch.

### A request wakes the reviewer it has

Reuse the latest reviewer of the same work to preserve context across rounds.
It keeps its profile even when the author has since switched into its
[family](agents.md#avoided-families), since it holds the earlier findings.
Start fresh for an explicit review-mode start, a request that names a
different agent, a missing workspace or an [influenced reviewer](#influence).
Never move a checkout under a pending review of another commit. Name the
review the caller can wait for or cancel. Also refuse machine moves that
would separate a pending review from the workspace it covers.

Hold the [claim](daemon.md#claims) from planning through delivery.
Bound the waits to acquire that claim and the Git gate. Never time out the
whole request in the middle of recording a review or moving a worktree.
A retry must distinguish a recorded request from a delivered one.
Start a reviewer that never launched and resend a wake still recorded
as untold, even for the same commit. A failed explicit review-mode
launch cancels its review.

### A reviewer that stops writing

An agent stopped between turns restores without a prompt unless an alert
waits for it. A restore asked for by a resume, or one that claims the saved
agent, therefore queues an alert to continue the pending review in its own
transaction. A restart queues it once the old agent stopped, so that agent
cannot take it. Leave out a review whose request never reached the reviewer,
since its checkout may still be at another commit.

Report a reviewer that stays idle with its review pending to the review's
requester rather than only waking it, since whatever ended its last turn can
end the next. A PR it follows and the fixes of its findings do not count as
something to wait for: neither continues the review. Record the reported turn
on the review, so a daemon restart repeats nothing.

### Findings and submission

Route requests by workspace and review number. Only the owning machine
knows the internal ID. Store each finding as a [thread](coordination.md#threads)
in the reviewed workspace so editors, code tracking and replies work
the same way as for other threads.

Hold new and reopened findings until submission. Deliver the summary
and findings together to wake the author once. Check the expected
pending state inside the transaction so only one of submit and cancel
can finish a review.

Typed outcomes let the next reviewer check the edits behind `fixed`
and reopen a finding with a reason. Across repeated rounds, include
the files that attracted the most findings in the
[design question](../reference/reviews.md#the-design-question).
Count requests for the same head as one round, including all agents and
members of the series. This surfaces patterns without imposing a limit
on rounds.

### A disputed blocker needs the reviewer's agreement

The holder settles a blocker as `fixed` or `duplicate` alone, since the next
review checks a fix, and a duplicate leaves its original open. Settling one
any other way disputes the reviewer's claim. So the resolve proposes the
outcome instead, in a post whose Agree and Disagree choices wake the
reviewer. The finding stays open, and keeps its review from attesting, until
the reviewer or the user agrees. A disagreement keeps it open. The user's own
resolve needs nobody's agreement, since the attestation guards the user's
judgment.

Only the finding's reviewer agrees for the reviewer. Shoal records what a
reviewer was told and nothing of another space, so an agreement from a space
the finding was forwarded to is refused.

### Wrong claims are fixed in the rules

A finding resolved `false-positive` stays with its review. Later reviews of
the same work read it with the earlier reviews, and reviews of other work
never do. A wrong claim that keeps coming back shows a rule that is unclear,
so the fix goes where the rule is stated, such as the `review` rule or the
repository's own instructions. A store of claims beside the repository would
grow without an owner and outlive the code it describes.

## Reviews commit by commit

By default the review covers the whole change. Commit mode bounds each
review to a patch against its parent so a later round can concentrate
on changed patches. Keep a single review for a single commit or a
series containing a merge, which has no unique parent patch.

### One request writes a review of each commit

Start at the [diff base](../reference/branches.md#diff) and record
pending reviews in order, with the first as lead. Check out the tip
for context but direct findings and submission to the oldest pending
member. Attribute a regression to the commit that introduced it even
when it becomes visible later. Cancelling a member cancels all pending
members.

A wait watches the requested review. Removing its workspace also removes
the review and wakes the wait. For a series, the wait also watches the
lead that each member names. A membership change wakes waits for both
the old and new series. The wait checks all members again after it starts
watching a series. It reads the full review and checks Git HEAD only once
the series ends.

### The agent hears of a series once

The reviewed agent receives a series in one alert, once its last review ends,
as it receives a single review. The alert names each finding's commit. The
submit or cancel whose transaction leaves none of the series' reviews pending
delivers it, so a submit and a cancel that cross deliver it once.

### A head is attested commit by commit

A head is attested once every commit of its series is. One pure decision gives
the first commit the reviews leave unattested, from the reviews of each
commit, as [one decision attests a commit](#one-decision-attests-a-commit)
says. A review of the whole change at the head counts for each commit. The
series starts from the base its newest request recorded, since the workspace
of a PR reviewed without one sits at the PR's head and knows no base. Whether
each commit builds is not attested: the reviewer only reads.

### A commit's review carries over by its patch ID

A review of one commit attests any later commit with the same patch ID, as a
review of a whole change carries over to a
[replayed series](#an-attestation-carries-over-to-a-replayed-series). So a
rebase keeps every commit's review, and a changed commit loses only its own.
A later commit whose patch ID is unchanged keeps its review too; the reviewer
of the changed commit raises what the change breaks there. A request sends
only the commits without such a review among those the gates read, and all of
them when every commit has one, since it then asks to review them again. For a
PR reviewed without a workspace, the gates read only the newest reviewer's
reviews, so a new reviewer receives every commit.

### A fix amends the commit that caused it

The agent fixes a finding in the commit it is on, with a fixup commit and an
autosquash rebase, so the series stays reviewable commit by commit. The next
request lists each earlier finding with its commit, and the reviewer checks a
`fixed` finding against that commit's new version.

## Reviews of PRs and chats

### A PR is reviewed in its workspace

A review of a PR reviews its fetched head against its base. Its reviewer runs
below the workspace that owns the PR's branch, or for a fork's PR the one at a
commit made for it, so that workspace's reviews and gates cover the PR. A
scoped caller reads the PR as the agent account, and the user with their own
logins.

### A PR without a workspace gets a reviewer of its own

A PR no workspace owns gets a top-level reviewer, whose review is of the
reviewer's own workspace and whose findings the user holds. So a forge
request, such as a trigger's, needs no workspace that would only hold the
review. Its newest reviewer's reviews decide the PR's merge gate.

A scoped caller's reviewer of such a PR goes below the caller's space
instead, since a scoped caller creates nothing outside its scope. A request
of a PR whose workspace the caller's scope does not reach is refused.

### A chat reviews its linked PR

A chat has no worktree or branch, so it has no changes of its own to review. A
request from a chat reviews its one linked PR. A chat's reviews are those of
its linked PRs. The daemon finds them in the workspaces of the chat's
repository, and answers within the caller's scope: a listing holds those in
workspaces the caller reads, and a cancellation or publication takes one in a
workspace the caller controls.

## Reviews a space writes

### Every review works the same

The user, or an agent within its scope, reviews a workspace's work as the
reviewer does. So what the agent receives, and what the gates count, does not
depend on who reviewed.

### A pending review collects comments

A written review is a review record that names its writer, who writes it
pending. A thread the writer opens towards the workspace without a kind joins
it as a `review` thread. Its posts wait, and it is numbered so editors show
it. The submit delivers the comments with the summary in one alert, as a local
review's findings arrive, and records the workspace's HEAD.

A thread joins the review by the review being pending, not by a `--kind`. A
comment with a severity towards a workspace below starts the review, so an
editor's first comment can start it and a submit action can send it. An
explicit kind opens an ordinary thread outside the review.

A comment keeps its own version of the file, so it may point at unsaved lines.

### The writer resolves its comments

The writer, as the opener, resolves each comment after it checks the changes
attributed to it. Only a reviewer's findings are the holder's to settle. A
reviewer neither reopens these comments nor learns from them.

### Removal drops a pending review

Removing the reviewed workspace, or the writer's or reviewer's space, drops a
pending review. A restore could never submit its comments.

## Influence

### The attestation catches mistakes

The reviewer is a space below the workspace it reviews, so the reviewed agent
controls it as any space below: it can message it, start it with a task,
convert it or change its permissions. Shoal leaves that control in place, and
attests only a review the reviewed agent did not steer. The attestation
catches an agent's mistakes, such as arguing a reviewer out of a finding, and
not malice, since [scope is cooperative](overview.md#scope-is-cooperative).

### What influences a reviewer

A request from any space's process influences the reviewer whose space it
names when it tells the reviewer's agent something: a message, a thread opened
with it, forwarded to it or that it is invited into, a post a thread delivers
to it, a start in its space with a task, a prompt, a fork, a mode or
permissions, a conversion, or a restart or resume that changes its
permissions. A thread delivers a post to its opener, its holder and the
spaces that linked it, so a reviewer invited into another's finding hears its
posts as any. Posts in the reviewer's own findings, their outcomes and
requests that only stop, start or wake it are none. Neither is anything the user does, since the attestation guards the
user's own judgment.

Shoal records each influence on the reviewer before the request acts, so a
crash never leaves an influence unrecorded. A message to every agent names no
space, so Shoal records it on every reviewer the sender reaches.

An influence touches the review the reviewer writes, and each of its finished
reviews with findings still open. A reviewer agrees to settle a blocker after
its review is submitted, so an argument then must leave that review
unattested too.

The reviewer's agreement to settle a finding brings every earlier influence on
it into each review that counts the finding: its own, and each later review
that reopened it. The holder may reopen a finding it resolved after the
influence came. A later review by another reviewer receives copies of those
influences on its own reviewer, which a request then wakes no more. An
influence new to a review withdraws the user's vouch for it, so the user
vouches again over all of them.

### The user vouches for an influenced review

The user may vouch for a review whose reviewer was influenced, with
`shoal review vouch`, after reading what the influence was. The review then
attests again. A vouch covers the influences made before it, so a later one
leaves the review unattested until the user vouches again. No agent vouches,
since the vouch attests the work of whoever influenced the reviewer.

### An influenced reviewer is not woken again

A request never wakes an influenced reviewer, and starts a new one instead. So
a reviewer's later rounds never inherit what the reviewed agent told it. The
write that records the woken reviewer's review checks this again, so an
influence that comes after the request found the reviewer starts a new one
too.

## Review gates

### One decision attests a commit

Use the [same decision](../../crates/shoal-reviews/src/attestation.rs)
for enforcement and reporting. Evaluate in this order.

1. Fail if a finished review still has unresolved threads it opened or
   reopened. A later approval cannot settle another review's findings.
2. Wait while a reviewer agent is writing. A writer's private draft
   has no recorded commit yet.
3. Accept the newest covering review free of influence or vouched for
   by the user. Otherwise the commit lacks attestation.

A finished reviewer review covers its commit once its findings are
resolved. A written review needs resolved comments or, if it has no
comments, an approval. A summary alone leaves coverage unchanged.

### An attestation carries over to a replayed series

A review that would attest its commit also attests a later commit whose
series replays the reviewed one change for change, such as after a rebase
onto a newer default branch. Shoal compares the patch ID of each commit of
the two series, from each one's base, whitespace and binary content
included. So a rebase needs no new
review, and a series with a new, changed or merged commit does.

### A gate refuses an unattested commit

Each gate that `[review] require_for_pr`, `require_for_ready` or
`require_for_merge` turns on refuses a commit without success. The refusal
names `shoal review request`, which starts a new reviewer after an influenced
one, and starts no review itself.

## The review status

### A head's reviews give its status

The forge's `shoal/review` status reports coverage on draft and ready
PRs. The gates enforce it. [Aggregate the series](../../crates/shoal-reviews/src/attestation/status.rs)
in order of precedence.

1. Fail for open findings, influence that prevents coverage or a commit
   with only a cancelled review.
2. Report pending for a running reviewer.
3. Succeed if every commit passes. Fail for partial coverage.
4. Otherwise leave the head without a status.

### The poll reconciles the status

Compare context, state and description on each poll of assigned and
opened PRs. Include opened PRs even when other watch settings would
skip them. This catches resolutions after restart without posting the
same result repeatedly. Forge checks omit links, so a publication link
alone cannot trigger a new status.

Also post immediately after a push from PR opening or an approved push
so a replayed series can show success without waiting for the poll.

### The machine with the reviews posts

A PR's reviews are those of the workspace a review request of it finds: the
one that owns its head branch, or for a fork's PR the one at a commit made
for it, else the PR's top-level reviewer. So a space that links a PR it does
not own, such as a chat, posts the statuses of the reviews that owner keeps.
The machine that keeps those reviews and polls the PR posts, as the agent
account.

## Publishing

### A review is published on request

A review lands as local threads, and `shoal review publish` posts it to its
PR. So the agent or the user reads a review, and may edit its findings, before
the PR's other readers see it, and a review that a space or the user wrote
publishes the same way as a reviewer's. A review a trigger started publishes
itself once finished, since the forge asked for it and nobody reads it
locally first. Whoever controls the reviewed workspace may publish its
reviews, as whoever may act from a space may comment on its PR.

### A published review is of the commit it covers

Shoal posts each review as a forge review of its own commit, with line
comments on the lines of that commit. So a review of an older commit, or of
one commit of a series, keeps its findings on the lines they are about, and
the forge marks them outdated where later commits changed those lines. The
forge serves only the diff of the PR's head, so Shoal places the comments on
the diff Git gives from the commit's merge base with the target branch, which
is the PR's diff at that commit. A forge whose line comments name no commit
gets every finding in the body instead, once the head has moved past the
commit.

### A series publishes together

Publishing one review of a series publishes the series' other finished
reviews, in order, as the agent hears of the series at once. A review still
being written holds the whole series back, and a review that fails to publish
stops the series there, so the forge never shows a series with a gap that a
later publish would fill out of order.

### A review is posted once

One publish runs at a time, from its read of what is published to its record
of what it posted, so two requests never both post a review. A review the
forge received counts as published even when what followed failed, such as
reading the PR back, since posting it again would repeat it on the PR. The
record says a post is under way before the post starts, so a crash, or a
failed record of the outcome, leaves the review unconfirmed, which a later
publish refuses instead of guessing. A post whose answer was lost, such as one
that timed out or whose answer did not parse, also stays unconfirmed: the
forge marks such a failure `Unanswered`, since only a refusal proves the
forge did not take it. `crates/shoal-reviews/specs/publications.qnt` checks
that a review reaches the forge at most once and a series in order.

### A finding goes inline only at the reviewed commit

A finding becomes a line comment only where its lines are those of the
reviewed commit. A comment written before later commits points at another
version of the file, whose line numbers may name other code at the reviewed
commit, so it goes in the review's body with its location instead. So does a
comment on a file with uncommitted changes or on an editor's unsaved buffer,
whose recorded version differs from the file at the reviewed commit, though
it names that commit, and a comment on a file whose version Shoal did not
keep, such as one too large.

### A published review neither approves nor requests changes

Shoal posts as the workspace's agent account, and forges refuse an approval
or a change request from a PR's author, which that account usually is. The
review gates enforce the reviews, so the forge review only informs.

### A published finding links to its forge thread

Publishing links each finding it placed as a line comment to the forge
thread that comment starts, unless `--no-sync`. Not every forge's answer to
a review names its comments, so the link records the line comment it
posted, and the next sync pass finds it among the agent account's comments
by its file, line and text. A pass that cannot read the forge leaves the
link pending for the next one, so a failed read never loses the sync. A
finding in the review's body has no thread, so it does not sync. The link
is a record of its own, which goes with its review.

### One pass reconciles both sides

Each poll of an open PR a space follows runs a sync pass in the workspace
whose reviews the PR's are, as the review status finds it. One pass runs at a
time. It reads the PR's forge threads once, and for each link one pure decision, over the thread's
comments, the finding's posts and what the link recorded as carried, gives
the posts and resolutions to make on each side. So the forge needs no
webhook, and a pass that finds nothing new changes nothing.

- A forge comment by anyone but the agent account becomes the user's post in
  the finding, naming its author, so it wakes the holder and the reviewer as
  any post does. The agent account's comments are Shoal's own.
- A post in the finding becomes a reply in the forge thread, as the agent
  account, naming its sender.
- A resolve on the forge by anyone but the agent account settles the finding
  as `dismissed`, naming who. Only people with access to the PR resolve its
  threads, so it counts as the user's agreement, and a dismissed blocker
  needs no reviewer's.
- Settling the finding resolves the forge thread, and reopening either side
  reopens the other, where the forge resolves threads through its API. A
  settled finding takes no post, so a reply on the forge waits until the
  finding reopens; a reopen on the forge reopens it before its reply lands.

The link records each post before the pass makes it, so a crash leaves a post
undone rather than made twice, and takes the record back when the post fails,
so the next pass makes it. A resolution is recorded once made, since a pass
that finds it made only records it. A pass reads the forge at once when a
finding holds a post the forge lacks or a link awaits its thread that the last
read did not already try, and otherwise at most every two minutes, since a
forge's poll does not always show a resolve or a reply. So a link the forge
never shows, or a reply it keeps refusing, costs a read only every two
minutes.

### People's forge reviews import as written reviews

A sync pass also imports each review someone other than the agent account
submitted on the PR, as a finished review of the owning workspace by its
author. So a colleague's review on the forge reaches the agent as a review the
user wrote would, and its line comments become threads that sync both ways.
An imported review is keyed by its author, submission time and verdict, so a
pass imports each once. GitLab and Bitbucket report only each person's current
verdict, without a time, so a verdict there imports when it changes, and one
that returns to an earlier verdict does not import again. The first read of a PR records the keys of the reviews it
already holds as the PR's baseline, which imports skip, so a workspace imports
only reviews written after it started syncing, not the PR's whole history.

An imported review covers the commit the forge says it reviewed, and none
where the forge names no commit, since the workspace's HEAD may hold commits
the forge never received. A thread resolved on the forge when it imports is
dismissed on the next pass. An imported review covers its commit only when
its author's login is the user's own, since the attestation guards the user's
judgment, and anyone with access to the PR can approve it there, or comment and
resolve the comment. Anyone else's comments still block the gates while they
are open. An import whose forge names no commit, as GitLab's verdicts and
Bitbucket's reviews come, neither covers nor blocks a commit, since the gates
read a review by the commit it covers; its threads still sync and reach the
agent.

### The poll leaves out what the sync delivers

The import and the sync deliver a forge review with its threads, which the
agent answers in. So the poll, both the background poll's record and the
watch's cursor, leaves out of the owning workspace's activity the readings
they deliver: a new review by anyone but the agent account, and a new line
comment in a thread linked to a finding or one that opens a thread in such
a review. Every forge's poll marks those parts of its reviews, each line
comment with the thread it is in.

The poll still reports edits, replies in threads no finding links, PR
comments and the activity of a chat's PRs. It also reports GitLab's and
Bitbucket's verdicts, since they carry no time and the import skips one a
person gives again. It leaves out nothing until this daemon's sync has read
the PR, which names the agent account, and recorded its baseline, since the
import delivers nothing before. A review the poll leaves out arrives with
the sync's next read, at most two minutes later.

## Reviews across machines

### A review lives with its workspace

A review lives on the reviewed workspace's machine, where the gates read it.
Its comments live there too. A space that reviews a workspace on another
machine has its comments opened there. They are numbered in the workspace, as
the user's are, and name the space as their opener, since the space's own
numbers belong to its own machine.

### The workspace's machine knows of a pending review

Only the workspace's machine knows whether the space has a pending review
there. So a thread the space opens towards that workspace without a kind asks
that machine first. Without a review, the thread is a question in the space's
own space. While that machine cannot be asked, the thread is refused unless it
names a kind.

### The writer's machine reaches every review

Only the machine that keeps a review knows whether the space wrote one there.
So the writer's completion, removal, their undo and its restore reach every
other machine as a request. The hub holds the request while a machine is
offline.

A disposable space in which no agent started, such as a CI job's
workspace, wrote nothing elsewhere, so its removal tells no machine. Its
package marks whether an agent started in it, so a space handed over,
copied or imported after an agent started tells every machine of its
removal.

The writer's waiting comments on another machine keep it from cleanup, as its
threads here do. Its machine reads them from what that machine reports to the
hub.

To find the writer's only pending review, its machine asks every other machine
that runs a space it sees, and acts on the review there. A machine that cannot
be asked is left out, since nothing it keeps can be submitted or cancelled
until it returns.

## Review tools

A [review command](../reference/run.md#review-commands), such as tuicr, owns
its storage, its exports and its forge login. Its feedback reaches an agent
only when the user hands it over.

## The crate's boundary

The crate holds the reviews. A review request asks the spaces for the
reviewer's workspace, and its caller launches the reviewer's agent, as any
start does. The crate runs no agent of its own.
