# Issues and pull requests

[Find items](#search-issues-and-prs), [open or edit them](#issue-and-pr-actions),
[review a PR](#review-a-pr), [merge](#merge-a-pr) or [revert](#revert-a-pr).
Use [links and watches](links.md) to follow the result.

## Forges

Shoal uses the forge serving `origin`. It recognizes GitHub, GitLab and
Bitbucket Cloud by their public hosts and probes other hosts, including
Forgejo and Gitea. If detection fails, set the host's
[`type`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#forges)
and reload the configuration.

### Logins

Shoal signs each request in with one of the host's tokens, which
[`[machine.forges]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#forges)
sets. [Agent accounts](agents.md#forge-requests) says when a request uses the
agent account's `agent_token` and when your own `user_token`. A PR merge or
automatic merge that you run in a space uses your own login.

### Capabilities

Run `shoal forge capabilities` to check server support and alternatives.
GitLab merge requests use PR commands. GitLab reviewers use usernames,
Bitbucket reviewers use account IDs. Bitbucket supplies no conflict
reports.

### Rate limits and retries

A `forge_limited` alert means affected requests wait for the forge's
retry or reset time, up to an hour. Watches wait too. A search quota
can leave other requests available.

Shoal retries transient read failures up to three times. DNS, connection
or TLS failures pause requests for the whole host for 30 seconds,
doubling to five minutes. Errors name the next attempt. Watches report
a [failed lookup](links.md#failed-lookups).

## Where commands act

Use a number, selector or URL. Without one, item changes target the only
assigned issue or PR of that kind. Use `pr.` for the
[current PR](../design/cli.md#current-entities). Choose a space with
`--space` where supported. Opening a PR requires a workspace. Reverting
one requires a space.

### Outside a space

From a registered checkout, give the item explicitly. New issues there
have no space link. Outside a checkout, give a repository or URL or use
the terminal picker.

### Another repository

Use `--repo` in place of `--space`. Give a registered name or number,
`OWNER/NAME` on this host or a repository URL. An item URL selects its
own repository. Agents can read other repositories. To file an issue
there see [opening elsewhere](#open-an-issue-in-another-repository).

## Issue and PR actions

```sh
shoal issue open --title "Wire up the API" --blocker i12
shoal issue edit 14 --add-assignee kim --milestone v2
shoal issue edit 14 --add-blocker i12 --remove-blocker i9
shoal issue edit 14 --add-sub-issue i15
shoal pr open --label area/cli
shoal pr edit 12 --title "Fix login" --add-label bug --draft
shoal pr close 12
```

### Open a PR

Run `shoal pr open` on the workspace's recorded branch. Shoal checks
permissions, review and [required labels](#required-labels). If a new PR
is blocked, an existing open PR can still qualify.

Shoal pushes without force and sets the upstream unless the push needs
approval. It uses `branch.<name>.pushRemote`, then `remote.pushDefault`,
then `origin`, applying the remote's push mapping. Shoal links an existing
PR for that destination or opens or proposes one against `origin`.
A different push repository on the same host supplies the fork head.
Shoal cannot open a GitLab merge request from a fork.

Ctrl-C cancels until opening starts. A second Ctrl-C stops following.
A published branch stays on the remote even if opening fails. Retry
`shoal pr open` to use it. After a daemon restart, wait for the outcome
alert and check the PR for missing labels or other follow-up edits.

A new PR takes these defaults:

- Its title is `--title`, else the first assigned issue's title, else the last
  commit's subject.
- Its description is `--body` or `--body-file`, else a `Closes #<number>` line
  for each assigned issue.
- Its base is `--base`, else the base workspace's branch, else the default
  branch.
- It is a draft with `--draft` or
  [`[pr] draft = true`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs).
  `--no-draft` overrides that.

Draft state, repeated `--label`, repeated `--reviewer`, repeated `--assignee` and
`--milestone TITLE` apply only to a new PR.

### Open an issue

Use `shoal issue open --title TITLE`. Add `--body` or `--body-file`,
repeatable `--label` and `--assignee`, and `--milestone` as needed.
A space records the issue as opened. Add `--link` to assign it instead.
Repeat `--blocker` to add dependencies after creation. An approval
proposal keeps these blockers.

For both issues and PRs, check stderr or JSON `warnings` before retrying.
The item can already exist even if linking, assignment, attachments,
labels, blockers or another follow-up failed. Inspect it with `shoal view`
and repair missing fields with `edit`.

#### Open an issue in another repository

```sh
shoal issue open --repo team/review-bot --title "Missed finding"
```

Agents need `issue_other_repositories` and use the agent login. Local
conventions do not apply and `--link` is unavailable.

### Edit an issue or PR

`edit` takes these options, and applies them in this order:

- `--title`,
- `--body` or `--body-file`,
- repeated `--add-label` and `--remove-label`,
- for a PR, `--base`,
- for a PR, repeated `--add-reviewer` and `--remove-reviewer`,
- for a PR, `--draft` or `--no-draft`,
- repeated `--add-assignee` and `--remove-assignee`,
- `--milestone TITLE` or `--clear-milestone`,
- for an issue, repeated `--add-blocker` and `--remove-blocker`,
- for an issue, repeated `--add-sub-issue` and `--remove-sub-issue`.

A failed request stops the rest, with the forge's message.

`--add-reviewer` and `--remove-reviewer` take a team as `owner/team` on GitHub
and Forgejo.

Forgejo keeps a PR's draft state as the title's `WIP: ` prefix, and GitLab as
its `Draft: ` prefix.

#### Labels

Shoal replaces an item's labels as a set, by name. An added exclusive label
replaces the item's label of its scope.

An edit fails when the item then lacks a label it added, or still has a label
it removed. The error names those labels and the item's labels. It also names
each added label that the repository has no label for.

#### Assignees and milestones

Shoal replaces an item's assignees as a set, by login. A milestone is named by
its exact title, open or closed. On GitLab, a group's milestone counts too.

An edit fails when the item then does not show its assignees or milestone. The
error names them and what the item has. A GitHub user who cannot be assigned
fails this way, as does a second assignee on GitLab's free tier.

A Bitbucket issue takes one assignee, by account ID. A Bitbucket PR takes
neither assignees nor milestones.

#### Blockers of an issue

`--add-blocker ITEM` records that an issue or PR, by selector or URL, blocks the
issue. Shoal records it as a dependency on the forge. Where the forge records
none, it lists the item instead as a line of the "Blocked by" section at the
end of the issue's body: on GitLab without blocking links, in a repository
with dependencies turned off, for a PR on GitHub, or for an item on another
forge. A blocking item of the issue's repository gets a "Blocks" section that
names the issue. An issue cannot block itself.

```markdown
<!-- shoal:blocked-by -->
**Blocked by**, as Shoal records it. Deleting a line lifts its blocker.

- https://github.com/acme/app/pull/5
<!-- /shoal:blocked-by -->
```

`--remove-blocker ITEM` removes the item's dependency and its line, whoever
wrote them. Deleting the line by hand removes it too, within a
[blocker check](progress.md#when-a-blocker-clears). Shoal removes the section
once it is empty, and leaves the rest of the body as it was, byte for byte.
It edits an issue or PR at most once a minute, as the agent account, and
always writes the latest sections in the end. A failed edit is tried again a
minute later.

Use [space blockers](progress.md#blockers) to hold just one space.
Issue blockers stay on the issue and can hold implementing agents at
launch and while running.

#### Sub-issues of an issue

`--add-sub-issue ISSUE` records an issue, by selector or URL, as a sub-issue
of the issue, and `--remove-sub-issue ISSUE` stops recording it. On GitHub,
Shoal records it as a native sub-issue. Elsewhere it lists the sub-issue as a
line of the `## Sub-issues` section of the issue's body, which it adds at the
end of a body without one, and removes each line that names it:

```markdown
## Sub-issues

- #15
- https://gitlab.com/group/lib/-/issues/3
```

Adding a sub-issue the forge records already, or removing one it does not
record, changes nothing. The issue hierarchy is the forge's, which
[`//` and `..`](../design/cli.md#chains-and-hierarchies) follow. Each body edit
counts as the acting space's own edit. `--json` adds `sub_issues`, with the
`issue` and the `sub_issues` the forge records after the change.

### Close and reopen

`close` closes an issue or PR, and `reopen` reopens it. On Bitbucket, closing a
PR declines it.

### Reviewers

`shoal pr reviewers` lists the users and teams that a PR can ask for a review,
except its author. It names each by the `name` that `--add-reviewer` takes,
with the forge's `display_name`, and says whether it is a `team`.

- Users are GitHub's assignable users, Forgejo's review candidates, GitLab's
  project members and the members of a Bitbucket workspace.
- Teams are those with access to an organization's repository, on GitHub and
  Forgejo.

### Attach files

`open`, `edit`, `send` and comment amendments take repeated `--attach FILE`
or `--attach 'FILE#ALT TEXT'`. Use nonempty files up to 10 MiB for images
or 100 MiB otherwise. The forge can impose tighter limits.

Reference a file in Markdown relative to the body file or working directory.
Shoal replaces the reference with the upload and appends unreferenced
files. GitHub requires repository write access. Forgejo and Gitea attach
after posting. Check the existing post if an upload fails.

### Comments and review threads

```sh
shoal send pr12 "Rebased on main"
shoal send pr12 --body-file notes.md --attach shot.png
shoal amend pr12/post3 --body-file fixed.md
shoal send pr12/post5 --body-file why.md
shoal resolve pr12/post5
shoal react pr12/post3 +1
```

Find post numbers with `shoal view`. Edit post 1 with `issue edit` or
`pr edit`. Amend only comments your login wrote. Sending to a review
comment replies in its thread and accepts no files. Resolve the thread
by post number. An unanswered thread requires confirmation or `--yes`.
Use `--undo` to reopen it.

Use `shoal forge reactions` for names and `react --remove` to withdraw
one. Omit the post number to react to the item. Bitbucket has no reactions.

### Update a PR's branch

`pr update` brings an open PR's branch up to date with its base, on the forge:

- `--method merge`, the default, merges the base in.
- `--method rebase` rebases the branch onto the base.

Workspace processes may update. They then pull the branch before they push
again.

GitHub refuses the update when the head moved since Shoal read it. GitLab only
rebases, and rebases after it answers. Bitbucket cannot update a branch.

## Merge a PR

```sh
shoal merge 12 -X rebase --delete-branch  # merge PR 12 on the forge
shoal merge pr --auto               # merge the linked PR once checks pass; --cancel-auto withdraws it
```

`shoal merge` merges a PR on the forge.
[Merge into the default branch](branches.md#merge-into-the-default-branch) says
which PR it picks, and how it merges a workspace without one.

### Method

The method is the first of these:

- `-X`/`--method merge|rebase|squash`,
- [`[merge] method`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#merges)
  of the repository it acts in, or of the global config for another repository,
- the repository's default.

The repository's default is:

- on Forgejo and Gitea, the default merge style,
- on GitLab, the merge method and squash setting,
- on Bitbucket, the default strategy,
- on GitHub, which has none, the first of merge, squash and rebase that the
  repository allows.

On Bitbucket, `rebase` rebases the branch and fast-forwards.

`--message` gives a squash merge its commit message. Its first line is the
subject, where the forge takes the subject apart. `--message` is refused for a
merge by another method, and for a default method the forge does not tell.

`--delete-branch` deletes the PR's branch on the forge when the branch is in the
repository. It never deletes a local branch.
[`shoal branch delete`](branches.md#branches-on-the-forge) deletes a PR's branch
on the forge once the PR has merged or closed.

### Automatic merge

`--auto` has the forge merge the PR by that method once its required checks and
approvals pass. It merges at once when they already pass. It uses:

- GitHub's auto-merge,
- GitLab's merge when the pipeline succeeds,
- Forgejo's merge when checks succeed.

Bitbucket cannot merge later. On GitHub, the repository's settings decide
whether an automatic merge deletes the branch, and `--auto` refuses
`--delete-branch`.

`--cancel-auto` withdraws the automatic merge.

### The head commit

A merge and an automatic merge name the head commit Shoal read for them. The
forge refuses one whose head moved since. Bitbucket takes no head commit.

Only GitLab keeps an automatic merge bound to that head until it merges. It
drops the merge when the branch moves. The other forges merge the head the PR
has once checks pass. `shoal forge capabilities` says which applies.

### Files changed on both sides

If a linked workspace's last check found
[sensitive files](branches.md#files-changed-on-both-sides) at this head
and base branch, merge and `--auto` ask for confirmation. Use `--yes`
without a terminal. A changed warning invalidates confirmation. **No
prompt can also mean no matching check was recorded.**

### An agent's merge

A scoped process merges, or sets or withdraws an automatic merge, as the agent
account. Its space's [`merge` permission](modes.md#mode-permissions) decides
whether it may. A request binds:

- the PR at its head commit, which the merge names to the forge,
- the method, from `-X` or `[merge] method`,
- a squash's message.

With `"propose"`, a later commit, another method or another message needs
another approval.

### Through the merge queue

With [the queue enabled](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#the-merge-queue),
`shoal merge` and `--auto` label the PR and print `PR queued`.
A machine with your login drives the queue: it tests batches of queued
PRs on the default branch and lands those that pass. In a network, one
such machine drives it, and another takes over when it leaves a step
undone for five minutes. A PR's status
line says `queued`, then `in batch` while a batch holds it. A PR that
leaves the queue unmerged, for instance because its head moved or its
batch failed, loses its label and gets a comment that says why. So does
a PR that changed a
[sensitive file](branches.md#files-changed-on-both-sides) that the default
branch, with the PRs ahead of it in the batch, changed too. Use
`--cancel-auto` to remove the label even if the PR no longer qualifies.

A cancelled check on a PR's head counts as unfinished: the PR keeps its label
and joins a batch once the check is rerun and passes. A cancelled check on a
batch counts against the batch as a failed one does, and the comment on a PR
that leaves for it says that the check was cancelled. Rerun every cancelled
check of that batch before you add the label again: while the default branch
stands still, the queue tests the same commit, whose checks still read as
cancelled.

Only open, non-draft PRs targeting the default branch qualify. Shoal
reports missing forge capabilities. Settings come from the default
branch's last fetched `.shoal.toml`. Omit `--message`, `--delete-branch`
and any `-X` that differs from the committed merge method.

The sensitive-file warning and agent approval still apply. Shoal uses
your login for the label. A label you added at the current head keeps
its place. Otherwise Shoal reapplies it at the back of the queue.
If the approved head moves during labelling, Shoal removes the label
and reports the failure.

## Revert a PR

```sh
shoal pr revert 42                  # open a PR that reverts merged PR 42
```

`shoal pr revert` opens a PR that undoes a merged PR, into the merged PR's base
branch. It refuses a PR that has not merged.

It takes `pr open`'s options, except `--base`. The new PR's defaults are:

- title: `Revert "<title>"`,
- description: `Reverts #<number>`,
- labels: the reverted PR's.

`--json` returns what `pr open` returns, with the new `workspace` when Shoal
made one. [Merges and reverts](approvals.md#merges-and-reverts) says when a
scoped process may revert.

The daemon runs the revert as one operation, which the command follows. Ctrl-C
cancels it until its PR starts to open, and a second Ctrl-C stops following. A
revert the daemon's restart cut off goes on once it is back, and the space
that started it, or else its coordinator, hears how it ended.

GitHub can open a revert PR directly. If the result is uncertain, check
the forge before repeating the request.

Elsewhere Shoal creates a child workspace from the remote base and runs
setup. It must identify the exact merged changes and find tracked files
clean. It pushes a single revert commit, opens a PR and marks the child
done for cleanup after merge.

Failure before committing removes the workspace, including on conflict.
Cancellation before opening also removes it. If PR opening fails, the
workspace keeps the commit. Run the `shoal pr open --workspace` command
in the error.

## Review a PR

```sh
shoal pr review 42 --comment --body-file review.md --line src/a.rs:7 'Why?'
shoal pr review 42 --request-changes --body-file why.md --comments-file lines.json
```

`shoal pr review` submits one review with exactly one of `--comment`,
`--approve` or `--request-changes`. Its body comes from `--body` or
`--body-file`. Requesting changes needs a body. Any other review needs a body,
a line comment or both.

### Line comments

Each line comment is on a single line of the PR's diff:

- `--line PATH:LINE BODY`, repeated, comments on a line of the PR's version of
  a file.
- `--old-line PATH:LINE BODY` comments on a removed line, numbered in the
  base's version.
- `--comments-file` adds the comments of a JSON array, with `-` for standard
  input.

Each object of the array has `path`, `line`, `body` and an optional `side`:
`new`, the default, or `old`. Other fields and values are refused:

```json
[{"path": "src/a.rs", "line": 42, "body": "Why?"},
 {"path": "src/b.rs", "line": 7, "side": "old", "body": "Keep this"}]
```

Shoal reads the PR's diff at its head commit. Before it sends anything, it
refuses the whole review when a comment is on a file the diff does not change,
or on a line none of its hunks shows. The error lists each such comment. Shoal
posts the review of that commit.

### Who reviews

Scoped processes comment as the agent account. Their watches do not report back
a review they posted.

You approve and request changes with your own login. A scoped process does so
as its [`pr_review` permission](modes.md#permitted-actions) allows, with the
host's
[`review_token`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#forges).
It has no other login to fall back on. Before it sends any request, Shoal
refuses the verdict, naming `review_token`, in these cases:

- the host has no `review_token`,
- the `review_token`'s account opened the PR.

Shoal posts a verdict of the head commit it read, which an approval also binds.
A forge that refuses a verdict, such as on your own PR, fails with its message.
A space's log records each review it posted, by its verdict.

GitLab publishes drafts together. Finish any pending drafts before
submitting. On a partial failure, inspect the PR before retrying to avoid
duplicate comments.

## Search issues and PRs

```sh
shoal issue ls --label bug flaky  # search by text; --state, --author and --limit too
shoal pr ls --state all --author dev
shoal issue ls --repo team/review-bot missed  # search another repository
```

Search titles and descriptions with words after `ls`. The default
`--match both` gives keyword matches first, then additional GitHub
meaning matches if available. Use `keyword` for words only or `meaning`
to require GitHub's semantic search.

These options filter the list:

- `--label`, repeated, keeps items with every label.
- `--author` keeps the items a login opened. On Bitbucket it matches a
  nickname.
- `--state open|closed|all` defaults to `open`. A merged PR counts as closed.
- `--limit` caps the list at 1 to 1000 items, 30 by default.

Each line shows an item's number, its state, its title, its labels and each
assignee after an `@`. The state of an open draft PR is `draft`. `--json` lists
the items with the fields every other item command reports.

## Repository conventions

```sh
shoal label ls                        # the labels the repository's items can take
shoal label ls --repo team/review-bot # another repository's
shoal label create area/quay          # a new label, color ededed
shoal label create type/bug --color d73a4a --description "Something is broken" --exclusive
shoal label edit type/bug --name type/defect --no-exclusive
shoal label edit area/quay --description ""
shoal label rm area/quay              # show its open issues and PRs, then ask
shoal label rm area/quay --yes        # without a terminal
```

### Labels

`shoal label ls` separates repository labels from inherited ones. Reading
organization labels on Forgejo needs `read:organization`. Bitbucket has
no labels. Only repository labels can be edited or deleted.

### Create and edit labels

`shoal label create NAME` creates a label in the repository. Without options it
gets the color `ededed`, no description and no exclusivity. `--color` takes six
hexadecimal digits, with or without a leading `#`.

`shoal label edit NAME` changes the repository's own label named `NAME`, as
the forge matches names. It needs at least one of `--name`, `--color`,
`--description`, `--exclusive` and `--no-exclusive`, and keeps what they leave
out. `--name` renames the label in place, so the items that carry it keep it.
Config and filters that name the old name, such as `required_labels`, keep
it until you change them. `--description ""` clears the description.

`--exclusive` and `--no-exclusive` set whether the label allows no other of
its scope on an item. Forgejo and Gitea store the setting from the Gitea 1.19
API on. GitLab derives it from a `key::value` name, so it takes the flag that
matches the name and refuses the other. GitHub has no exclusive labels.
Without either flag, a new label is exclusive only where GitLab's naming makes
it so, and an edited one keeps its setting.

Both commands refuse a name another label holds, the repository's own or an
inherited one, and leave inherited labels as they are. An edit fails when the
label changed after Shoal read it. Bitbucket has no labels, so both refuse
there.

An agent's `labels` permission defaults to
[proposing changes](approvals.md#propose-a-label-change). Applying an
existing label to an item is a separate operation.

### Delete labels

**Deletion removes the label from closed items too.** Check the preview
for open issues and PRs, including drafts. Use `--yes` for direct deletion
without a terminal or with `--json`. It cannot grant permission. A proposal
records the plan for approval.

If the label or counts changed, review a fresh plan. Shoal refuses
ambiguous or inherited labels and incomplete counts.

### Required labels

`pr open` and `issue open` refuse a new item that lacks a label
[`[pr] required_labels`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs)
or
[`[issue] required_labels`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#issues)
asks for. They refuse it before they create it. The error lists the
repository's labels that would satisfy each missing entry.

### Warnings

Once the item exists, `pr open`, `issue open` and `ready` warn about these,
without failing:

- an item that lacks a required label,
- an item without labels, in a repository that has some.

`pr open` and `issue open` also warn when a description they sent lacks a
heading of the forge's description template in the worktree. The templates are:

- for PRs, `pull_request_template.md` in `.forgejo`, `.gitea`, `.github`, the
  root or `docs`, or GitLab's `.gitlab/merge_request_templates/Default.md`,
- for issues, the Markdown files of the first `ISSUE_TEMPLATE` directory in
  those places, or `issue_template.md` there, or GitLab's
  `.gitlab/issue_templates`.

An issue description passes when it has every heading of any one template.
Headings match without regard to case. Shoal skips front matter, and a template
without headings asks for nothing.

A warning names the `edit` command that fixes it. Shoal leaves out a warning
whose lookup fails.

## Forge API requests

```sh
shoal forge api 'repos/{owner}/{repo}/branches'   # GET a path of the forge's API
shoal forge api 'repos/{owner}/{repo}' -X PATCH --input body.json
shoal forge api 'repos/{owner}/{repo}/labels' --repo team/review-bot  # another repository
```

`shoal forge api PATH` sends a request to a path under the forge's API root,
such as `/api/v1` on Forgejo, and prints the JSON response. `--json` prints it
on one line.

`{owner}` and `{repo}` fill in the repository. On GitLab, `{owner}` is the
encoded group path, so `projects/{owner}%2F{repo}` names a nested project. A
path that names another host, or has a `.` or `..` segment, is refused.

The request is a GET. With `--input`, it is a POST whose JSON body comes from a
file, or from standard input with `-`. `-X` names another method.

The request uses the logins, the rate limits and the 64 MiB response bound of
other forge requests. On Forgejo, a GET whose query sets `limit` without `page`
reads the first page.

Processes inside a workspace and a chat's agent send the request as the
[agent account](agents.md#agent-accounts). They send only GET, unless their
space's `api_writes` [permission](modes.md#mode-permissions) lets them send
other methods to their space's repository:

- `"direct"` sends them.
- `"propose"` makes each an approval request, bound to its method, path and
  body.

To another repository, they send only GET. Anyone else sends any request with
your own logins.

## Forge downloads

```sh
shoal forge download https://github.com/user-attachments/assets/1a2b --output shot.png
shoal forge download "$url" -o - > shot.png
```

`shoal forge download URL` saves an image or attached file from the forge, such
as one in a PR's description. It uses the forge of the repository
`shoal forge api` would use, or of the one `--repo` names. It signs in with the
same logins, under the same rate limits, so files of a private repository load.
Without a [token](#logins), it goes anonymously.

It refuses a URL on any other host before it sends anything. On GitHub, Forgejo
and Gitea, redirects to the storage that serves the file get no login.

`--output` names the file to write, or `-` for standard output. `--json`
returns the written `path`, its size in `bytes` and the `content_type` the forge
sent.

A response that is a web page, such as a sign-in page the login cannot pass,
fails instead of being saved. So does a file over 100 MiB.

On GitLab, Shoal reads a file uploaded to a project or group from the API route
for the same upload, which GitLab 17.4 added. It takes these URLs, and refuses
other GitLab URLs:

- `/-/project/<id>/uploads/<secret>/<file>`,
- `/<project path>/uploads/…`,
- `/-/group/<id>/uploads/…`,
- `/groups/<group path>/-/uploads/…`.

Bitbucket has no downloads. The `downloads` capability says whether a forge has
them.
