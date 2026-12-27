# Reviews

Ask for a [local review](#local-reviews) to get feedback on committed
work. To review someone else's changes, [write your own](#your-own-reviews).
[Publishing](#publish-a-review) shares a finished review on the forge.

## Local reviews

### Request a review

Commit the changes you want reviewed. From the workspace, run

```sh
shoal review request
shoal review ls
shoal view review
```

The request returns once it records the review, and prints it. Its
reviewer may still wait for its workspace or a place in the
[queue](queue.md); `shoal review ls` and `shoal view review` list the review
as pending meanwhile. Use its number to [wait for it](#follow-reviews).
Check each [finding](#findings),
[switch to its thread and resolve it](#resolve-findings), then request
another review after changing commits.

| Target | What the reviewer sees |
| --- | --- |
| Current workspace or `shoal review request s3` | Committed HEAD against the [diff base](branches.md#diff) |
| `shoal review request --pr 42` or a PR URL | Pushed head against the PR base |
| [Chat](#chat-reviews) | Its one linked PR |

Later commits and uncommitted changes stay outside the request.
Repeating a pending request for the same commit returns that review.
If the reviewer is busy on another commit, wait or cancel the named
review before trying again.

If the request waits 90 seconds for the repository's Git gate or another
request for the same work, it reports what blocked it. Check
`shoal review ls` before retrying. [Slow work](daemon.md#slow-work)
shows long waits for the Git gate while they happen.

Shoal normally wakes the newest reviewer of the work at the new head, on the
profile it has. Without one, the [`review` mode's](modes.md#the-review-mode)
[agent tiers](agents.md#agent-tiers) choose the profile of a new reviewer,
which [avoids the family](agents.md#avoid-an-agent-family) of the agent whose
work it reviews. With Claude Code and Codex in one tier, each reviews the
other's work, or its own while the other is unavailable. `--agent codex` names
the reviewer's agent instead, and starts a second reviewer when no reviewer of
the work runs it. [Influencing the reviewer](#review-gates)
starts a fresh reviewer, and so does a request while the reviewer's
workspace is still being created. `--model` and `--effort` override
[settings](agents.md#model-and-effort) for a new reviewer.

`shoal start --mode review` always starts a new reviewer. It uses the
specified PR, then the parent named by `--parent`, then the current space.

### The reviewer

The reviewer is an agent in the [`review` mode](modes.md#the-review-mode). It
runs in a workspace of its own at the reviewed commit, without a branch or
setup, below the workspace whose work it reviews. A PR that no workspace owns
gets a top-level reviewer, whose findings you hold; an agent's request puts
that reviewer below its own space. The reviewer's workspace goes with the
workspace above it, which a move or a removal takes along.

A new reviewer's workspace is created after the request returns, as a
new workspace's [preparation](queue.md#launch-a-new-workspace) creates it, and
its agent starts once the workspace is ready. The reviewer shows in [`shoal queue`](queue.md), `shoal list` and
`shoal status` as any agent does, and you may attach to it and talk the review
through. It only reads: its mode denies pushes, merges and new issues and
PRs. Once it submits a review, it sleeps until a post in one of its findings or
the next request wakes it.

### A reviewer that stops before it submits

`shoal resume` and `shoal restart` tell a reviewer with a pending review to
continue it.

When a reviewer has been idle or asleep for 10 minutes with its review
unfinished and nothing left to wait for, Shoal alerts the workspace the
review is of, once for each turn the reviewer ends that way. For a top-level
reviewer, you get the alert. It names the command that has the reviewer
continue, or `shoal review request` when the request never reached it. A
reviewer under [manual sleep](sleep.md#shoal-sleep) is left alone.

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

After repeated rounds the reviewer looks for a design problem behind
recurring findings. The request includes the round number and the
files mentioned most often. The reviewer raises a design finding or
explains why the design holds.

[`[review] design_check_after`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#reviews)
defaults to round 3. Set it to 0 to disable the question. Shoal skips
it if there were no findings. Reviews of the same head count as one
round, including multiple reviewers and the members of a series.

### Commit-by-commit reviews

Set `[review] unit = "commit"` to review each commit against its
parent. The default `"pr"` reviews the whole change. Single commits
and series containing merges always get one review.

The request prints the first review. The reviewer reads the series at
its tip, then opens findings and submits reviews in order. A finding
belongs to the commit that introduced the problem. You get one message
when the series ends. Watching any member waits for the series.
Cancelling one cancels all remaining pending reviews.

Fix the introducing commit. For example, after staging a correction
for commit `abc1234` on a branch based on `origin/main`, run

```sh
git commit --fixup abc1234
GIT_SEQUENCE_EDITOR=: git rebase -i --autosquash origin/main
shoal review request
```

Use the actual commit and base. This rewrites history without pausing
for an editor. Check the staged changes and commits since the base first.

Shoal can reuse reviews of unchanged patches after a rebase. A later
request sends the commits still needing review. When all have coverage,
an explicit request reviews them all again.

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

Check the following in order if a gate refuses the commit.

1. Resolve every thread opened or reopened by finished reviews of the
   commit. Another approval cannot clear them.
2. Wait for pending reviewer agents. A private draft of
   [your own review](#your-own-reviews) has no commit until submission.
3. Check for a finished review that covers the commit. A written review
   with no comments must approve. A summary alone cannot pass the gate.

A rebase can keep coverage if the series replays the same changes in
order. In [commit mode](#commit-by-commit-reviews), each commit needs
coverage from its own review, a whole-change review at the head or an
earlier review of the same patch. The refusal names the first commit
that fails.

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

You need control of the reviewed workspace. By default Shoal selects
its newest review. Use `-s` to select another space or give a specific
review number. A chat lists reviews of its linked PRs. A workspace
converted to a chat can still publish its earlier reviews.

A PR review publishes to its own PR. For a workspace review, exactly
one PR must be linked as assigned or opened. Check `shoal view review`
before publishing. Pending, cancelled and already published reviews
cannot be posted. A [trigger](triggers.md) publishes its review
automatically once the review or series finishes.

The workspace's agent account posts a comment review at the reviewed
commit. This leaves the forge's approval decision unchanged. Findings
appear inline only where the diff shows the reviewed lines. Comments
on other versions, including unsaved edits, go in the body. If the
forge cannot associate lines with an older commit, the body includes
all findings and identifies the commit. Reviews with findings include
the automated review notice.

### Recover a failed publication

Publishing a member of a [series](#commit-by-commit-reviews) publishes
all finished members in order once none are pending. A failure stops
the sequence. Check `shoal view review` for the outcome.

- **Failed before posting.** Fix the reported problem and retry
  `shoal review publish` to continue the series.
- **Published.** A later failure leaves the review on the PR.
- **Unconfirmed.** Inspect the PR. A crash or lost response can leave
  Shoal unable to tell whether the forge accepted the review. Shoal
  refuses to republish the series to avoid duplicate comments.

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
