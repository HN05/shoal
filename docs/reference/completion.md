# Completion and ready marks

| When to use it | Command | How to undo it |
|---|---|---|
| You need review or a decision before continuing | [`shoal ready`](#ready-for-review) | `shoal ready --undo` |
| The assignment is finished | [`shoal done`](#assignment-completion) | `shoal done --undo` while the space exists |

Both tell the coordinator. Only `done` can trigger completion cleanup.
Neither command merges work.

## Assignment completion

`shoal done [space]` records that the space's work is finished at its HEAD. It
notifies the space's [coordinator](create.md#coordinators).
Completion does not check or claim that the work merged.

Only `done` completes an assignment. Closing an issue or merging a PR does
not. [Merged cleanup](removal.md#merged-workspaces) removes a merged workspace
nobody uses, whether or not its agent ran `done`.

A scoped agent marks only its own space or a space below it done.

### What `done` does

`done` records the completion and closes the space's open
[threads](threads.md).

It then stops the space's [demos](demos.md). `--keep-demos` leaves them
running until cleanup removes the space. When a demo does not stop, the
completion stands and `done` fails, naming `shoal demo stop`, which stops it.

Running `done` again replaces the recorded completion when anything it records
differs. It fails when it would change nothing: the same completion, no open
thread to close and no `hooks.post_done` to run again.

A missing `--attach` file or an invalid `--summary` fails before `done` stops
or records anything.

### Hand back results

```sh
shoal done --summary "Verified the upgrade" --attach report.txt
```

Use one line of up to 512 bytes without control characters. The summary
becomes the [status line](progress.md) and appears in the completion
notice. Repeat `--attach` for up to 64 files of at most 100 MiB each.
Shoal copies them to [attached files](files.md) and lists their names
in the completion's `results`.

### Work integrated elsewhere

`--integrated` records that another branch has the work under new commits, as
after a cherry-pick or a rebase that edited them. Until HEAD moves, commits
that no remote or default branch has no longer keep the workspace from
completion cleanup. Uncommitted files still keep it, and removal keeps its
branch. `list --json` gives the completion with `integrated`.

### Done without a worktree

A [space without a worktree](workspaces.md#spaces-without-a-worktree) records
its checkout's HEAD, or an empty HEAD without a repository. It has no branch
and rejects `--integrated`. Its agent can continue until cleanup removes the
space. `shoal list --no-worktree` shows it as `finished`.

### Cleanup after `done`

[`[cleanup.done] enabled`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup)
decides whether `done` requests cleanup. `--cleanup` requests it when the
setting is off.

Completion cleanup waits no idle period, only the
[grace period](removal.md#grace-period). It then removes the space and the spaces below it, stopping their
agents and tracked commands. It deletes or [keeps](removal.md#kept-branches)
the branch and releases resources as every removal does. A tracked agent's exit starts a cleanup sweep right after its
exit hook, without waiting for the next poll.

A workspace whose worktree another space
[holds](workspaces.md#give-a-space-access-to-a-worktree) goes whatever its
files, commits and PRs, since the worktree stays. With a watched PR and a
workspace stacked on it, it still waits for the merge, which moves the stack.
Any other workspace goes once its work is kept:

- With a watched PR, it goes once its [PRs have merged](#watched-prs).
- Without one, its files must be clean and every commit pushed, as
  [automatic cleanup](removal.md#what-keeps-a-workspace) means it, unless the
  completion is integrated.

Shoal checks the files and the done HEAD again after it stops the agent and
runs the removal hooks. When HEAD changed, cleanup waits for a new `done`.
A space without a worktree goes whatever PRs it watches.

A thread the space opened after `done` that waits, or a pending
[PR proposal](approvals.md#approval-for-agent-issues-and-prs) keeps the space.
A failed cleanup keeps the space and its ownership, and its `cleanup` section
shows the error. To review the files once the space is done,
[hold its worktree](removal.md#holds) from another space. Removal, except of a
disposable space, can be undone with
[`shoal restore`](removal.md#restore-a-removed-space).

### Watched PRs

A done workspace with watched PRs goes once every one has merged and either:

- at least one contains the current HEAD, or
- the freshly fetched default branch has HEAD's changes, as after a rebase
  that followed the merge.

Shoal looks the PRs up only after `done`. A confirmed set survives a restart
without another lookup. An invalid PR registration keeps the workspace.
The space's `cleanup` section shows lookup and removal errors, which its JSON
gives in `pr_watch`.

[`[cleanup.pr] enabled = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup)
pauses this, apart from idle cleanup. Linking and unlinking still work.

### Without cleanup

A completion without cleanup keeps the space from idle and PR cleanup, across
restarts, until a `done --cleanup` or an explicit removal. It leaves tracked
commands running. [Merged cleanup](removal.md#merged-workspaces) still applies.

An assigned issue likewise keeps a workspace from idle cleanup, but not from
merged cleanup.

### Withdraw a completion

`shoal done --undo [space]` withdraws a recorded completion. It fails when
none is recorded. A scoped agent withdraws only its own space's completion or
that of a space below it.

The results stay among the attached files. The summary goes with the
completion, but the status line stays. Linked issues and watched PRs stay.
`--undo` does not keep the space: cleanup goes on as if `done` had not run.
Its [saved watches](links.md#watches-of-a-done-space) resume with one alert of
what the space missed.

With `--json`, it returns `{"withdrawn": <completion>}`.

### The completion hook

`hooks.post_done` runs in the daemon after Shoal records the completion, and
before cleanup. It runs even when the space is kept. Each `done` runs it again,
and a daemon restart does not replay it.

The hook runs without a terminal, with a 60-second limit. Its working
directory is the one the space's agent works in. A space without a repository
runs the global config's hook in its `root_dir`, with the global config's
`[env]`. The hook receives the [hook environment](setup.md#hook-environment)
and `SHOAL_DONE_CHOICE`, `keep` or `cleanup`.

When the hook cannot start, fails or runs past its limit, `done` fails with
the reason and Shoal records a `hook_failed` alert. The completion stands, and
cleanup goes on.

While the hook runs, Shoal refuses lifecycle and permit changes. The hook
holds its space's completion and PR lock, so it must not run Shoal commands
that change that space's completion or the PRs it watches.

### The agent-exit hook

`hooks.post_agent_exit` runs when the agent of a ready workspace or a space
without a worktree exits, beside the exit's alert. It also runs for configured
agents and disconnects. It runs after Shoal acknowledges the wrapper's exit,
and not while a removal has the space. Plain commands and restarts run no exit
hook, and removal runs its own hooks.

It runs where `hooks.post_done` runs, under the same rules, with these
variables:

- `SHOAL_AGENT`: the agent.
- `SHOAL_AGENT_EXIT_CODE`: the exit code, empty on a disconnect.
- `SHOAL_AGENT_EXIT_COMPLETE`: `true` when none of the agent's processes
  remain, otherwise `false`.

A failed hook only records `hook_failed`. An agent's exit does not complete its
assignment. The exit hook may run `shoal done` only when no `hooks.post_done`
is configured.

## Ready for review

```sh
shoal ready                   # Mark every linked item, or the space when none are linked
shoal ready pr12              # Mark one linked PR; `ready i` marks the linked issues
shoal ready --undo            # Withdraw every mark; select a kind or item as for unlink
shoal ready --undo --draft    # Also return the PRs whose marks it withdraws to draft
```

Mark a linked issue or PR, or the space itself when nothing is linked.
Use `shoal send` to explain the decision you need. A ready mark leaves
cleanup unchanged.

### Mark items

`shoal ready` selects items as `shoal link` does, and each selected item must be
linked. Selecting a kind with no linked items fails.

In a workspace, push HEAD before marking a PR. The PR must be open
and its forge head must match HEAD.
[Spaces without a worktree](#marks-without-a-worktree) have no branch to
check. Shoal prints skipped PRs and the reasons on stderr. The command fails
if you selected a skipped PR explicitly or nothing remains to mark.

Marking again refreshes a mark. Marking linked items replaces the mark made
while nothing was linked. A mark carries no commit, so new commits leave it as
it was.

A scoped agent marks only its own space. For the user, `--space` selects
another workspace or a space without a worktree.

### Where marks show

`list --json` lists marks as `review`, each with `kind`, `url` and
`created_at`. `shoal inbox` lists them across repositories.

While a marked space's agent reports `working`, lists show the space `working`
and the inbox leaves its marks out. They show again once the agent's turn ends.

Each mark and withdrawal is a [space event](log.md#space-events).

### Withdraw marks

`shoal ready --undo` withdraws marks. It fails when it selects none.

Unlinking an item withdraws its mark, and removing the space deletes all its
marks.

### Draft PRs

Before the hook runs, `shoal ready` takes each marked open draft PR out of
draft, as `shoal pr edit --no-draft` would.
[`[pr] undraft_on_ready = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs)
keeps the PR a draft and the mark local.

`shoal ready --undo --draft` first returns the open PRs whose marks it
withdraws to draft. `[pr] draft_on_unready = true` does so by default, and
`--no-draft` overrides it.

When the forge refuses the change, the command prints the forge's error and
exits non-zero. Both commands keep the marks, so either can be retried.

Marks never change issues. Unlinking a PR leaves its draft state as it is.

### Convention warnings

`shoal ready` then adds each marked item's label
[convention warnings](issues.md#repository-conventions) to its mark as
`warnings`, and prints them on stderr. Shoal never stores them.

### The ready hook

`hooks.post_ready` runs in the daemon after Shoal records the marks, under the
rules of [the completion hook](#the-completion-hook).
`SHOAL_REVIEW_MARKS` holds the JSON array of the marks just recorded. A failed
hook records `hook_failed` and keeps the marks. Every `shoal ready` runs it
again.

### Marks without a worktree

The checkout a
[space without a worktree](workspaces.md#spaces-without-a-worktree) runs in is
not on a PR's branch. So the space marks each linked open PR whatever its head
on the forge. It also marks its linked issue, or the space itself when nothing
is linked.

`list --no-worktree` shows a marked space without a worktree as `ready`.
`inbox` lists its marks, and `list --json` lists them as the space's `review`.

The [review gate](reviews.md#review-gates) does not apply to these marks.

`hooks.post_ready` runs where the space works: its repository's checkout. It
gets the repository's `[env]`, whose `{path}` is that directory and `{repo}`
the repository. A space without a worktree has no `{workspace}`, `{branch}` or
ports.