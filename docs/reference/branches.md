# Branches and merges

Use [diff](#diff) to inspect work, [refresh](#refresh) to bring an
unchanged workspace up to date and [conflicts](#conflicts) to check a
merge. [Merge one worktree into another](#merge-one-worktree-into-another) to
combine work before it lands. For branch creation and renaming see [workspaces](workspaces.md#branches).

## Merge into the default branch

```sh
shoal merge pr12
shoal merge pr
shoal merge --no-push
```

Name a PR by selector, number or URL to [merge on the forge](issues.md#merge-a-pr).
Use `pr` alone for the assigned PR. With no item, Shoal uses the space's
only open assigned or opened PR. If several qualify, name one.

With the [merge queue](issues.md#through-the-merge-queue) enabled, Shoal
queues the PR and refuses local merges. Use `shoal pr open` first if
you have no PR.

Otherwise, without such a PR, a workspace merges locally and a space without a
worktree cannot merge. Close an open PR first to merge locally. Only local
merges accept `--push` or `--no-push`. Only PR merges accept `--auto`,
`--cancel-auto` or `--delete-branch`.

Use `-s SPACE` to select the space. Your permissions apply. Local merges
and unmerges use the workspace machine's checkout and settings.

### Local merges

A local merge serves a repository without PRs. It has these requirements:

- When the default branch has an upstream, Shoal fetches and fast-forwards it
  first. A default branch ahead of its upstream stays so. A diverged branch or
  a failed fetch refuses the merge.
- No managed workspace has the default branch checked out, and any other
  checkout of it is clean.
- The workspace is clean and on its recorded branch.

The merge takes its method from `-X`, else from
[`[merge] method`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#merges):

- `merge`, the default, fast-forwards the default branch, or makes a merge
  commit of the two branches as `git merge` would. It touches no checkout.
- `squash` makes one commit on the default branch, authored by whoever merges.
  Its files are the merge of the default branch and the branch, as
  `git merge --squash` and a commit make them. `--message` gives its message.
  Without it, a branch of one commit keeps that commit's message, and a branch
  of several gets Git's own squash message.
- `rebase` copies the branch's commits that the default branch lacks onto it,
  as `git rebase` copies them, and keeps their authors. It works in a worktree
  of Shoal's own and leaves merge commits out.

Only `squash` takes `--message`. Every method moves the default branch to the
commit it made and fast-forwards the default branch's checkout. A squash or
rebase leaves the workspace's branch as it was, as a forge's squash or rebase
merge leaves a PR's branch.

A merge that does not apply cleanly changes nothing. Merge the default branch
into the workspace with Git (`git merge main`), or for a rebase merge rebase
the workspace onto it (`git rebase main`). Resolve the conflicts there and run
`shoal merge` again.

`rm` and automatic cleanup count merged commits as pushed.

### Approval of an agent's merge

The [review gate](reviews.md#review-gates) still applies. Unless both
`merge` and `push` allow direct action, check `shoal approvals` after
exit 2 with `approval_pending`. After approval, repeat the command once.
Shoal rechecks the merge. A denial blocks that commit.

Review the branch tip, method, squash message, push destination, other
local commits that would be published and sensitive files changed on both
sides. A change to any of these requires fresh approval. Syncing upstream
alone leaves the request valid.

### Push after merging

With [`[merge] push`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#merges),
or `--push` for one run, Shoal pushes the default branch to its upstream after
merging. `--no-push` keeps one merge local. A merge that would push a default
branch without an upstream is refused before it merges. A failed push keeps the
merge.

Where [`[pr] watch_merge_runs`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs)
is on, the workspace follows the default branch's [runs](links.md#merge-runs) for the
commit the push published, as it follows a merged PR's. It reads them on the
forge of the first URL the push went to on a network host.

### Interrupted merges

A local merge goes on after its worker exits or the daemon restarts. Shoal
checks the repository first, so it neither merges nor pushes twice. After a
restart, an alert tells the space that asked for the merge how it ended. A
cancel stops a merge until the default branch holds it. From then on, the
merge finishes, including its push.

### Confirmation

Shoal asks before a merge that pushes and before any merge with
[sensitive files changed on both sides](#files-changed-on-both-sides).
Check the same details as for [agent approval](#approval-of-an-agents-merge).
A changed plan invalidates the confirmation.

`--yes` skips the prompt. Without a terminal or with `--json`, a merge
that would prompt fails without it. Setting `merge.confirm = false`
skips the push prompt only. Agent approval covers the push, but agents
still need `--yes` for sensitive files.

### Turn local merges off

`[merge] enabled = false` turns local merges off for a repository that merges
only through PRs. It refuses a local merge and an agent's request for one, and
points to `shoal pr open` and `shoal merge`.

## Merge one worktree into another

```sh
shoal merge w12 --into w3                  # Worktree 12's work into worktree 3
shoal merge w12 --into w3 -X squash --message "Take the fix"
shoal merge --into w3                      # The worktree you are in
```

`shoal merge <worktree> --into <worktree>` merges the committed branch of one
worktree into the branch of another, in that worktree. The uncommitted and
untracked files of the first then arrive there as uncommitted changes, never as
a commit. The first worktree keeps its branch and its files. Without a
worktree to merge, Shoal takes the one containing the current directory, which
a terminal confirms, else offers a picker.

`-X` and `--message` work as for [a local merge](#local-merges), and without
`-X` the taking worktree's `[merge] method` applies. The merge neither fetches
nor pushes. `[merge] enabled`, the `merge` permission and review gates do not
apply.

The taking worktree need not be clean. Shoal refuses, changing nothing:

- when the merge would not apply cleanly,
- when the merge or the uncommitted files would touch a file with uncommitted
  changes there,
- when the uncommitted files would replace a file it ignores,
- when either worktree has no branch, or they are of different repositories,
- while either worktree is not ready, as during a removal.

An agent needs write access to the worktree that takes the work and read access
to the other, through a space it controls or reads. The agent that works in the
taking worktree gets a message naming the merged branch and the files that
arrived, unless it ran the merge.

A squash or a rebase makes new commits, so the merged worktree's own still
count as unpushed. `shoal done --integrated <workspace>` records that the other
branch has them.

## Undo a merge

`shoal unmerge [-s SPACE]` undoes the workspace's latest local merge into the
default branch while that merge is unpushed. It works for every method. The
branch and its commits stay as they are. When cleanup deleted the branch,
`unmerge` creates it again at the commit that merged.

Restore a workspace that cleanup removed with `shoal restore <workspace>`
first. `unmerge` names that command when it refuses. After an unmerge, the
branch's commits no longer count as merged, so cleanup keeps the workspace.

When the default branch is still at the merge's result, Shoal moves it back to
the commit before the merge. When commits came after the merge, Shoal replays
them onto that commit with `git rebase --rebase-merges`, in a worktree of its
own, and then moves the default branch to the result. Each later merge keeps
its merge commit, so you can unmerge it in turn.

A cancel before the default branch moves changes nothing. Once it moves, the
unmerge finishes. An unmerge goes on after a daemon restart, and an alert tells
the space that began it how it ended.

The default branch has the same requirements as for a
[local merge](#local-merges). An agent's scoped `unmerge` needs approval under
the same `merge` and `push` permissions. The request names the merge it undoes,
and after approval the agent's retry undoes it.

### When unmerge refuses

`unmerge` changes nothing and says why when:

- the default branch's upstream has the merge's result, as the last fetch saw
  it,
- a later merge's branch contains the unmerged branch's commits, as a stacked
  workspace's does, since the replay would bring them back; the refusal names
  that merge, to unmerge first,
- a later merge commit records changes its parents do not merge into by
  themselves, such as a conflict resolution, which the replay would drop,
- the default checkout has ignored files where the undone default branch has
  files, since Git would overwrite them; this happens when the merge stopped
  tracking a path that was then recreated locally,
- the replay does not apply cleanly,
- a merge of the repository has yet to push the default branch, which would
  publish what the unmerge undoes; run `unmerge` again once that merge ends.

For a pushed merge, the refusal gives the revert that undoes it, for you to
push:

| Merge | Revert |
|---|---|
| Merge commit | `git revert -m 1 <commit>` |
| Squash | `git revert <commit>` |
| Fast-forward or rebase | `git revert <before>..<commit>` |
| Fast-forward that brought merge commits | the inverse diff, applied and committed |

After you revert a merge commit or a fast-forward, Git still counts the
branch's commits as merged. Merging the branch again then brings in only newer
commits. After you revert a squash or rebase, merging the branch again brings
its changes back.

## Refresh

```sh
shoal refresh              # The workspace this runs in, otherwise a picker
shoal refresh 4            # Workspace 4
```

`shoal refresh [WORKSPACE]` brings a workspace up to date with what it was made
from, while the workspace holds nothing of its own:

| Workspace | Refresh moves it to |
|---|---|
| On a branch with an upstream | the upstream, fetched |
| Any other branch workspace | the branch it builds on: its base workspace's, else the branch its recorded base names (a remote one fetched), else the local default branch, synced first as `shoal repo sync` does, or as the checkout has it when that sync fails |
| At a commit made for a PR | the PR's head as the forge reports it now |
| At a commit made for a branch | the branch's tip, resolved as `--base` resolves it |
| At a tag or a bare commit, or a copy of a checkpoint | nothing: it is up to date |
| A copy of a live workspace | the source's current files, copied again |

A branch workspace's branch moves only by fast-forward, never by rebase or
merge. A copy's branch follows its source's HEAD, wherever that went. A
workspace at a commit is checked out at its new commit. That commit becomes its
starting commit, which `shoal diff` compares with.

`--json` prints the workspace with `target`, `from` and `to` (HEAD before and
after), `up_to_date`, and `setup`, which says whether setup ran again.

### Up to date or refused

If the workspace already contains the target, refresh does nothing.
Otherwise a clean branch that is behind fast-forwards. Shoal refuses
to overwrite uncommitted changes or commits the target lacks. The
refusal names the paths and commits. Stash local edits before retrying.
For a divergent branch, use the suggested rebase command.

A detached workspace with commits since creation cannot refresh. If a
copy has its own changes, use `shoal start --copy` for a fresh copy.

### Refresh a copy

The source must still exist and be accessible. Shoal checkpoints the
copy, replaces its files and index from the source and moves HEAD and
the branch to match. **This discards the copy's own ignored files.**
Shoal records a new starting checkpoint and reruns setup and its hook
unless the copy skipped setup. Links, leases, holds, diff base and agent
session stay in place.

### When a refresh runs

Use a ready workspace with no Git operation or other agent or command
running there. An agent can refresh its own workspace. A coordinator must
first stop a running child agent. Spaces without a worktree have no worktree
to refresh.

Queue admission can also fast-forward a clean branch without independent
work before an agent starts.

## Diff

```sh
shoal diff                 # The current workspace, otherwise a picker
shoal diff s3              # Another workspace; --issue 42 for the issue's
shoal diff pr12            # A PR's diff as its forge serves it; pr for the linked one
shoal diff --thread s3/t4 # The edits agents made for a thread
```

`shoal diff` runs native `git diff`, so your pager and external diff apply. It
shows committed, staged and unstaged changes to tracked files. Untracked files
follow Git.

Shoal compares against the fork point of the workspace's
[base branch](workspaces.md#stacked-workspaces), or a newer merge base. A
workspace created at a commit uses the merge base with that commit.
A missing or unrelated base fails. You can diff workspaces you can read.
Use `--thread` for [edits on a thread](threads.md#agents-edits).

### A workspace on another machine

The remote machine's Git configuration controls the diff, including
external tools. Your Git settings control terminal color and paging.
External tools see a pipe.

### A PR

Use `shoal diff pr12`, `shoal diff r2/pr12`, a PR URL or `shoal diff pr`
for the linked PR. The forge supplies the patch without a local worktree.
Pipe it to preserve the bytes. Check the exit status before applying it.

## Conflicts

```sh
shoal conflicts            # Against the base workspace's branch, otherwise the default branch
shoal conflicts release    # Against another branch or commit
```

`shoal conflicts` reports the paths that a merge of the workspace's committed
HEAD into the target would leave conflicted. It touches no worktree, index or
ref, and checks no uncommitted changes. It needs Git 2.38 or newer.

A scoped caller checks the conflicts of any workspace it
[reads](../design/permissions.md#reaching-any-space).

The target defaults to the base workspace's branch, otherwise the local
default branch. Run `shoal repo sync` first to compare with the remote's latest
default branch.

The command exits 1 when it finds conflicts or files changed on both sides.
`--json` returns `target`, `target_commit`, `head`, `conflicts`, `files` and
`changed_on_both_sides`.

### Files changed on both sides

Some files hold a number each change picks for itself, such as a schema
migration or a protocol version. Two branches that pick the same number make
identical edits, which Git merges cleanly. A repository lists such files in
[`[conflicts] sensitive`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#conflicts).

`shoal conflicts` lists under "Changed on both sides" each such file that both
HEAD and the target changed since their merge base. It leaves the file out when
the target holds every commit by which HEAD changed it, as a rebase merge of
the branch leaves them, or when the target already has HEAD's changes, as
[removal](removal.md#branches) decides merges.
To fix one, update the branch from the target and pick a number past the
target's.

The [merge queue](issues.md#through-the-merge-queue) runs this check on each
PR of a batch, against the default branch with the PRs ahead of it, and
takes out a PR it finds such a file for.

### Conflicts between spaces

Enable `conflicts.between_spaces` for early warnings about unfinished
branches. Shoal compares local commits and, through a hub, other machines'
pushed tips. It skips stacked branches.

Both sides receive `merge_conflict` for conflicts or shared sensitive
files. The later workspace can wait for the other to merge or stack on
it and rebase. For another machine, rebase on its pushed branch. Shoal
leaves that choice to you.

## Branches on the forge

```sh
shoal branch ls                     # The forge's branches of the space's repository
shoal branch ls --unmerged          # Only those whose changes the default branch lacks
shoal branch ls --repo team/tool    # Another repository's
shoal branch delete fix-login old-api  # Delete branches on the forge
shoal branch delete spike --force   # One whose changes the default branch lacks
shoal branch delete --merged        # Review and delete unused merged branches
```

The `branch` commands act on the forge's branches, never on local ones. You act
with your login, and a scoped process as the agent account.

### List branches

`shoal branch ls` lists the branches of the space's repository, or of the one
`--repo` names as for `issue ls`. Each branch shows:

- its head commit and that commit's date, which GitHub gives only to a login,
- whether it is the default branch and whether the forge protects it,
- whether the default branch has its changes,
- the open PRs whose head it is,
- the workspace whose branch it is, and where that workspace's work stands.

A workspace's work is `done` once marked done. Otherwise it is `merged` once
the default branch has the changes of its local branch, which may hold commits
it has not pushed, and else `active`.

Whether the default branch has a branch's changes is the check cleanup makes,
which counts squash and rebase merges. Shoal makes it in the registered checkout
against the commits the daemon fetched. The answer is unknown for a commit the
checkout lacks and in a repository that is not registered. `--merged` and
`--unmerged` list only the branches the check answers so, and leave out the
unknown ones.

`--json` returns each branch's `name`, `head`, `committed_at`, `protected`,
`default`, `merged` (`null` when unknown), `open_prs`, and `space` with its
`id`, `number`, `name` and `state`.

### Delete branches

`shoal branch delete` acts in the current space's repository. Use `-s SPACE`
to select a space, or `-r REPO` (`--repo`) to name a registered repository. A
space without a repository can select any registered one.

`shoal branch delete --merged` selects branches whose changes the default
branch has, as [branch ls](#list-branches) checks. It skips branches with
unknown merge status, the default branch, protected branches and the head
or base of any open PR, including a PR from a fork. Until you remove a
workspace, Shoal keeps its branch, its upstream and all branches it pushes
to in this repository, even after you mark it done. This includes pushes
from a workspace in another registered repository. Give no branch names
or `--force` with `--merged`.

Shoal lists the selected branches and asks for confirmation. With `--yes`,
Shoal skips the question and still prints the list in text mode.
Agents, scripts without a terminal and `--json` need
`--yes`. If nothing qualifies, Shoal reports that, skips confirmation and
exits successfully. JSON output then contains an empty list. If the
selection or a selected branch's head changes during confirmation,
Shoal deletes nothing. Run the command again to review the new list.

When you name branches, Shoal checks all of them first and deletes none
if it refuses one. It refuses

- the default branch,
- a branch the forge protects,
- the head or base of an open PR, including a PR from a fork into the
  repository it was forked from,
- a branch whose changes the default branch lacks, or for which Shoal cannot
  tell, unless `--force`,
- for a scoped process, the branch of an active workspace outside its scope,
  whatever `--force` says.

Just before deleting, it checks that each branch still points to the commit it
was read at. It then deletes each one with a Git push over HTTPS, which the
forge refuses once the branch points elsewhere. A branch that a push moved
after the check stays, and so do the branches after it.

A scoped process deletes as its space's
[`push` permission](modes.md#mode-permissions) allows. `"propose"` makes one
approval request per branch, bound to the commit the branch points to, so a
branch that moved needs another request.

A workspace keeps its local branch. Its commits count as unpushed until it
pushes again. `--json` returns the deleted branches' `name` and `head`.
