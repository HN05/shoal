# Links and watches

Use `link` to record an item's relationship to a space, `view` to read
it now and `watch` to wait for changes. For Shoal discussions see
[linking a thread](threads.md#read-and-link).

## Link an item

```sh
shoal link i42 assigned                 # an issue, by its selector
shoal link pr12 opened                  # a PR
shoal link i related                    # pick an open issue on a terminal
shoal link https://forge.example/team/repo/actions/runs/2765 related
shoal link r12/pr7 related              # a PR of registered repository r12
shoal link i42 assigned --space 5       # link to another space
```

### Select items

Use a selector or URL. A bare number could name an issue, PR or run.
Use `--space` to pick a different space. You may view items in spaces you can
read and change links in spaces you control.

By default numbers refer to the space's origin. Prefix a selector with a
registered repository as in `r12/pr7`. Use a matching repository URL for
issues and PRs. A [run URL](ci.md#another-repository) can point elsewhere.

For `view`, `watch` and `unlink`, a kind such as `pr` filters the selection.
For `link`, it opens a terminal picker. Runs always need a selector or URL.

### Relations

| Relation | When to use it | Automatic activity |
|---|---|---|
| `assigned` | The space owns an issue or PR | Full updates |
| `opened` | Record what the space created | Runs only |
| `related` | Follow work without owning it | PRs, runs and the space's starting issue |

Each item has one relation. Repeating it is safe. You can switch between
opened and related or promote either to assigned. Unlink an assignment
before changing it to another relation. A title lookup failure leaves
the link in place.

Assignments protect against [idle cleanup](removal.md#automatic-cleanup).
The first assigned issue supplies the default branch name for new work
and the default PR title. You may assign several PRs with different
heads. A [done workspace](completion.md#cleanup-after-done) waits for
its assigned PRs. Only assignment or creation gives a space responsibility
for review status, conflict cancellation or merge runs.

### An issue another space works

Shoal lists unfinished workers outside your space's ancestor and descendant
lines. Confirm to share the issue. Use `--yes` without a terminal. Starts
and worktree creation check too. Restores and moves keep assignments.
If the hub is unavailable, Shoal warns that only local workers were checked.
Both spaces and their coordinators hear about new overlaps.

### Assignees on the forge

[`issue.assign`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#issues)
controls who appears on an open assigned issue. Each login needs a token.

- `agent` (default) covers running, queued, restarting and sleeping agents.
  An agent-made link also counts until the space's own agent ends.
- `user` adds your login for the life of the assignment.
- `both` applies both rules. `none` disables automatic assignment.

Shoal removes its own assignments when the last qualifying space stops
using them. Closed issues keep assignees. Moves, restores and hub pool
handoffs carry assignment responsibility. A warning or `unassign_failed`
alert gives the corrective command. The link survives a forge failure.

### CI runs

Use `opened` or `related`. [Starting a run](ci.md#start-a-run) records
it as opened. A PR already reports its checks. Link a run separately to
follow retries even after unlinking the PR.

### Merge runs

With [`pr.watch_merge_runs`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs),
Shoal looks for default branch runs for ten minutes after an assigned
or opened PR merges there or a local merge pushes there. It links runs
as related. An absent merge commit prevents tracking. Check the space
log if no run appears.

With `ci.cancel_superseded`, a later run that includes the merge can
replace a cancelled run. Discovery continues while linked runs remain
unfinished and can wait up to an hour for missing commits. Discovery and
unfinished merge runs block unattended removal even after `done`.

### Links without a worktree

A space without a worktree links items in its repository's registered
checkout. Modes with `implements = true` assign their issue. Other modes link
it as related. A plan space reserves the issue for planning until the space
finishes. Use `--yes` to start a second plan space while the first is open.

A space's assigned items neither complete nor remove it. Only its own
[`done`](completion.md#done-without-a-worktree) records completion.
[Removal](removal.md#spaces-without-a-worktree) says which of its links keep
it from idle cleanup.

The activity Shoal polls for a space's items reaches its agent with its
alerts, through the space's hooks, and wakes it as they do. A space's links go
with it when it is removed.

## View items

```sh
shoal view                     # every linked item
shoal view pr12                # one PR
shoal view --check rust        # the log of the assigned PR's failed check rust
shoal view --no-comments
shoal view --web               # open the items in the browser
```

Use a selector for a single item. An issue or PR URL can show another
repository's item without failed job logs. Outside a space, select the
repository through a checkout, `--repo` or the URL.
`--summary` shows a [status line](workspaces.md#status-lines) per item.
[Choose what a view shows](workspaces.md#choose-what-a-view-shows) describes the
JSON, which every entity shares.
`--pick` picks one of the linked items on a terminal.

### What a view shows

Issues and PRs include the description, state, labels, assignees, milestone
and discussion. Use `--no-comments` to omit comments and reviews. Use the
post numbers to [reply or react](issues.md#comments-and-review-threads).

Issues show blockers and other workers. If the hub is unreachable you
see only local workers. PRs show branches, commits, review state, checks,
runs awaiting approval, conflicts and automatic merge settings where
available. GitHub limits the commit list to 250 (`pr.commit_limit`).

### Failed job logs

A failed job includes up to 8 KiB of log tail where available. Check the
failing step and named tests. A cancelled or cut-off job can mean runner
failure even when the step's commands succeeded.

`--check NAME` shows only that failed check's log, on one PR: the one given, or
else the assigned one. It takes the names `ci rerun --check` does, which
[CI](ci.md#check-names) describes. An unavailable log reports an error, and so does a check
that links no CI job in the repository, such as an outside service's.

### Failures and JSON

A failed lookup reports its error on that item. A review whose inline comments
could not be read keeps its body. The command exits 1 when an item could not be
read.

`--json` returns [`views`](workspaces.md#choose-what-a-view-shows). An issue or
PR is under `details.item`, with failed logs in `check_logs`, and a run under
`details.run`. With `--check` it returns a check log object. `reactions` on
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

A [space without a repository](workspaces.md#spaces-without-a-repository)
watches what is queued for it and the spaces below it, of every kind or the
one given. It also watches an item named by its URL in that registered
repository, or for a number in the one `--repo` names.

### Polling

Shoal polls about every 30 seconds even when agents sleep. A queued
update returns immediately. Merged PRs can still receive comments,
reviews and checks. Once the space is done, polling stops for items
already seen to merge, close or finish.

### What a watch reports

Watch for discussion, edits, dependency changes, completed checks,
conflicts, state changes and a merged base workspace. A failed check
includes a command to read its log. Use `shoal view` for the current
state while updates wait.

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

Shoal can confirm a PR conflict locally. Otherwise it waits for two
consecutive reports at the same head and base. New commits can trigger
a fresh report.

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

Each finished attempt of a linked run produces `ci_completed`, including
retries while the space is unfinished. Check `shoal view ci` for failed
steps, tests and signs that a runner stopped early.

### Alerts

A new [alert](alerts.md) ends a watch at once, ahead of item activity. It does
so even when the watch would otherwise fail for lack of linked items. `--json`
returns an `updates` array, and an `alerts` array when alerts arrived.

### What a watch has seen

Watches share a cursor per workspace and item, which survives restarts.

When a space gets a new assignment after its agent starts, the agent receives
the issue or PR in one `assigned` update. This includes an existing PR that
`pr open` finds. Shoal skips the update for items the same command creates and
for repeated assignments.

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

## Saved watches

```sh
shoal watch pr42 --save
shoal watch s21/pr --save
shoal watch s12/progress,blockers --save
shoal watch m:offline --save --on added
shoal watch 'm[memory/free<10GiB]' --save --on added,removed
shoal view watches
shoal unwatch s21/pr
```

With `--save`, `watch` takes [selectors](workspaces.md#choose-what-a-view-shows),
saves a watch of each and returns. Shoal then sends an [alert](alerts.md)
when something changes. `--save` goes away once `shoal wait` replaces waiting
with `watch`, which then always saves (#5656).

Inside a space, a watch belongs to that space, and a kind alone, such as
`pr`, is the space's linked items. `--space` names another space you control.
Outside any space, the watch is yours and its alerts come to you. A space
watches only what it may read.

A set, such as `s21/pr`, follows whatever is in it at the time, and may be
empty at first. A path that starts from one entity, such as `s21`, follows
that entity to its next number. The watch ends once the entity is gone.

### What a saved watch reports

Saving a watch reports nothing by itself. From then on it reports:

| `--on` | When |
| --- | --- |
| `added` | an entity comes to the set |
| `removed` | an entity leaves the set, is gone, or can no longer be read |
| `changed` | a field you selected changes, or the entity's state, or something happens to it |

Without `--on`, it reports all three. Watching a space whole reports what its
work comes to, such as links, threads, approvals, blockers and completion.
`s12/log` reports every entry of its log. It includes what your own space did
to an entity.

`s12/ports` reports each port the space reserves or releases, and
`s12/ports/web/number` when that number changes. Every
[path to a lease](resources.md#view-leases) works this way. `s12/history`
reports the newest request for a clean simulator and its status. A watch
cannot follow `catalog`.

An alert starts a turn of the agent, so a space's watches leave out what those
turns change:

- your own space, and the alerts that watches send;
- in a path that follows what agents do right now, such as `s:idle` or
  `s/state`, every space that has saved watches itself.

`watch --save` refuses a path that every turn changes, such as
`m1/memory/free`. Watch a condition instead, such as `m[memory/free<10GiB]`.
Your own watches outside any space follow all of these, except the alerts that
watches send.

One alert covers everything that changed since the space read the last one.
An entity on a machine that does not answer stays in its set until the
machine does. `view watches` says what it could not read.

`view watches` lists each watch with how many entities it follows and how
many changes wait. Saving a path again replaces its `--on`. `unwatch` ends
a watch and drops what waits for it.

### Watches of a done space

`shoal done` suspends the space's watches, so nothing wakes it.
`shoal done --undo` resumes them. One alert then reports what the space had
not read and what it missed meanwhile. A watch that Shoal cannot read then
reports once it can. Where Shoal cannot tell everything that happened, the
alert says so and gives the current state.

The watches of a removed space come back with `shoal restore`, and a move
takes them along. Both report what the space missed in the same way.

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
