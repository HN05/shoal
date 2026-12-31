# Forges

The daemon decides who may act and selects the account. `shoal-forge`
translates the operation into requests. Keeping both on the daemon lets
clients use private repositories without holding logins and lets watches
and interactive reads share rate limits.

## One model across forges

Call a `ForgeRepo` operation. Keep every difference between backends
behind traits in the forge crates. Callers must never branch on forge kind.

For example, a review names lines in a diff. The backend knows how to
address those lines and publish the review. If another forge needs an
extra lookup, add it there. If it cannot perform the operation, expose a
capability and return a typed refusal before making changes.

Use a trait default for common behavior. Where several backends speak
one API, put the shared implementation on a family trait. Similar paths
on unrelated APIs can evolve independently. Keep those implementations
separate. Declare capabilities in `shoal-forge-types` and check server
versions in the backend so `shoal forge capabilities` and execution agree.

## Hosts and item identity

Parse an item URL without I/O. The same text must identify the same item
in a CLI argument, a protocol message and a stored watch. Store the
canonical URL. A route can suggest a backend, but several forges share
issue paths.

Resolve the host when making a request. A global
[host type](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#forges)
pins the answer. Otherwise use known hosts or probe metadata endpoints
with that host's login. Cache discoveries across restarts. Recheck on
startup and reload, keeping the last answer while offline and alerting
on changes.

## Accounts

Use the caller's scope even in a registered checkout. A space without a
worktree there acts as an agent. An unscoped user acts with their own login.
Without an agent token, agents can read with the user's login. Writes need an
explicit token or explicit reuse of the user's token.

A scoped merge uses the agent account except when
[queueing a PR](links.md#queueing-a-pr), which uses the user's login
for the queue label. A scoped review verdict uses
a separate review login because the PR author cannot approve their own
work. [Issue assignment](links.md#assignees-on-the-forge) can also need
the user's login to change the user's own assignment.

For agents' HTTPS Git, scope the credential helper to the host and clear
inherited helpers there. Derive fork push URLs from the PR host and
source project. Check that the PR permits maintainer edits. The forge
still decides whether the account can push.

## Other repositories

Read access follows the caller across repositories. A scoped write to a
different repository needs its own authority. For example,
`issue_other_repositories` permits filing an issue there. Record the
destination in any proposal. Local label rules and assignment cleanup
cannot govern that issue.

Keep raw API paths under the selected API root. An arbitrary non-GET
request could merge a PR or bypass label checks. Restrict scoped writes
to the caller's repository under `api_writes` and bind approval to the
method, path and body. Downloads start on the forge host. Never forward
credentials to a redirect's storage host.

## Reads

Use the daemon's shared HTTP client. Respect startup proxy settings and
fail on invalid settings. Home resolvers such as Pi-hole can serve
zero-TTL records and rate-limit clients. A lookup per request can lock
out the daemon. Share concurrent lookups, cache answers for five minutes
regardless of TTL and keep the last good answer for up to an hour if a
refresh fails.

Back off across all accounts on network failures. Only one request probes a recovering host.
This bounds traffic even when many watches retry together.

### Repeated reads

Cache conditional responses in memory by account and URL. Keep each body
compressed and parse it only once the forge confirms it, since a list's
parsed JSON takes more than ten times the memory.

Respect the scope of a rate limit so a search quota cannot stall every
watch. Retry transient read failures. A rate limit needs its own wait, and
an ambiguous write may already have succeeded.

Pagination belongs to the backend. For example, Forgejo filters code
comments after splitting a timeline into pages. Stopping at the first
short page could silently skip activity.

### Sub-issues

GitHub stores the relationship. Other backends edit the
[parent's list](../reference/issues.md#sub-issues-of-an-issue).
A reference alone cannot prove parenthood. Verify the section in each
candidate parent. Bitbucket's search can only find local parents.

### A PR's diff

Preserve raw bytes. Reconstructing a patch from a file list can silently
omit a large file. Where only a list is available, refuse an incomplete
diff.

### Commit statuses

Key a status by commit and context so a later result replaces pending
work. [Polls](links.md#reads) keep reading checks on a merged PR's head
because checks can finish after merge.

## Changes

Validate everything the backend can check before the first write. Once
a write succeeds, report any partial result so the caller can recover.

- Recheck a label's identity and fields against the approved plan.
  Refuse ambiguous names and inherited labels. A change to a group
  label would affect other repositories. Fail a deletion preview if the
  forge cannot count affected open items.
- Check comment authorship and read current reactions before changing
  them. Forgejo attaches files after posting. Retry an upload only if
  unsent or answered with 503. Report a posted comment even if its
  attachments failed.
- Serialize reviews per PR because different logins can name one account.
  Check all line comments against the diff. GitLab publishes pending
  drafts together, so refuse if other drafts would be included.
- Bind a merge to the approved or observed head where supported. Checking
  it when scheduling an automatic merge gives a weaker guarantee than
  checking at execution. See [merge limits](../reference/issues.md#the-head-commit).

### Reverts

Persist each step and the caller's scope before dispatch. Accept reports
only from the current worker. If the outcome of a native revert is lost,
ask the caller to check the forge. Retrying could open two PRs.

For a Git revert, establish the merged changes from trees and patches.
Reserve one workspace and branch. Verify ownership and branch under the
lifecycle reservation and Git gate. Run without hooks that could wait on
that reservation. Record the starting HEAD so recovery can recognize the
commit or abort a partial revert. Reuse an existing PR or proposal.

A failure before the revert commit removes the workspace. A failure to
open the PR keeps the commit and names the `shoal pr open` command to try.
Cancellation before opening stops preparation and removes any workspace
and commit. From opening onward the revert finishes. An interrupted removal
resumes with the original failure or cancellation reason.

The [revert model](../../crates/shoal-links/specs/reverts.qnt) checks
worker loss and restart at each boundary.

## Leased branch updates

Shoal changes refs on the forge with a Git push over HTTPS as an account,
leased at the commits the caller read. The push creates, moves or deletes each
ref only while the ref still holds its commit, or is still absent before it is
created. A push of several refs is atomic: when one ref moved, the forge
changes none. A push of one ref leaves out `--atomic`, which a forge may not
offer. The forge checks the leases as it updates the refs, so of two machines
that push at once, the second learns which refs moved. The forges' APIs cannot
do this, since they delete a branch by name. Git leaves a ref that already
holds its new commit as it is, whatever commit the caller expected, and
reports it updated. A caller that must know a push saw its expected commits
therefore changes at least one ref in every push.

The push runs in a scratch repository and reads no Git configuration, `.netrc`
or inherited `GIT_` variables, which could send it elsewhere or as someone
else. The scratch repository reads the local repository's objects through its
alternates, so the push sends the commits the forge lacks without copying the
repository. The token reaches Git on standard input and stays in Git's
credential cache for that host alone, never in a file, the environment or
argv.

On macOS, a Unix socket can lose the end of a stream that its sender shuts
down while the other side accepts the connection. Git and its cache then wait
for each other. Each login request therefore ends with a blank line, where the
cache stops reading, and a cache that does not stop is asked again.

Starting and stopping that cache and creating the repository take
milliseconds, so each fails after one minute with an error that names the
command.

Branch deletion uses this operation. The [planned queue driver](links.md#the-merge-queue)
would use it to publish a batch.

## Branch deletion

Check the entire selection before deleting anything. Bind each push
approval and lease to the observed head. A batch of individual deletions
can still fail partway.

For [merged deletion](../reference/branches.md#delete-branches), protect
both sides of open PRs and every remaining workspace's published refs.
Losing an upstream can make work appear unpushed. Check fetch URLs for
upstreams and every effective push URL for [mapped branches](git.md#pushes),
including global remotes and workspaces publishing from other repositories.

Confirm a digest of the ordered repository IDs, branch names and heads.
The list may span protocol frames. Rebuild it before acting and require
the digest to match. Leases still protect against changes after that check.
