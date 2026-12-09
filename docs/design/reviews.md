# Reviews

This file covers `shoal-reviews`: reviews by reviewer agents, the reviews a
space writes, the review gates and the gate agent. [Reviews](../reference/reviews.md) and
[The gate](../reference/approvals.md#the-gate) say what each does; this file
gives the reasons.

## Reviewers

### The reviewer is an agent

A reviewer is an ordinary agent in the built-in `review` mode, which
`shoal review request` starts or wakes. So a review runs, waits in the
[queue](queue.md), stops and resumes as any agent does, and the user can
attach to the reviewer and talk the review through. The mode is light, since
an agent waits on the review, and config cannot change it, since a request
relies on its shape. Its `review` rule gives the review's style, which a
repository extends with `.shoal/rules/review.md`.

### The reviewer reads the reviewed commit

The reviewer runs in a workspace of its own at the reviewed commit, without a
branch or setup, below the workspace whose work it reviews. So it never sees
or changes the agent's uncommitted work, and it goes with that workspace. Its
mode denies pushes, merges and new issues and PRs; it only reads, and a
suspicion only a run would settle goes into its finding.

### A request wakes the reviewer it has

A request finds the newest review of the same work by the same agent. When
that reviewer's space still exists, the request moves its workspace to the new
head and wakes it with a message, so a later round keeps what the reviewer
understood. A request for another agent, or a start in the `review` mode,
starts a new reviewer. While a reviewer still writes a review of another
commit, a request is refused, naming the review to wait for or cancel. One
pure decision, over the reviewer found and whether its space lives, chooses
among these.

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
most, and asks whether those findings are symptoms of the design. A reviewer
otherwise raises one narrow finding per round, and names the design as their
cause only when someone asks. The reviewer answers with a design finding, or
says in its summary why the design holds. The round and the files come from
the earlier reviews alone, as inputs to the message, so the question carries
no cap on rounds and no score. A round is a reviewed commit, so reviewers of
several agents that review the same commit share its round.

### Wrong claims are fixed in the rules

A finding resolved `false-positive` stays with its review. Later reviews of
the same work read it with the earlier reviews, and reviews of other work
never do. A wrong claim that keeps coming back shows a rule that is unclear,
so the fix goes where the rule is stated, such as the `review` rule or the
repository's own instructions. A store of claims beside the repository would
grow without an owner and outlive the code it describes.

## One-shot agent runs

### What a run is

The gate decides in one-shot agent runs. A run is an AI tool's command
started without a terminal, in a process group of its own. It may resume a
session that an earlier run reported. Shoal kills it on a timeout, a cancel or
a daemon stop, and finds it again by its marker after a crash.

### Protection stops a run first

Protection stops a one-shot run before any agent, since a run has no running
session to lose.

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
its linked PRs.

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

## Review gates

### A gate counts what a review raised

A gate counts the threads that a review opened or reopened. A reopened finding
is one that review raised again.

### Which review covers a commit

A finished local review covers its commit once those threads are resolved. A
written review covers its commit once its comments are resolved. One without
comments covers it only when it approves. So a summary alone neither opens a
gate nor closes one that a covering review opened.

Any review of the commit with unresolved threads decides the gate over the
others, since a later review settles none of them. An approval thus leaves the
reviewer's findings to be resolved, and a reviewer's review the writer's
comments. A refused gate starts no review; it names `shoal review request`.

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

## The gate

### An agent decides routine requests

Most requests the user approves only check routine things. So a permission of
`"gate"`, between `"direct"` and `"propose"`, has an agent decide them first.
It is opt-in, since no built-in mode sets it.

The gate decides before a coordinator, since a coordinator's attention costs
as the user's does. A request the gate passes on takes the `"propose"` route.

### The gate saves attention

The gate is no reviewer. It checks conventions and mistakes, and what it saves
is the user's attention. So it decides even when it is unsure, and denies with
a reason that the agent can answer by asking again. It passes a request on only
for a case the user wrote down in `[gate] escalate`, and the daemon checks that
it quoted that case word for word.

### The gate adds no way to act

Allowing a request approves it through the path that a decision takes. So the
gate gives an agent nothing it could not do with the user's approval.

The gate reads its rules from the registered checkout, never from the
requesting worktree. So an agent cannot write the rules that judge it.

The gate may look further than its prompt with the `shoal` commands that only
read. It runs them under a scope of the requesting space that ends with the
run, and the daemon refuses that scope every change. That scope is
[cooperative](overview.md#scope-is-cooperative), as every scope is. The run's
sandbox opens Unix sockets, since neither tool can open only the daemon's on
Linux. So a run that sets its scope aside reaches only what the agent it judges
already reaches.

### The gate holds no slot

The gate's run holds no heavy slot, since agents wait on it.

### A session per space and subject

The gate keeps a session per space and subject. It thus keeps its
understanding and the prompt cache across retries, without mixing unrelated
requests. Every session opens with the same text, so a new one reuses that
cache.

A retry is a new request in its session. The third denial of one action stands
until the action changes, so an agent cannot wear the gate down.

### A failure denies

A failed run denies the request, since nothing is allowed without a verdict. It
notifies no one, since the agent can retry or ask. A gate that cannot be set
up, such as one without an agent to run, notifies the user too, since only the
config fixes it.

## The crate's boundary

The crate holds the reviews and the gate. The `Reviews` service keeps the
gate's sessions and runs. A review request asks the spaces for the reviewer's
workspace, and its caller launches the reviewer's agent, as any start does.
