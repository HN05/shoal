# Links and watches

This file says what `shoal link`, `unlink`, `view` and `watch` do, and how
linked items affect a space. [Links and watches](../design/links.md) gives the
reasons.

## Link an item

```sh
shoal link i42 assigned                 # an issue, by its selector
shoal link pr12 opened                  # a PR
shoal link i related                    # pick an open issue on a terminal
shoal link https://forge.example/team/repo/actions/runs/2765 related
shoal link r12/pr7 related              # a PR of registered repository r12
shoal link i42 assigned --space 5       # link to another space
```

`shoal link` links an issue, PR or CI run to a space under a relation. The
space is the workspace the command runs in, else the chat, or the one
`--space` names.

An item's [selector](../design/cli.md#selectors), such as `i42`, `pr12` or
`ci2765`, or its URL names it.

Without an item, a terminal offers the space's open issues or PRs in a picker,
asking for the kind first when none is given. Without a terminal the command
is refused, and a run always needs its number or URL.

### Select items

`link`, `unlink`, `view` and `watch` select items the same way.

Each takes an item's selector or URL, or a kind's prefix alone, such as `pr`,
for every linked item of that kind. Several kinds fit, so a bare number is
refused, naming the selectors it could mean.

A selector without its repository resolves against the space's `origin`, and
one with it, such as `r12/pr7`, against that registered repository's. `link`, `unlink` and `watch`
take an issue's or PR's URL only of that repository. A run's URL may name
another repository, where [CI](ci.md#another-repository) says who may act.

### Relations

The relation is required:

| Relation | Effect |
|---|---|
| `assigned` | The work the space exists for. The rules below and in [ready for review](completion.md#ready-for-review) apply. |
| `opened` | Records that the space created the item without assigning it. |
| `related` | Records an item the work relates to. |

A space links each item under one relation:

- Assigning an item replaces its opened or related link.
- Linking an opened item as related replaces that link, and the other way
  round.
- An assigned item refuses another relation until it is unlinked.

Linking an item again under its relation changes nothing but a newly known
title.

Link a PR as `related` to receive its full [activity](#what-a-watch-reports)
in a workspace or chat without taking responsibility for it. Shoal logs
the changes and delivers them to the agent automatically. If the space has
no agent, its coordinator receives the activity. Unlinking ends the watch.

Opened and related issues and PRs do not count toward completion or cleanup.
Shoal watches neither opened PRs nor opened or related issues. Only a space
assigned a PR or one that opened it can publish its review status, cancel CI
on conflict or automatically link its [merge runs](#merge-runs).

[`shoal status`](workspaces.md#find-the-spaces-of-an-item) finds the spaces
that link an item under any relation.

### Titles

Linking an issue or PR records its title. Later reads of the item on its forge
keep the title current. Workspace lists show the first assigned issue's title.

When the forge cannot be read, Shoal records the link without a title, and a
warning names the error.

### Assigned issues and PRs

Assigned issues accumulate without duplicates, in the order they were
assigned. The first names a new branch, gives a new PR its title and starts the
agent.

Assigned PRs accumulate without duplicates. Any PR of the repository can be
assigned, whatever its head branch, such as one pushed from the worktree on
another branch. A done workspace waits for its assigned PRs, as
[cleanup after `done`](completion.md#cleanup-after-done) says.

Assigned items keep a space from
[idle cleanup](removal.md#automatic-cleanup).

### An issue another space works

Assigning an issue that another space works is refused. Another space works
it when it links the issue as assigned and is not done, unless it is above or
below the space that assigns it. The refusal names each such space by number,
name and PR:

```text
$ shoal link 42 assigned
https://forge.example/team/repo/issues/42 is already worked by space 27 "Put agent sleep" (PR https://forge.example/team/repo/pulls/43)
Are you sure? [y/N]
```

On a terminal, the command asks before it assigns the issue anyway.
`-y`/`--yes` assigns it without asking, and a caller without a terminal
fails without it. `shoal start`, `shoal worktree add` and `shoal convert
workspace` make the same check for the issue they assign, before they
create anything. A restore or a move never refuses.

On a machine joined to a hub, other machines' spaces count too. While the hub
cannot be reached, the command assigns the issue with a warning that it checked
this machine's spaces only.

When two spaces come to work one issue, on one machine or two, both spaces'
agents hear of it, and so does each one's coordinator.

### Assignees on the forge

An open issue a space links as assigned gets the accounts that
[`[issue] assign`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#issues)
names among its assignees on the forge. Each account needs a token of its own
on that forge.

With the default, `"agent"`, the agent account is assigned while an agent works
the issue. An agent works the issue while the space is not done and either:

- the space's own agent runs, waits in the queue, restarts or is asleep, or
- an agent linked the issue, and no agent of the space's own has ended since.

Shoal takes the agent account off once no space whose agent works the issue
links it, as after `shoal done`, a stop that waits for `shoal resume`, the
agent's exit, an unlink or a removal. It takes off only an assignment this
Shoal made, so another Shoal acting as the same account keeps its own.

Shoal puts the agent account back when:

- an agent starts,
- `shoal resume` queues one,
- `shoal done --undo` withdraws the completion, or
- the issue loses an assignee while an agent here works it.

`"user"` adds your own login on every assigned link, whoever makes it. Shoal
takes it off once no space links the issue, if Shoal added it. `"both"` does
both, and `"none"` neither.

A closed issue keeps its assignees.

A warning on stderr and in the JSON `warnings` names the issue's other
assignees, or why the forge did not assign it. The link stands either way.

An assignee the forge refuses to change comes back as a warning, or else as an
`unassign_failed` alert. Both name the `shoal issue edit` command that changes
it.

A restored space, or one moved to another machine, assigns its issues again as
before. It also takes back the user's login that Shoal added there. The space's
JSON lists these assignments under `links.assignees`.

A start that waits in the hub's pool counts as a space whose agent waits in the
queue. The hub's machine assigns its issue under its own `[issue] assign` for
the start's repository. The machine that claims the start takes these
assignees over, as a moved space's machine does, and its own removal or
`shoal done` takes them off. A start cancelled or removed from the pool has
them taken off, unless another space on the hub's machine works the issue.

### CI runs

A run is linked only as opened or related. Its workflow is its title.
[`shoal ci run`](ci.md#start-a-run) links the run it starts as opened.

`shoal watch` follows a linked run until it finishes. The run stays linked
until it is unlinked or the space is removed. A linked run has no completion or
cleanup effect of its own; the merge runs below keep a space.

A PR's checks cover its runs. Link a run separately to follow it after
unlinking the PR.

### Merge runs

Where
[`[pr] watch_merge_runs`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs)
is on, Shoal links the default branch's runs for a space's merges itself. It
starts once it sees either:

- a PR linked as assigned or opened merge into the default branch, whether or
  not its agent took the PR's earlier updates, or
- a `shoal merge` of the workspace's branch push the default branch, for the
  commit it pushed, as [push after merging](branches.md#push-after-merging)
  says.

The background poll reads an opened PR only for this, and for its conflicts
where [`[ci] cancel_on_conflict`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
is on. It stops once it sees the PR merge or close, and reports nothing else
of it.

For ten minutes, the background poll lists the default branch's runs for the
merge commit the forge reports, or the commit pushed. It links each new run as
related, so the space hears how the run ends, as for any linked run.

Where [`[ci] cancel_superseded`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
is on, a newer head of the default branch may cancel the merge commit's runs.
The background poll then links, of each workflow, the first run on a default
branch commit that contains the merge, passing over a cancelled run that a
later one follows. It goes on listing past the ten minutes until the runs it
linked finish. A cancelled run without a later one ends its workflow's wait.
While a listed run's commit has not been fetched, the poll asks for a sync and
keeps listing for up to an hour after the merge.

Where the forge reports no merge commit, an assigned PR's merge update says
its runs cannot be followed. A lookup that finds no run records that in the
space's log.

Until the lookup ends and the runs it linked finish, the space stays from every
unattended removal, with `cleanup_reason` `merge_runs`. Meanwhile its asleep
agent counts as one an update wakes.

### Chats

A chat links items in its repository's registered checkout. Modes with
`implements = true` assign their issue. Other modes link it as related.
A plan chat reserves the issue for planning until the chat finishes. Use
`--yes` to start a second plan chat while the first is open.

A chat's assigned items neither complete nor remove it. Only its own
[`done`](completion.md#done-chats) records completion.
[Removal](removal.md#chats) says which of its links keep it from idle cleanup.

The activity Shoal polls for a chat's items reaches its agent with its alerts,
through the chat's hooks, and wakes it as they do. A chat's links go with it
when it is removed.

## View items

```sh
shoal view                     # every linked item
shoal view pr12                # one PR
shoal view --check rust        # the log of the assigned PR's failed check rust
shoal view --no-comments
shoal view --web               # open the items in the browser
```

`shoal view` shows every linked item as the forge reports it now, with the
relation it is linked under. A kind or an item narrows it, as in
[Select items](#select-items). An issue's or PR's URL may also name another
repository's item, which shows without failed job logs. `shoal view ci2765` shows a
run, as [CI](ci.md#view-a-run) says, and linked runs show the same way.

Outside a workspace or chat, `view` shows the item a number or URL names. It
reads the repository of the registered checkout it runs in, or the one `--repo`
or the URL names, as for [another repository](issues.md#another-repository).

A scoped caller views the items of any space it [reads](../design/permissions.md#reaching-any-space),
a workspace or a chat. It links and watches items only in the spaces it
controls.

[Agent accounts](agents.md#agent-accounts) say which login the daemon reads
with.

### What a view shows

Each issue and PR shows its title, state, author, labels, assignees,
milestone, description, comments, and reviews with their inline comments.

A PR adds:

- its branches;
- for each review, the `commit` it covers, where the forge reports one:
  GitHub, Forgejo and Gitea for every review, GitLab for a thread on the diff,
  and Bitbucket never;
- its `reviewers`, named as `pr edit --add-reviewer` takes them: on GitHub only
  those whose review is still requested, and on Forgejo and Gitea also those
  who approved or requested changes unasked;
- `behind`, how many commits its base has that its head lacks, left out for a
  closed PR and on Bitbucket;
- its `auto_merge` while the forge is to merge it once it can, with the
  `method` where the forge reports it, which Forgejo and Gitea do not;
- its merge conflicts, CI checks, runs waiting for approval and review state,
  which its status line sums up. A check that has not passed shows the
  description its forge reports, such as the finding a failing `shoal/review`
  waits for;
- its commits, oldest first, with the first seven characters of each ID, the
  subject and the Git author's name. JSON gives the full `id`, `subject` and
  `author` in `pr.commits`. When GitHub lists 250 commits, the heading and
  `pr.commit_limit` report that limit.
- the log tails of failed CI jobs, as below.

An issue adds the other spaces that work it, on any machine of the network, with
their PRs: every one besides those on the viewing space's ancestor line, as
[Workers of an issue](../design/links.md#workers-of-an-issue) says. While the
hub cannot be reached, it shows this machine's only. Where the forge records
dependencies, an issue also lists the issues that block it and those it blocks,
each with its title and whether it is open.

`--no-comments` leaves out comments and reviews.

### Comments and reactions

Each comment shows its ID. An inline comment that is a reply also shows the ID
of the comment that starts its thread. An inline comment shows whether its
thread is resolved.

The item and each comment show their reactions where the forge has them. A
terminal in a UTF-8 locale shows them as emoji, except the Linux console, and
anything else by name. Reactions take GitHub's names: `+1`, `-1`, `laugh`,
`hooray`, `confused`, `heart`, `rocket` and `eyes`. A GitLab emoji without one
keeps its GitLab name.

### Failed job logs

Each failed CI job shows the last whole lines of its log, up to 8 KiB, where
the forge [reads job logs](issues.md#capabilities). A line over 1 KiB is shortened to
its start and end. Shoal takes the tail after removing:

- terminal escape sequences,
- text a carriage return redrew,
- GitLab's section markers,
- the timestamps that GitHub and Forgejo start each line with.

The tail comes with the job's URL, and with its failing step where the runner
records it or Forgejo 17 and later lists it. On Forgejo, a note after the tail
says when the runner cancelled the job, or when the log stops without the
runner's end of the job, as a killed or disconnected runner leaves it. Then the
failing step's own commands may not have failed. Before the tail, the view
names up to eight tests that the log reports failed, with a count of the rest.
It reads the failures of cargo-nextest, the Rust test harness, Python's
`unittest` and pytest. Successful and pending checks show no log. The daemon
fetches logs as the repository's agent account. Of a log over 8 MiB, it keeps
the last 8 MiB and starts at its first whole line there.

`--check NAME` shows only that failed check's log, on one PR: the one given, or
else the assigned one. It takes the names `ci rerun --check` does, which
[CI](ci.md#check-names) describes. An unavailable log reports an error, and so does a check
that links no CI job in the repository, such as an outside service's.

### Failures and JSON

A failed lookup reports its error on that item. A review whose inline comments
could not be read keeps its body. The command exits 1 when an item could not be
read.

`--json` returns an array of items, with failed logs in `check_logs` and runs
with `kind` `ci`. With `--check` it returns a check log object. `reactions` on
an item or comment lists each reaction's `content` and `count`, and whether the
login that read it `reacted`.

### Open in the browser

`--web` opens the selected items in the browser instead and prints each URL.
It uses `open` on macOS and `xdg-open` elsewhere, and does not wait for the
browser. It prints the URLs also when the opener fails. Workspace processes
cannot use it.

## Watch items

```sh
shoal watch                     # all watched items
shoal watch pr                  # only PRs
shoal watch pr12                # one PR, without linking it
shoal watch --timeout 600
```

`shoal watch` waits for activity on the space's assigned issues, its starting issue, assigned
and related PRs and linked runs. `watch pr`, `watch i` and `watch ci` keep one
kind.

`watch <selector-or-url>`, such as `watch pr12`, watches an item
without linking it or changing completion. A PR named this way may have its
head branch in a fork.

A [chat without a repository](chats.md#master-session) watches what is queued
for it and the spaces below it, of every kind or the one given. It also watches
an item named by its URL in that registered repository, or for a number in the
one `--repo` names.

### Polling

The daemon polls the linked items of every ready workspace, and of every chat
of a repository, about every 30 seconds, whether or not its agent runs. It
queues what it observes for the next watch, which then returns at once.

The daemon reads linked items from the forge their URLs name. Git failing in
the worktree therefore holds back only the branch conflict check. A watch of an
item named on the command line still reads the `origin` remote with Git.

Polling continues even when PR cleanup is disabled. Shoal keeps reporting
activity on a watched PR after it merges, including comments, reviews,
inline comments and completed checks. Once the space is done, Shoal stops
polling items it has seen merge, close or finish.

On Forgejo, comment and review changes are grouped. A PR's CI results are the
commit statuses of its head commit, read with the host's token when it has
one.

### What a watch reports

A watch returns on:

- comments, reviews and edits,
- dependencies added to or removed from an issue,
- completed CI checks,
- new merge conflicts,
- closing, reopening and merging,
- a merged base workspace.

Each update has its item's URL, its kind and a message. A comment update counts
the new, edited and deleted comments and reviews by kind and author.

An `edited` update names what changed of the item's title, description,
labels, assignees and milestone, and of a PR's draft state and base branch,
such as `Labels added: bug; title changed to "Fix"`. Shoal's own retargeting of
a stacked PR arrives as its `base_merged` update instead.

An `edited` update of an issue also names each item a "blocked by"
dependency added or removed, such as
`Now blocked by https://forge.example/team/repo/issues/12`. Forgejo, GitHub and
GitLab record dependencies; on a repository that turned them off, and on
Bitbucket, a watch reports none. [Implementing agents](progress.md#a-blocked-agent)
wait on these dependencies automatically.

A failed check's update names its failing step where the runner records it,
a cancelled or cut-off job and up to five failed tests, as
[failed job logs](#failed-job-logs) describes, and a command to read the log.
A failed log lookup stays on that check's update.

`shoal view` and `item_activity` events show each check as it completes.

### Changes a space made itself

A watch leaves out the comments, review thread replies, edits, dependencies,
closing and reopening the space made itself through Shoal. That covers its own items and
those of a space below whose activity it receives. The agent of a space below
that has its own agent still hears of them.

No watch reports the assignees Shoal adds or removes on its own.

The same change made another way, such as in the web interface, is reported.

### Held checks

A passing check waits while another check on the PR's head commit is pending.
It arrives with a check that fails or does not pass, or with the last pending
one. A new head commit drops the passes held for the previous one.

### Merge conflicts

A PR's conflict is reported once two polls in a row see it at the same head and
base commits. It is reported again when it persists across new ones.

An unfiltered watch without an assigned PR also returns when the workspace's
branch newly conflicts with the default target of
[`shoal conflicts`](branches.md#conflicts). The update names the branch and the
conflicting paths. It leaves out a target that already has HEAD's changes, as
[removal](removal.md#branches) decides merges. With nothing linked, the watch
waits for that alone.

With an assigned PR, the forge reports the conflicts. The watch and the agent's
deliveries then report only the
[files changed on both sides](branches.md#files-changed-on-both-sides), such as
`Changed on both sides with main: src/version.rs`.

Once the assignment is done, the work is finished and Shoal checks the branch
no more.

A workspace whose branch conflicts with another unfinished workspace's also
receives a `merge_conflict` update on its branch, as
[conflicts between spaces](branches.md#conflicts-between-spaces) says.

### CI run updates

A run delivers a `ci_completed` update each time it finishes, with:

- its final state, `cancelled` for a failed run whose jobs stopped only by
  being cancelled;
- each failed job's failing step, where its log or Forgejo's step list names
  one, whether the job was cancelled or cut off, and up to three tests its log
  reports failed, as [failed job logs](#failed-job-logs) describes;
- a pointer to `shoal view ci`.

A finished run stays watched while it is linked, until the space is done. A
later attempt of it, such as an automatic retry, `shoal ci rerun` or a rerun on
the forge, reports its finish the same way.

### Alerts

A new [alert](alerts.md) ends a watch at once, ahead of item activity. It does
so even when the watch would otherwise fail for lack of linked items. `--json`
returns an `updates` array, and an `alerts` array when alerts arrived.

### What a watch has seen

Watches share a cursor per workspace and item, which survives restarts.

When a workspace or chat gets a new assignment after its agent starts,
the agent receives the issue or PR in one `assigned` update. This includes
an existing PR that `pr open` finds. Shoal skips the update for items the
same command creates and for repeated assignments.

Linking an item or starting a new agent session marks past comments and
edits as seen. The watch still reports failed checks, conflicts and the
item's state.

A watch of an item the space does not follow reports its existing activity
first.

Pending updates replay until the CLI acknowledges successful output. Unlinking
an item discards its cursor.

### Waiting

`--timeout <seconds>` bounds the wait to 1–3600 seconds. Without it, the wait
is unbounded. When the timeout expires, the watch returns an empty array and
`timed_out: true`.

A newer watch in the same workspace supersedes a running one. The running one
returns an empty array and `superseded: true`, without taking updates. Updates
acknowledged while a newer watch runs stay pending for it.

A watch survives daemon restarts. It waits up to two minutes for a daemon that
went away to return and know the caller's scope again, and 10 seconds for one
that was not running.

Scoped callers watch only in their own workspace and its child workspaces. A
watch also reports the activity its agent receives from
[child workspaces](create.md).

### Failed lookups

A failed lookup of a linked item, or of one of its sources such as CI, reports
a `lookup_failed` update instead of failing the watch. The item's last
observation stands until a lookup succeeds. A watch of an item named on the
command line fails when that item cannot be read.

Each source's failures are reported once per outage, whatever the error and
however often a poll in between succeeds. They are reported again only once
the source has not failed for 10 minutes and fails again. Status lines and
`shoal view` show the current error.

A forge's [rate limit](issues.md#rate-limits-and-retries) makes polls wait
instead of reporting lookup failures. So does a branch check whose files
stall, which the daemon reports to the user instead.

## Unlink items

```sh
shoal unlink assigned           # every assigned item
shoal unlink pr assigned        # every assigned PR
shoal unlink ci2765 related     # one run
```

`shoal unlink <relation>` removes the space's items of that relation.
`unlink i`, `unlink pr` and `unlink ci` remove one kind, and a selector or
URL removes one item. Unlinking fails when it selects nothing linked.

Removing the last link neither marks the space done nor withdraws a recorded
completion.
