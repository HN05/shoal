# Git

Use `shoal-git` for production Git access. Callers ask for an operation
such as creating a worktree or testing ancestry. Keep the choice of Git
command or in-process read inside the crate.

## Running Git

Core strips inherited variables that could select the wrong repository
and locates Git's system config for child processes. The push gate needs
the real remote, so its own commands bypass the push rewrites.

Shoal's own Git commands run with `--no-optional-locks`. A background status
check therefore never holds the index lock that the user's or an agent's Git
needs.

A Git command still running after ten minutes is stopped, so a hung volume
fails the request that waits on it. Clones have no limit, since their time
grows with the repository.

The daemon's ref updates disable hooks, credential prompts and SSH askpass,
since nobody can answer a prompt there. They keep the user's SSH transport
config. Interactive Git commands keep Git's usual prompts.

Ancestry and exact-ref checks tell a negative answer from a failed command,
since reading a failure as "no" could cost work. A failed check stops what
depends on it, as [Deleting the worktree](../reference/removal.md#deleting-the-worktree)
says.

### The repository's Git gate

Creation, default-branch sync, setup, repository removal and recovery share
one Git gate per repository. Each changes the repository's worktrees or refs,
and the gate keeps those changes from overlapping.

### Pruning loose objects

[Checkpoint expiry](cleanup.md#expiry) runs `git prune --dry-run` to find
old unreachable loose objects. Only the repository path gate stays held
during this scan. Moves and removals take it before the fetch and Git gates.
Checkpoints, ref updates and fetches can finish without restarting the scan.

A snapshot can write objects before publishing its ref. A new ref can also
reach an old object after Git has walked the refs. Before deleting anything,
cleanup queues for the fetch, Git and checkpoints gates in that order.
It checks the expiry setting again and uses `git rev-list` to protect
objects reachable from current refs, reflogs and indexes.

To avoid walking shared history twice, Shoal passes up to 1024 commit tips
as extra roots to the scan and excludes those exact histories from the final
walk. The limit bounds Git's argument list. In shallow repositories the
history behind a tip can grow, so the final walk excludes nothing.

Shoal deletes only loose object files Git listed by full object ID and type.
It skips files refreshed since the scan started. The final walk and file
deletions hold the gates, so a large change during the scan or a large
number of candidates can still delay writers. External Git commands do
not take Shoal's gates.

[The pruning spec](../../crates/shoal-spaces/specs/pruning.qnt) models
writers publishing objects during the scan, path changes and cancellation.
Once cleanup dispatches deletion, the blocking task keeps all four gates
until deletion ends even if the caller stops waiting.

## Reads in process

Starting Git for every HEAD, path or remote would dominate background
work. For these frequent reads, open the repository afresh with `gix` on
the blocking pool. A cached handle could outlive a move or replacement.
Use the same system and user config as Git.

Fall back to Git for partial clones, reftables, unsupported extensions,
conditional includes with different semantics and environment overrides.
Keep writes, network access, status, file lists, diffs and complex
revisions in Git. Always use Git for checks that authorize cleanup.
A small disagreement about ignored files or reachability can lose work.

## Worktrees

Use plain `git worktree add` and `git worktree remove` with hooks disabled.
Shoal already chooses the branch and path, runs setup and decides whether
to delete the branch. Worktrunk ran about fifteen Git commands per creation
for policies Shoal mostly overrode.

### Ownership

A marker in the worktree's Git admin directory names the workspace and proves
that Shoal owns the worktree. Shoal writes it on creation, adoption and
verified repair.

Git keeps the admin directory across moves and makes a new one when the
worktree is created again. Device renumbering, restores and copies thus keep
ownership, and a replaced worktree loses it. A byte-for-byte copy of the admin
directory therefore counts as the same worktree.

The marker is the only proof of a worktree whose creation finished. An
unmarked admin directory needs an explicit reclaim, and Shoal never adopts a
moved or replaced directory silently. [Repair](../reference/daemon.md#repair)
says what the user does then.

### Removal

Before `git worktree remove`, Shoal marks the worktree's admin directory. No
decision then reads Shoal's own deletions as unsaved work.

A removal stopped partway checks out the `.git` link and the tracked files it
deleted again. When it cannot, it fails the workspace with a `removal stopped`
error. Startup or the next removal restores the files once the admin directory
proves the worktree is the workspace's.

A workspace that was readied or failed in another way since has lost that
error. Shoal then drops the mark, and the deletions count as the workspace's
own changes.

`git branch -D` deletes the branch only when the removal decides so, as
[Branches](../reference/removal.md#branches) says.

### Branch changes

Record the intended creation or rename before touching Git. On recovery,
inspect the actual branch to settle the change. Block reuse while ownership
is uncertain. A manual switch raises `branch_changed` without transferring
ownership.

Git renames branch settings but leaves remote push refspecs behind. Add
the new mapping first, then remove the old one. Recovery keeps the mapping
for the surviving name. Only edit refspecs in the repository itself.

Creating a fresh branch from a fork PR makes that PR related. Its merge
can no longer finish this work. With `branch create --head`, the PR stays
assigned. Configure the fork remote, upstream and push destination before
creating the branch so even an interrupted creation pushes to the right
place.

## Pushes

Shoal selects the first configured remote from `branch.<name>.pushRemote`
and `remote.pushDefault`. It defaults to `origin`. Shoal uses the name
that remote's push refspecs map the branch to, otherwise the branch's own
name.
`pr open`'s push, an approved push and the PR that `pr open` finds or opens
all follow that branch.

Shoal reads every remote's push refspecs. When several refspecs map a
branch to different branches, Shoal uses the first mapping for a push or
PR. The push gate passes an agent's plain `git push` as Git sends it.
[`branch delete --merged`](../reference/branches.md#delete-branches) keeps
every mapped destination. A matching refspec (`:` or `+:`) also keeps
the branch under its own name. Without a push override, Shoal checks the
remote plain `git push` would use if that differs from `origin`. Git uses
`branch.<name>.remote` when configured. Otherwise Git uses the only
remote in a repository with one remote and `origin` elsewhere.
With `push.default=upstream` and no push refspecs, Git publishes to the
upstream branch name. Merged deletion keeps that name at the remote's
push URLs even when the fetch URL points to another repository.

Shoal reads no upstream to decide where a push goes. An upstream set by hand
to another branch, such as the default branch, would otherwise send a
workspace's commits there.

## The default branch

Shoal finds the default branch from the remote's HEAD, or from the checkout's
current branch without remotes, as
[Base branch](../reference/workspaces.md#base-branch) says. It never guesses
`main`.

A new branch starts from the local default branch as the last sync left it.
Creation thus waits on the remote only to learn a remote HEAD it has not
cached. A `--base` that names a configured remote's branch fetches it first,
and a failed fetch refuses the creation.

### Sync

Fetch under a separate gate so workspace creation can use the last local
tip during a slow fetch. Take the Git gate for the fast-forward, including
the update of a clean checkout. A read of the default branch never starts
a sync. See [sync limits](../reference/repo.md#default-branch-sync).

Git writes a fast-forward's files and index before the branch, so a failed
branch write leaves the whole update staged. A sync finishes it when the
index and files equal a commit between the branch and its fetched upstream,
and `ORIG_HEAD` names the branch's tip. Moving the branch there loses
nothing, since that commit is already published, and touches no file.

A `git reset --soft` to an older commit stages the same content, but on
purpose. `ORIG_HEAD` tells them apart: a merge sets it to the tip it starts
from, a reset to the commit it leaves. The reflog cannot, since Git writes it
after the index and leaves no entry when the branch's lock fails.

Prune stale tracking refs on full fetches. Otherwise cleanup could mistake
local commits for published ones. Refresh fetches into a private ref
because concurrent fetches overwrite `FETCH_HEAD`.

Apply [profiles](../reference/repo.md#git-profiles) to the worktree before
setup so its Git commands inherit the settings without changing siblings.

## Diffs

`shoal diff` compares with the fork point of the workspace's recorded base, so
commits the base gains later never show as work. It runs native `git diff`, so
the user's diff settings apply. [Diff](../reference/branches.md#diff) says how
it finds the fork point.

## Conflicts

`shoal conflicts` asks `git merge-tree` whether committed HEAD merges cleanly
into a target. It writes only objects, so it changes no worktree, index or ref.

### Trial merges

The conflict checks and the [merged check](cleanup.md#merged-branches) run
trial merges in the background. A trial merge changes no workspace's files
and runs no code the repository configures.

A trial merge reads attributes from the target commit, as a merge in the
target's checkout does, rather than from a worktree. Built-in attributes such
as `merge=union` and `-merge` therefore decide its result.

Git writes an external merge driver's inputs into the directory it runs in.
In a worktree, a `shoal merge` would refuse them as untracked files, so a
trial merge runs in the repository's common directory. There each
`merge.<driver>.driver` the config names gives way to `git merge-file`, Git's
own text merge, so a slow driver cannot hold up the check. A file whose driver
would resolve a conflict that a text merge cannot is reported as conflicted.
The forge reports it the same way, since forges run no merge drivers. Merges
that Shoal performs, such as `shoal merge`, run the drivers.

### Remembered answers

Background passes ask the same questions about the same commits. Trial merge
conflicts, the merged check and the patch IDs of a series are therefore
remembered in memory by the two commits and a fingerprint of the Git config
and attributes files that decide them. Each reads attributes from a commit,
so a worktree's uncommitted `.gitattributes` changes no answer. The
fingerprint leaves out Git's system-wide attributes file, so a change to that
file applies after the daemon restarts.

### Files changed on both sides

Git merges two branches that pick the same migration or protocol version
cleanly, since their edits agree. A repository therefore lists the files that
hold such numbers as `[conflicts] sensitive` paths and globs, and `conflicts`
reports each one that both sides changed, as
[Files changed on both sides](../reference/branches.md#files-changed-on-both-sides)
says. Identical content proves nothing, since two branches that pick the
same number make the same edit. The check leaves a file out when the target
holds every commit by which HEAD changed it, under the new IDs a rebase merge
gives them: HEAD's numbers are then already the target's. A commit keeps its
author, author date and subject through a rebase, and the lines it changes
unless the rebase resolved a conflict there. The check matches a commit's
change to the file by all of those.

The [merge queue](links.md#the-driver) runs the same check when it builds a
batch, with the `[conflicts] sensitive` list committed at the batch's base.
Each PR is checked against the candidate before it: the default branch's
head with the PRs ahead of it in the batch replayed. A PR that changed such
a file on both sides is left out, so two queued PRs that pick one number
cannot both land. The forge's merge button needs no such check in a queue
repository, since it merges only a PR that is current with the default
branch, whose numbers already follow the default branch's.

### Conflicts between spaces

The optional pair check compares unfinished local branches and the pushed
tips of other machines' workspaces known through the hub. Skip pairs
already stacked by history or recorded bases, including indirect bases.

Filter pairs by paths changed since their merge base before paying for a
trial merge. Account for file/directory collisions and directory renames.
With multiple merge bases, always try the merge. Cache results by heads,
reporting branch and sensitive patterns. Keep remote results across a hub
outage to avoid duplicate alerts.

The later workspace yields, breaking ties by ID. Both agents hear about
the collision. Only the agents decide how to change their branches.

## Merges

[Merge selection](../reference/branches.md#merge-into-the-default-branch)
determines whether the forge or the workspace's machine performs the merge.
A local override for an open PR would bypass its review. Closing the PR
makes that choice explicit. Bind approval to the head being merged.
A later push changes the decision.

### Local merges

For a regular merge, fast-forward when possible and otherwise create a
merge commit. A squash builds one commit from the merged tree. A rebase
replays commits in a separate worktree. Advance the default branch and
its checkout only after success. Leave the workspace branch intact.

Run on the workspace's machine under its Git gate so the same machine
checks the refs, applies local settings and updates the checkout.

### Merge queue candidates

The [queue design](links.md#the-merge-queue) requires any machine to
reproduce a candidate by ID. Replay PRs in order, skipping a conflicting
PR as a unit. Build objects in isolation from local config, replace refs,
signing and the current checkout. Rebased commits retain original metadata
except signatures. A squash takes identity and dates from the PR head.
Building a candidate changes no refs.

Read the default branch, the queue branch, the batch record and the PRs'
heads in one fetch so that they agree. Fetch each as a pattern that may
match nothing, so a ref the remote lacks leaves the others intact, and
remove the temporary refs once read. A batch record is a commit on the
candidate's tip with an empty tree. Its fixed author, committer and date
make the same record the same commit on every machine.

### Recorded merges

Persist scope and options before starting a worker. Under the Git gate,
record both tips and the push destination before merging. Push the resulting
commit separately, without force. Block unmerge from the moment a push is
planned because publication runs outside the gate.

After failure, worker loss or restart, check what actually landed before
repeating either step. The default branch may already contain the merge
and the remote may already contain the push. Cancellation stops the process
group and rolls back incomplete work where safe. Once the default branch
contains the merge, finish publication. See the
[merge model](../../crates/shoal-spaces/specs/merges.qnt).

### Unmerge

Keep evidence of unpublished merges by branch so it survives workspace
restoration. Identify a squash by its tree and a rebase by its replayed
chain. Once published, a merge needs a
[revert](../reference/branches.md#when-unmerge-refuses).

Record the merge, its previous base and the current default tip under the
Git gate. Replay any later commits in a separate worktree and persist the
target before moving the ref. Recovery has three cases.

- At the planned tip, the move can still run or be cancelled.
- At the target, finish updating replayed merge records and restore a
  missing workspace branch, even after cancellation.
- At any other tip, stop. Someone else changed the branch.

The [unmerge model](../../crates/shoal-spaces/specs/unmerges.qnt) checks
that recovery moves the default branch at most once.
