# Reviews

This file covers `shoal-reviews`: reviews by reviewer agents, the reviews a
space writes and the review gates. [Reviews](../reference/reviews.md) says what
each does; this file gives the reasons. [The gate](gate.md) covers the gate
agent, which decides approval requests.

## Reviewers

### The reviewer is an agent

A reviewer is an ordinary agent in the built-in `review` mode, which
`shoal review request` starts or wakes. So a review runs, waits in the
[queue](queue.md), stops and resumes as any agent does, and the user can
attach to the reviewer and talk the review through. The mode is light, since
an agent waits on the review, and config cannot change it, since a request
relies on its shape. Its `review` rule gives the review's style, which a
repository extends with `.shoal/rules/review.md`.

When `shoal start --mode review` includes `--prompt`, the daemon puts the
review request ahead of that text in the reviewer's prompt. The worker
then appends the review mode's instructions as for any other start.
Before launching the reviewer, the daemon records a prompt from another
space as [influence](#influence) by that space.

### The reviewer reads the reviewed commit

The reviewer runs in a workspace of its own at the reviewed commit, without a
branch or setup, below the workspace whose work it reviews. So it never sees
or changes the agent's uncommitted work, and it goes with that workspace. Its
mode denies pushes, merges and new issues and PRs; it only reads, and a
suspicion only a run would settle goes into its finding. Its space therefore
has read access, with a hold, to its worktree, which the daemon moves to each
new head. Since it writes no worktree, a
[disk warning](protection.md#warnings) does not wake it.

### A request wakes the reviewer it has

A request finds the newest review of the same work by the same agent. When
that reviewer's space still exists, the request moves its workspace to the new
head and wakes it with a message, so a later round keeps what the reviewer
understood. A request for another agent, or a start in the `review` mode,
starts a new reviewer, and so does a request whose reviewer was
[influenced](#influence). While a reviewer still writes a review of another
commit, a request is refused, naming the review to wait for or cancel. One
pure decision, over the reviewer found, whether its space lives and whether it
was influenced, chooses among these.

### A request finishes a handoff a failure cut short

A request [claims](daemon.md#claims) its work from its plan to the reviewer's
message, so a second request, such as one after a cancel, never moves the
reviewer while the first does. A reviewer whose agent never started, as
after a launch that failed, gets its agent started by the next request. A
wake records the review as untold until the reviewer has its message, so a
request of the same commit tells a reviewer that a crash left untold. A start
in the `review` mode whose launch fails cancels the review it asked for.

### A move waits for a reviewer's review

A move refuses a space while a reviewer writes a pending review of it or of a
space the move carries, naming the review to wait for or cancel. The review
lives on the machine the move leaves, and lasts only until its submit.

### The reviewer writes with everyone's commands

The request records a pending review that names the reviewer's space and the
commit. While it is pending, the reviewer's `thread open` without a kind opens
a finding, its `send` in a finding resolved `fixed` reopens that finding, and
its `review submit` submits the review. So a review by a reviewer is the same
record as one the user or a space writes. A finding's lines in the reviewer's
workspace resolve to the reviewed commit.

### A review is numbered in its workspace

A workspace numbers its reviews from 1 in the order they begin, so
`s3/review2` names one, and `review2` one of the reader's own space. A review
goes only with its workspace, so a number is never used again. A PR's reviews
on its forge are numbered the same way, `pr42/review1`, in the order the
forge lists them.

Requests name a review by its workspace and number, never by its ID, which
only the workspace's machine knows. The hub routes such a request to that
machine, which finds the review there. A status line of a review that
another machine keeps says so, and `shoal view` of the review shows it.

### A finding is a thread

Each finding is a `review` [thread](coordination.md#threads) that the reviewer
opens and the reviewed workspace holds, numbered in that workspace. A finding
thus reads, resolves, follows the code and shows in editors as every thread
about code does, and its discussion is posts. The holder's posts in it reach
the reviewer, which wakes to answer. The review record keeps only the target,
commit, reviewer, verdict and state.

### A submit delivers the whole review

A finding holds its posts until the review is submitted. The submit then
delivers the summary and every thread in one alert, so a review wakes the
agent once. A reopen waits for the submit too.

### A review's state moves from the state its change expects

A review moves from pending to finished or cancelled. Each
[transition](daemon.md#transactions) checks, inside its write, the state its
change was decided on. A cancel or a submit that finds the review in another
state is refused, naming that state.

### Outcomes are typed

The holder settles a reviewer's finding with a typed outcome, which carries
its reason or issue. A `fixed` outcome points at the changes attributed to the
thread. The next review checks those changes and reopens the finding with a
post saying why when the problem remains. So no review rereads free text to
judge a fix.

### A request asks about the design once rounds pile up

From round `[review] design_check_after` of reviews of the same work, the
request gives the reviewer the round and the files the earlier findings name
most, and asks whether those findings are symptoms of the design. The `review`
rule lets a design finding come in any round, but a reviewer that judges one
round at a time rarely sees a pattern across rounds. The reviewer answers with
a design finding, or says in its summary why the design holds. The round and
the files come from the earlier reviews alone, as inputs to the message, so
the question carries no cap on rounds and no score. A round is a requested
commit, so reviewers of several agents that review the same commit share its
round, and so do the reviews of a series' commits.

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

### A series is reviewed commit by commit

Under `[review] unit = "commit"`, a review covers one commit of a branch
against its parent, as a patch series is reviewed. Each review then has a
bounded scope, and a new version of a series goes back to the reviewer only
where its commits changed. This repository keeps its commits reviewable on
their own, so a commit is the unit its authors already shape. The default,
`pr`, reviews the whole change. A series of one commit is the same under both,
and a series that holds a merge is reviewed as a whole, since no patch states a
merge's changes.

### One request writes a review of each commit

A request records a pending review of each commit it sends, in the series'
order, and the first names the series. The series holds the branch's own
commits: those since where [`shoal diff`](../reference/branches.md#diff)
starts, so commits the base branch already holds never reach the reviewer. The reviewer reads the whole series for
context, from its workspace at the series' last commit, then writes the
reviews in order: its findings go to the oldest pending one, and its submit
finishes that one. So a finding anchors to the commit it is about, and the
reviewer's commands stay those of a single review. A problem a commit causes
in a later one is raised in the review of the commit that causes it. A
cancel of one of the reviews cancels the series' other pending reviews, since
they are one request.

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

### A gate counts what a review raised

A gate counts the threads that a review opened or reopened. A reopened finding
is one that review raised again.

### Which review covers a commit

A finished local review covers its commit once those threads are resolved. A
written review covers its commit once its comments are resolved. One without
comments covers it only when it approves. So a summary alone neither opens a
gate nor closes one that a covering review opened.

### One decision attests a commit

One pure decision gives a commit's attestation from its reviews. Any review of
the commit with unresolved threads gives failure, since a later review
settles none of them. Else a review a reviewer still writes gives pending.
Else a covering review whose reviewer nobody but the user influenced, or
that the user vouched for, gives success. An approval thus leaves the reviewer's findings to be resolved, and
a reviewer's review the writer's comments.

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

Shoal says what a PR head's reviews attest as the commit status
`shoal/review`, so the forge shows it without a CI job. It informs, and the
review gates enforce. The status comes from the
[attestation](#one-decision-attests-a-commit) of the head's series, as a
whole or [commit by commit](#a-head-is-attested-commit-by-commit). It fails
once a commit has unresolved findings, an influenced reviewer or only a
cancelled review, as after a failed start. Else it is pending while a
reviewer writes a review of a commit, and success once every commit is
attested. It fails too while some commits are attested and nobody asked for
a review of the others. A head nobody asked a reviewer to review gets no
status, and a draft gets one as a ready PR does.

The description sums up the series, such as "3/5 commits reviewed, 2
findings open: s3/t1, s3/t4": its commits from the base the gates read it
from, how many of them a finished review read, and what a failure waits
for. It names the open findings, each once and at most three, or the review
whose reviewer was influenced or was cancelled. The status links the
deciding review where it was published to the PR.

### The poll reconciles the status

Each background poll of a space's open PRs, those it is assigned or opened,
compares the status the reviews give each head with the checks it read
there. The poll reads the PRs a space opened for their statuses whatever
other settings say. A pure decision posts the status when the forge shows no
check of its context, or shows it in another state or with another
description. So settling a finding reaches the forge within a poll, nothing
posts while the head's reviews stay the same, and a restart posts nothing
the forge already shows.

The forge's checks carry no link, so a status whose link alone changed is not
posted again, such as when the deciding review is published after its status
was posted. The link names the PR the review was published to, which already
shows the status.

Shoal also posts right after its own pushes, by `shoal pr open` and by an
approved push, so a rebase that keeps its attestation shows success without
waiting for a poll.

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
