# Reviews

This file says what the `review` commands do, for local reviews, for your own
reviews of a space and for publishing reviews to their PR.

## Local reviews

### Request a review

```sh
shoal review request              # The work of the space this runs in
shoal review request 3            # A workspace's committed HEAD, or a chat's one linked PR
shoal review request <pr-url>     # Or --pr <number-or-url>, with --repo for its repository
shoal review request --agent codex
```

`shoal review request [target]` asks a reviewer for a review of a workspace's
committed HEAD against [`shoal diff`](branches.md#diff)'s base, or of a PR's
head against its base. Uncommitted edits and later commits stay out. The
review covers the commit the request reads, and the command prints the
review it asked for.

When the target already has a reviewer of the same agent, the request moves
that reviewer's workspace to the new head and wakes it. Otherwise it starts a
new one. While the reviewer still writes a review of another commit, the
request is refused, naming that review; wait for it, or cancel it with
`shoal review cancel`. A request of the commit it reviews returns that review.

The reviewer is `--agent`, else
[`[review] agent`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#reviews),
else `agents.default`. A request for another agent than the reviewer's starts a
second reviewer beside it. `--model` and `--effort` set what a new reviewer
runs with, over its [configured model and effort](agents.md#model-and-effort).

`shoal start --mode review` always starts a new reviewer: of the PR it names
with `--pr` or a link, else of the work of the space `--parent` names, else of
the space it is made in.

### The reviewer

The reviewer is an agent in the [`review` mode](modes.md#the-review-mode). It
runs in a workspace of its own at the reviewed commit, without a branch or
setup, below the workspace whose work it reviews. A PR that no workspace owns
gets a top-level reviewer, whose findings you hold; an agent's request puts
that reviewer below its own space. The reviewer's workspace goes with the
workspace above it, which a move or a removal takes along.

The reviewer shows in [`shoal queue`](queue.md), `shoal list` and
`shoal status` as any agent does, and you may attach to it and talk the review
through. It only reads: its mode denies pushes, merges and new issues and
PRs. Once it submits a review, it sleeps until a post in one of its findings or
the next request wakes it.

### How the reviewer writes a review

The reviewer writes its review with Shoal's commands, which reach the review
its request recorded while that review is pending:

- `shoal thread open "<title>" --code PATH:FIRST-LAST --severity
  blocker|should-fix|nit --body "<body>"` opens a finding on lines of its
  workspace. The lines point at the reviewed commit, trimmed to the file. A
  path outside its workspace is refused. `--kind question` opens a question
  to the workspace's agent instead.
- `shoal send <thread> "<why>"` in a finding of the reviewed work resolved
  `fixed` reopens it once the review is submitted. In any other thread it
  posts as any post does, such as an answer in one of its findings.
- `shoal review submit --body "<summary>"` finishes the review at the commit
  its request recorded. `--approve` approves. The verdict follows the rule for
  [your own reviews](#submit-a-review).

The [`review` rule](modes.md#modes) gives the review's style, after the
`review` mode's instructions. Each request lists, for the reviewer, the
findings of earlier reviewers' reviews of the work, each with its outcome. It checks every finding resolved `fixed`, and
reopens it with a post saying why when the problem is still present. It raises
a settled claim again only when the claim's reason no longer holds.

### The design question

From round
[`[review] design_check_after`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#reviews)
of reviews of the same work, 3 by default, the request also gives the round
and the files the earlier findings name most. It asks whether those findings
are symptoms of the design, and whether another approach would remove them.
The reviewer answers with a design finding, or says in its review's summary
why the design holds. A request asks nothing when the earlier reviews raised
no findings, or when `design_check_after = 0` turns the question off. Each
reviewed commit is one round, whichever agents review it.

### Commit-by-commit reviews

With
[`[review] unit = "commit"`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#reviews),
a request reviews a branch's commits one by one. It records a review of each
commit since the base, against its parent, and `shoal review request` prints
the first. The reviewer's workspace has the series' last commit checked out.
It reads the whole series for context, then reviews each commit on its own, in
order: its `thread open` and `send` reach the oldest review it has yet to
submit, and `review submit` finishes that one. A finding about a later commit
that a commit breaks goes in the review of the commit that breaks it.

The workspace's agents receive the whole series in one message once its last
review ends, each finding with its commit. Fix a finding in its commit: commit
the fix with `git commit --fixup <commit>`, then run `git rebase --autosquash`
onto the base. `shoal watch review` of one of the reviews waits for the whole
series, and `shoal review cancel` of one cancels the rest of the series.

A later request sends only the commits whose changes no finished review saw,
by patch ID: after a rebase, or once one commit changed, only that commit goes
back to the reviewer. A request whose every commit was reviewed sends them all
again. A series of one commit, or one that holds a merge, is reviewed as a
whole, as `unit = "pr"` reviews it.

### Findings

Each finding is a [thread](threads.md) of the `review` kind that the reviewer
opens for the review. The reviewed workspace holds it, and it is numbered in
that workspace's space, such as `s3/t4`. The finding's title names the thread. Its body
is the opening post, which points at the finding's lines in the reviewed
commit. The thread follows those lines as the code changes. The finding's
severity, `blocker`, `should-fix` or `nit`, shows with it.

The holder hears of a finding only once the review is submitted. When a review
ends, the workspace's agents receive it as one message, which wakes an idle
agent. For a finished review, the message gives the summary and each thread the
review opened or reopened. It ends with a note that the reviewer is automated
and can be wrong. For a cancelled review, it says so. The threads' own posts
announce nothing more. You receive the review of a top-level reviewer, whose
findings you hold, as a notification.

A workspace whose own process cancelled the review is not told. The agent or
chat that coordinates the workspace hears one line, such as
`fix-login: review 17 finished: 1 blocker, 2 should-fix`.

### Follow reviews

```sh
shoal review ls [space]       # Newest first; --repo R for a repository's
shoal view s3/review2         # One review in full; view review: the workspace's latest, or its reviewer's pending one
shoal watch s3/review2        # Wait until it ends, then show it
shoal review cancel [REVIEW]  # Default: your pending review of the space, else its reviewer's, else your only one; --space S
```

`review ls` marks a review outdated once the workspace's HEAD has moved past it.
It counts the open threads that each review opened or reopened, and names
each review's reviewer. `view review` shows the review with each of its
threads and their posts. `watch review` keeps
waiting through a daemon restart. After an upgrade changes the protocol, it
continues from the installed binary. Plain `shoal view` in a workspace ends with
its latest review, and `shoal list` shows each workspace's latest review state
with its reviewer's space, which `list --json` gives as `latest_review`.
Every command takes `--json`.

A workspace process lists, views and watches the reviews and findings of
every space it reads. It requests and cancels the reviews of its own workspace
and of the workspaces below it, and resolves the threads its workspace holds.
Removing a workspace removes its reviewers, cancels their pending reviews and
deletes its reviews. `shoal move` refuses a workspace while its reviewer
writes a pending review; wait for it, or cancel it.

### Resolve findings

```sh
shoal thread switch s3/t4         # Edits from now on are for the finding
shoal send s3/t4 'It only happens on empty input'  # The reviewer answers in the thread
shoal resolve s3/t4 false-positive --reason 'The caller checks the length'
shoal resolve s3/t4 --undo
```

The workspace's agent, or you, resolves a finding's thread with `shoal
resolve` and one outcome with its data:

| Outcome | Meaning | Takes |
|---|---|---|
| `fixed` | The code was changed to address it; the next review checks it | — |
| `false-positive` | The claim is wrong | `--reason` |
| `wont-fix` | The claim holds, but the code stays | `--reason` |
| `deferred` | The claim holds and other work fixes it | `--issue` |
| `duplicate` | Another thread makes the same point | `--of <thread>` |
| `withdrawn` | It no longer applies | `--reason`, optional |

A blocker resolved as `false-positive`, `wont-fix`, `deferred` or
`withdrawn` stays open
until its reviewer or you agree. The resolve posts the outcome with Agree and
Disagree choices, which wake the reviewer. The reviewer, or you, answers:

```sh
shoal send s3/t4 --action agree      # Resolves the finding with that outcome
shoal send s3/t4 --action disagree   # Keeps it open
```

Your own resolve of a blocker needs nobody's agreement. Neither does a
finding someone [dismissed on the forge](#sync-with-the-forge).

Fix a finding after `shoal thread switch` to its thread. The edits made then
belong to the thread, and the next review checks the finding against them.

A finding that needs your decision stays unresolved while the agent asks you in
a [thread](threads.md) of its own. Until you answer, the
[review gates](#review-gates) stay closed.

### Ask the reviewer

A post in a finding's thread reaches the reviewer, whether the holder or you
sends it, as in `shoal send s3/t4 "<text>"`. It wakes the reviewer, which
answers in the thread with `shoal send`.

### Review gates

The `require_for_` keys of
[`[review]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#reviews)
make commands wait for a review. The configuration reference says whose
commands each value holds.

- `require_for_pr` checks a `shoal pr open` that would open a new PR. It checks
  before the push and before a
  [proposal](approvals.md#approval-for-agent-issues-and-prs). Linking an
  existing PR is not checked.
- `require_for_ready` checks `shoal ready`, but not `ready --undo`.
- `require_for_merge` checks a local
  [`shoal merge`](branches.md#local-merges) for the commit of
  the branch that merges. It checks a
  [PR merge](issues.md#merge-a-pr), with or without `--auto`, for the
  PR's head, which the merge then names to the forge.

A PR merge's gate reads the reviews of the workspace that
`shoal review request <url>` reviews the PR below: the one that owns the PR's
branch, or for a fork's PR the one at a commit of it. Without such a
workspace, the merge is refused, naming `shoal review request <url>`. For an unregistered
repository's PR, the refusal says to merge on the forge instead. A merge the
forge cannot hold to that head is refused too, such as `--auto` where
`shoal forge capabilities` lists `auto_merge_at_head` as unsupported.

A merge's gate follows the config of the repository it merges into: its
checkout's file, its local config and the global config. It never follows the
merging branch's own file. For an unregistered repository's PR, it follows the
global config. The gate checks a merge before the merge asks its question and
before an agent's approval request, so a refused merge never makes one.

A gate passes once a finished review covers the commit exactly and every thread
that review opened or reopened is resolved, whatever the verdict. A
[review you or a space wrote](#your-own-reviews) covers the commit it recorded
when it was submitted. One without comments passes the gate only when it
approves, and one that neither comments nor approves never decides a gate.

Any review of the commit with unresolved threads decides over the others, so
no other review of that commit opens the gate. Else a review a reviewer still
writes of the commit keeps the gate closed until it is submitted.

A review that would open the gate for its commit also opens it for a later
commit that only replays the same commits, such as after a rebase: each
commit since the workspace's base makes the same change as the one it
replays.

Under [commit-by-commit reviews](#commit-by-commit-reviews), a gate passes once
every commit since the workspace's base passes on its own. A commit passes
through its own reviews, through a review of the whole change at the head, or
through a review of an earlier commit with the same patch ID. The refusal names
the first commit that does not pass.

A reviewer's review opens no gate when a space's agent influenced the
reviewer while it wrote the review, or while a finding of the review was open:
messaged it, opened or posted in a thread with it other than a finding,
started it with a task, converted it or changed its permissions. What you do never influences it. A request then starts a new
reviewer instead of waking the influenced one.

`shoal view review` names each influence. Only you vouch for such a review,
which then opens the gate again:

```sh
shoal review vouch s3/review2          # Over the influences so far
shoal review vouch s3/review2 --undo   # Withdraw the vouch
```

A vouch covers the influences made before it. A later one closes the gate
until you vouch again. So does the reviewer's agreement to settle a finding
the review opened or reopened, such as one reopened after an influence,
which brings every earlier influence on that reviewer into the review.

Otherwise the command is refused. The refusal names what is missing and lists
the unresolved threads. It starts no review: request one with
`shoal review request`, or for a PR merge with `shoal review request
<pr-url>`.

### Review a PR

`shoal review request <pr-url>`, or `--pr <number-or-url>`, reviews a PR's
head against its base. Shoal looks up the PR with your
[token](issues.md#logins) and fetches both from origin. `--repo` selects the
PR's repository, which otherwise follows `shoal start`. An issue URL is
refused: a [plan](modes.md#planning-issues) settles an issue before
implementation.

The reviewer runs below the workspace that owns the PR's head branch, or for a
fork's PR the workspace at a commit made for it, at the PR's pushed head. That
workspace holds the findings, and its gates count the review. Commits on top of
the PR's head there stay out of the review. Without such a workspace, a
top-level reviewer reviews the PR in its own workspace, and you hold its
findings.

[`shoal review publish`](#publish-a-review) posts a finished review on the PR.

### Chat reviews

A [chat](chats.md) has no changes of its own. `review request` from a chat, or
naming one, reviews the chat's one linked PR as `--pr` would. A chat's reviews
are those of its linked PRs: `review ls` lists those in workspaces you read,
and `review cancel` cancels the pending one in a workspace you control. The
workspace that owns the PR's branch holds their threads.

## Your own reviews

```sh
shoal thread open "Retries are unbounded" --space 3 --code src/fetch.rs:40-52 \
  --severity should-fix --body "Cap them at the configured limit."   # Starts your review of 3
shoal review submit [--approve] [--body T | --body-file F] [-s space]
shoal review cancel                                  # Drop it with its comments
```

You, or a space's agent, review a workspace's work as a
[reviewer](#local-reviews) does. A space reviews the workspaces below it,
never its own.

### Write comments

A [thread](threads.md) you open towards a workspace below you with
`--severity` and without `--kind` starts your pending review of it. Each
writer has one pending review per workspace.

While your review is pending, a thread you open towards that workspace without
`--kind` is its comment. From a space, name the workspace
with `--space`. A comment is a `review` thread with a number, which your editor
shows. Shoal numbers it in your space. When you are the user, or the workspace
runs on another machine than your space, Shoal numbers it in the workspace
instead, and that machine keeps the review and its comments. `--kind question`
or `--kind request` opens a thread outside the review, delivered at once.

Until you submit, a comment's posts reach nobody and keep no one waiting. Only
you, the spaces that reach the writing space and the user read it, in threads,
in the review and in logs. Its holder neither posts in it, forwards it nor
resolves it. A comment's `--code` may point at unsaved lines.

`--severity blocker|should-fix|nit` marks how much a comment matters, as a
reviewer marks its findings. The review's tallies, its delivery and a
published review count it so. A thread that joins no review refuses
`--severity`.

### Reviews on other machines

`review submit` and `review cancel` take your only pending review without `-s`.
Shoal looks for it on every machine it can reach. While a machine cannot be
reached, a thread without `--kind` towards one of its workspaces is refused.
`--kind question` opens a question instead.

### Submit a review

`review submit` submits your pending review of `--space`, else of the space it
runs in, else your only one. With `--approve` and no pending review, it
starts your review of that workspace and submits it without comments. It
records the workspace's HEAD. `--body` or
`--body-file` gives a summary of up to 4 KiB. The workspace's agent receives the
summary and each comment as one message. The agent coordinating the workspace
hears one line of a review you wrote.

The verdict is `approve` with `--approve`. Otherwise it is `request_changes`
when the review has comments, and `comment` when it has none. The
[review gates](#review-gates) say when a submitted review counts.

Once submitted, comments work as any thread does. The agent switches to a comment's
thread before it fixes the comment, so its changes are attributed there, and
says so in the thread. You check the changes and resolve the thread with an
outcome from [the table](#resolve-findings), or reply. You resolve your
comments: a holder resolves only a reviewer's findings.

### Cancel a review

`review cancel` drops a pending review with its comments. Its writer or you can
cancel it. Without a review ID or `--space`, it acts on the space it runs in.
Where that space has no review to cancel, or outside every space, it drops your
only pending review.

Removing the reviewed workspace, or the space that writes the review, drops a
pending review, on whichever machine keeps it.

## Publish a review

```sh
shoal review publish              # The newest review of the space this runs in
shoal review publish s3/review2   # Or review2 or 2 in this space; -s names a space
shoal review publish --no-sync    # Publish without syncing the findings
```

A review lands as local threads. `shoal review publish [review]` posts a
finished review on its PR, whoever wrote it, once you or its workspace's agent
have read it and perhaps edited its findings. Without a review, it publishes
the newest review of the space it runs in, or of `-s`; a chat's are those of its
linked PRs. Whoever controls the reviewed workspace may publish its reviews, as
[`shoal pr review --comment`](issues.md#review-a-pr) comments on a PR.

A review of a PR publishes to that PR. A review of a workspace's work publishes
to the one PR the workspace links as assigned or opened; a workspace with none,
or with several, is refused. A review still being written, or a cancelled one,
is refused, and so is one already published.

Shoal posts the review as the workspace's agent account, as a comment review
that neither approves nor requests changes:

- The forge review is of the commit the review covers, so a review of an older
  commit shows on the lines of that commit, as the forge shows an outdated
  comment.
- A finding on a line the PR's changes up to that commit show becomes a line
  comment. The other findings go in the body with the summary, and so does a
  comment written on another version of the file than the reviewed commit,
  such as one with uncommitted changes or an editor's unsaved buffer.
- A review with findings ends with the automated-review note.

Under [commit-by-commit reviews](#commit-by-commit-reviews), publishing one
review of a series publishes the series' other finished reviews too, each as a
forge review of its own commit, in order. A review that fails to publish stops
the series there; publishing again posts it and the rest. On a forge whose line comments name no commit,
such as Bitbucket, a review of a commit behind the PR's head puts every
finding in the body, with a note naming the reviewed commit.

A review that a [trigger](triggers.md) started publishes itself once it is
finished, or once its series is. `shoal view review` shows where a review was
published, or why publishing failed; `shoal review publish` then tries again. A
review the forge received stays published even when what followed failed, so
publishing never posts it twice. When Shoal stops while posting a review, or
the forge's answer to the post is lost, `shoal view review` shows it as
unconfirmed, and publishing refuses its series
rather than risk posting it twice; check the PR for it. A workspace that became a chat keeps its
reviews, and publishes them as the workspace did.

### Sync with the forge

A published review syncs with its forge threads unless `--no-sync`. Each
finding that became a line comment links to the forge thread the comment
started, and Shoal carries between them what the other side lacks, each time
it polls the PR:

- A reply on the forge by anyone but the agent account becomes a post in the
  finding, from you, naming its author. It wakes the workspace's agent and the
  reviewer, as your post would.
- A post in the finding becomes a reply in the forge thread, as the agent
  account, naming who posted it.
- Resolving the forge thread, by anyone but the agent account, settles the
  finding as `dismissed`, naming who. It counts as your agreement, so a
  dismissed blocker needs nobody else's.
- Settling the finding in Shoal resolves the forge thread, and reopening it
  reopens the thread, where the forge resolves threads through its API, as
  [`shoal forge capabilities`](issues.md#forges) shows. Reopening the forge
  thread reopens the finding.

A settled finding takes no post, so a reply on the forge waits until the
finding reopens. A finding in the review's body has no forge thread, and does
not sync. Shoal reads a PR's forge threads at most every two minutes while its
findings hold nothing new for the forge.

### Reviews people write on the forge

Shoal imports each review that someone other than the agent account submits on
a PR a workspace owns, as a finished review of that workspace by its author,
`<login> on the forge`. Its body is the summary, and each line comment that
starts a thread becomes a comment thread the workspace holds, which syncs with
its forge thread as a published finding does. The workspace's agent receives
the review as it receives one you write. A review with neither a body, a line
comment nor a verdict, such as a lone reply, is not imported; the thread it
replies in syncs it. Reviews the PR already held when Shoal first read it are
not imported.

The [review gates](#review-gates) count an imported review of yours, from your
own login, as one you wrote: it covers its commit once its comments are
resolved, or when it approves. Anyone else's review covers no commit, though
its open comments still block the gates. A review whose forge names no
reviewed commit, such as a GitLab verdict or a Bitbucket review, neither covers
nor blocks a commit; its comments still sync and reach the agent.
