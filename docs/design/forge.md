# Forges

This file covers `shoal-forge` and the forge data and logins of
`shoal-forge-types`: which forge serves a host, the accounts requests act as,
item references, forge reads and writes, leased branch updates, branch
deletion and other repositories. The [issues reference](../reference/issues.md) says what
the `issue`, `pr` and `forge` commands do.

## Requests through the daemon

Shoal owns the forge requests of its spaces. Every client, from an agent in a
terminal to an app built on Shoal, thus gets one item model, one account rule
and one policy. Every read and change runs in the daemon, where scope applies.
A client chooses neither a login nor a host's forge, and the CLI resolves no
forge host of its own.

The daemon sends REST requests, and GitHub's GraphQL requests, itself. It
needs only a token per host, so it runs no forge CLI and reads none of their
login files. A forge thus works without its CLI installed. Without a token,
only reads go out, anonymously.

Browsing across repositories and review tooling stay with clients.

## How requests reach the forge

The daemon builds one HTTP client at startup, which `shoal-http` provides, and
sends every forge request through it: reads, changes, uploads, downloads, job
logs, the runner protocol and the probes that ask which forge a host serves.
Each host thus has one pool of connections, which requests reuse, over HTTP/2
where the forge offers it. The client checks certificates against the operating
system's trust store. Tokens stay in the daemon's memory, never in a command
line, a file or the environment. The client goes through the proxies that
`https_proxy`, `http_proxy`, `all_proxy` and `no_proxy`, in either case, name
when the daemon starts. A request whose proxy setting cannot be read fails
rather than going around the proxy. A debug build sends every request to a remote host to
the scripted forge that `SHOAL_TEST_FORGE` names instead, so tests reach no
real forge.

Shoal's other HTTP requests go through `shoal-http` too, so Shoal needs no
`curl`. The daemon and the hub download the releases they install through
the daemon's client. A command that sends requests, such as `shoal update` or
a launch that posts a Happy session's first prompt, builds a client the first
time it sends, with the proxies its environment named when it started.

A home network's resolver may limit how many queries a client sends a minute,
as Pi-hole does, and may serve a local record with a TTL of 0. A lookup for
every request, with the retries of requests that fail, can then exceed the
limit. The resolver refuses the daemon from then on, while the daemon keeps
asking. So the client resolves through a resolver of its own:

- It keeps each host's addresses for 5 minutes, whatever TTL they came with.
- While a new lookup fails, it keeps the last answer, for up to an hour after
  that answer came.
- A failure to connect or to complete TLS makes the next connection look the
  host up again.
- Concurrent lookups of one host share one lookup.

A failure to resolve, connect or complete TLS puts the host on hold, for every
account alike, since the network fails alike for all of them. A hold lasts 30
seconds after the first failure and twice as long after each further one, up to
5 minutes. Meanwhile every request to the host fails at once and sends nothing.
When the hold ends, one request checks the host while the others still fail.
Its answer ends the hold and starts the backoff over. Retries meet the hold too,
so a host that does not answer receives fewer requests, not more. The
[issues reference](../reference/issues.md#rate-limits-and-retries) says what
callers see.

## Accounts

A scoped caller acts as the agent account, the host's `agent_token`. The user,
and any other unscoped caller, acts with the user's own logins.
[Agent accounts](../reference/agents.md#agent-accounts) says which login each
request uses. The one exception is the user's own login among an issue's
assignees, which Shoal adds and removes with the user's token, as
[assignees on the forge](links.md#assignees-on-the-forge) explains.

Without an `agent_token`, the agent reads with the user's token, as the agent
itself could, but changes nothing. No change goes out as the user unless
`agent_token = { same_as = "user_token" }` says so. Shoal refuses a change to a
host without a token for its account before it sends it, naming the setting and
the reload the daemon needs. A forge would answer the unsigned change only with
a bare 401.

Merging and a review's verdict are the user's decisions. A permission gives
them to a scoped caller: `merge` its merges, as the agent account, and
`pr_review` its verdicts, as the host's `review_token`. That token is a login of
its own, because agents open their PRs as the agent account and forges take no
verdict from a PR's author.

### Agents' Git

An agent's Git over HTTPS to a host with an `agent_token` acts as the agent
account too, as do the pushes Shoal runs for it. A credential helper gives Git
the token, so the token never enters a file, the environment or argv. The
agent's Git settings scope that helper to the host and clear the user's helpers
for it. Git asks the helper before its first request, ahead of a login of the
user's `.netrc` for the host.
[Git over HTTPS](../reference/agents.md#git-over-https) says what it covers.

### Pushes to a fork's PR

A fork PR's head takes pushes from the base repository's maintainers only
where the PR allows them. Each backend reads that setting with the PR, and the
repository its head is in. Bitbucket has no such setting, so its PRs report
none, and Shoal pushes to no Bitbucket fork. GitLab names a merge request's
source project only by its ID, so reading one from a fork reads that project
too.

Shoal reaches a fork over HTTPS, at the URL it derives from the fork's path on
the PR's host, so the agent account pushes there through its credential
helper. The forge, not Shoal, decides whether that account may push. Shoal
reads the setting only when the agent asks to push there, and a refused push
reports the forge's reason.

## Which forge a host serves

Shoal selects the forge from the remote's host without configuration. It knows
well-known hosts by name. It asks any other host once, through each forge's
version or metadata endpoint, since a name cannot tell a GitHub Enterprise
Server or a self-hosted GitLab from Forgejo. The question carries the user's
token for that host. A token goes only to the host it is set for.

The daemon records each answer in its state. It asks recorded hosts again when
it starts or reloads its config, and records a changed answer with an alert. A
host it cannot reach keeps its answer and raises no alert, since a machine may
start offline.

A host's
[`type`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#forges)
pins its forge, and Shoal never asks that host. A host that answers as none
fails with a message naming that setting. Types and tokens describe hosts
rather than repositories, so only the global config sets them.

Only a request resolves the forge of a host, through the daemon's pins and
recorded answers. Reading a link takes nothing but its text, so a link reads the
same in every process and however it arrives: as an argument, a stored row or a
protocol field. A link names its forge by its route, such as `/pull/` for
GitHub and `/-/merge_requests/` for GitLab. Several forges share the form of an
issue or repository URL, so such a URL falls back to the host's name: GitLab
for a `gitlab` name label, and otherwise Forgejo. The guess stays among the
forges whose route the URL uses, so an `/issues/` link of a `gitlab` host reads
as Forgejo.

The forge a link reads as can therefore differ from the one its host serves,
as for an issue of a GitHub Enterprise Server. A link of a known forge reads as
that forge instead, such as a push remote on the host of a PR. An item built
from a number, such as a run's PR, is built on the forge the daemon resolves.

## Item references

An issue, PR or CI run is read once, where it enters, into an item reference of
its repository, kind and number. It enters as a command's argument, a protocol
field, a stored link as it loads, or a forge's answer. Code past that point
passes the reference and never reads its text again.

Stores key items by their canonical URL text, which each row reads back into a
reference as it loads. A number names an item only once the repository it
belongs to is known.

## One model across forges

Issue and PR actions are typed, such as edit, comment, close, reopen and merge.
Each forge's backend plans an action as that forge's requests. What a forge does
its own way stays in that planning, so callers see the same item on every forge.
Forgejo, for example, keeps a PR's draft state in its title.

Shoal models what forges share. GitLab-only concepts, such as approval rules and
merge trains, stay unmodeled, and approvals count as approving reviews.

Options are modeled rather than passed through to a forge, so they mean the
same on every forge. A milestone is named by its title, which the backend looks
up as the ID its forge takes. Labels and reviewers are listed under the names
those options take, a team as `owner/team`. A client thus offers them without
forge requests of its own. Reactions use GitHub's names on every forge, so a
client offers one set, which `shoal forge reactions` narrows to what an instance
allows.

Hiding a difference can cost requests. Forgejo's issue search lists PRs without
their branches, so each listed PR is read in full. GitLab keeps merged merge
requests apart from closed ones, so listing closed ones reads all and drops the
open ones.

### Families of forges

Forges that serve the same API form a family, such as those that serve GitHub's
REST shapes. Each member implements the family's trait for what it serves its
own way, and blanket impls over that trait give it what the family serves
alike. A new member thus writes out only its differences, and a fix to what the
family shares reaches every member. Where a family shares part of a trait, that
part is a supertrait that forges outside the family implement directly.

A trait default holds what most forges do, such as refusing to fork, and a forge
that differs overrides it. A default never stands for one family's shapes, so a
new forge inherits none it does not serve.

Two unrelated APIs that happen to match, such as GitLab's and Bitbucket's paths
to a pipeline, stay in each forge's own implementation. A change to one forge
then never changes the other.

### Capabilities

Each backend declares the capabilities it has in `shoal-forge-types`, since
reading them takes no request: the text of a PR names how to approve its
waiting runs where the forge can. Shoal refuses a request that needs one the
forge lacks before it sends anything, with one typed error that names the
forge and the capability. A backend thus gains a capability without
changes elsewhere. `shoal forge capabilities` reports them, so agents can check
first.

Where a forge's releases differ in a capability, the backend asks the server
for its version before the request. An older server thus refuses as clearly,
and the report matches the server.

## Changes

Each action returns the item as the forge reports it afterwards, and records an
`item_changed` event for integrations.

A new item gets its assignees and milestone from the edit that finishes it, so
one path sets them. An edit fails when the item the forge then reports lacks its
labels, assignees or milestone, because forges drop without an error what they
cannot apply.

### Opening issues and PRs

A new issue is recorded as opened, and as assigned only on request. A space's
assigned issues are its work, while an issue an agent opens is usually follow-up
work.

A new PR is ready unless the caller asks for a draft, because opening a ready PR
is what requests review. `shoal pr open` pushes, then finds or opens the
branch's PR and links it in one daemon request. Such a PR stays unlinked only
when the space's removal started after the request's check, which the result
reports as a warning. When assigning a PR it created fails, the space records it
as opened.

Repository conventions reach agents where they open and mark items, not only in
the instructions they read at launch. `shoal label ls` serves the forge's
label scheme with its descriptions. Each label records whether the repository
defines it or inherits it from an organization or group, since a forge that
lists both in one response marks the difference only there. Required labels refuse a new item before it
exists. Missing labels or template headings come back as warnings, which never
fail a change that already happened. Shoal never fills a template in, because an
unfilled template says less than a closing reference.

### Repository labels

Shoal creates, edits and deletes only a repository's own labels. A label its
organization or group defines belongs to every repository there, so a change
for one repository would reach the others. A request names a label by name, as
the forge matches names: exactly, or regardless of case on GitHub, which treats
names alike regardless of case. Forgejo lets two labels share a name, so a name
that matches two of the repository's labels is refused. A new or renamed label
cannot take a name that another label the repository's items take already
holds, its own or an inherited one, since an item could then carry two labels
that look the same.

A label is read with the ID the forge gave it. An edit or deletion carries the
label as it was read and refuses to act when the forge lists it otherwise, so a
change approved later never lands on a label that someone renamed, recolored or
replaced meanwhile. An edit sends only the fields it changes, and the forge keeps
the rest. GitHub names a label in its path by its name, Forgejo and GitLab by
its ID. A new label is `ededed`, without a description, and not exclusive.

Exclusivity follows the forge. Forgejo and Gitea store it as a setting from the
Gitea 1.19 API on, so Shoal reads the server's version before it sends one, and
an older server, which would ignore it, refuses it. GitLab makes a label
exclusive when its name has the form `key::value`, and GitHub has no exclusive
labels. A request for exclusivity that the name does not give is refused on
those forges before anything is sent.

A proposed change is planned the same way: the plan reads the labels, checks
the name and exclusivity, and returns the label as it was read and as the
change would leave it, without writing. Approval then makes the change through
the same checks.

Deleting a label is planned first. The plan reads the label and counts the open
issues and PRs, drafts included, that carry it, and changes nothing. Deletion
takes the plan, reads both again and deletes nothing when either differs or
the plan names an inherited label, since the daemon takes a plan back from the
CLI that showed it. Each
count is the forge's total rather than a search, whose 1,000 results would cap
it:

- GitHub counts the label's open issues and PRs through GraphQL.
- Forgejo lists open issues and open PRs apart, filtered by the label's name,
  and reports the total in a header. Its filter separates names by commas, so a
  name with a comma cannot be counted.
- GitLab counts open issues through its issue statistics and open merge
  requests through the total of their list, which it leaves out above 10,000.
  It reads `None` and `Any` as filters, so labels with those names cannot be
  counted.

A count the forge cannot complete fails rather than report too few.

After a change, the account that made it forgets its remembered reads of the
label list, so its next read comes back in full.

Shoal reads who last added a label to a PR, and when, from the PR's history.
Forgejo and Gitea record each label added or removed in the PR's timeline,
GitHub in its issue events and GitLab in its resource label events, each with
the account that did it. A label removed after its latest addition has no
adder. Bitbucket has no labels, which the `label_events` capability reports.

### Comments and reactions

A comment edit changes only a comment the acting login wrote. Shoal checks that
against the item's discussion before it sends anything. An account with admin
rights could otherwise rewrite someone else's words.

Reacting reads the reactions first and changes only one not already as asked,
since forges differ in whether adding one twice fails. A view reads reactions
with its comments, which costs a request per comment on forges that list them
per comment.

### Dependencies

An issue's "blocked by" dependencies are Forgejo's and GitHub's issue
dependencies and GitLab's "is blocked by" links. Forgejo records a PR as a
blocker, since its PRs are issues; GitHub and GitLab link only issues. A
listed dependency carries what removing it takes, such as GitHub's issue ID or
GitLab's link ID.

Adding one the forge already records changes nothing and says so, since forges
differ in whether a second copy fails. Where the forge cannot record one, the
add returns a typed reason instead of an error: the forge has none, the blocker
is on another forge or of a kind it does not take, the repository turned them
off, its plan lacks them, or it refuses a link to another repository. The
caller then keeps the blocker another way.

### Attached files

The daemon reads attached files from paths the CLI checked, anywhere on disk. A
body file can already come from anywhere, and scope is cooperative. Recordings
kept in the worktree instead would be untracked files that hold up cleanup.

GitHub's REST API has no upload endpoint, so Shoal uses the one gh uses, on
GitHub's upload host.

Forgejo takes a comment's files only once the comment is posted, so a failure
there would leave it without them. Shoal therefore first refuses what the
instance's attachment settings refuse. It detects a file's media type from its
leading bytes, as Forgejo does. It resends the uploads and the comment's update
after failures that may pass. It resends an upload only when the forge did not
get it or answered 503: a second copy would stay on the comment, and a proxy's
other 5xx may follow a stored one. A comment whose files still fail stays
posted, neither deleted nor finished later, and its error says so.

### Reviews

A review's line comments are checked against the PR's diff before anything is
sent, so a review is refused whole rather than posted in part. GitLab publishes
every draft note the account has on a merge request at once. A review there is
therefore refused while other drafts are pending, rather than publishing them
with it. The daemon's reviews of one PR take turns, whichever account each
acts as, since accounts its config tells apart can be one forge user.

A forge that refuses the user's verdict, such as on the user's own PR, says so
itself; Shoal does not guess first. A scoped verdict is refused before any
request when the host has no `review_token` or its account opened the PR, so
the refusal names the setting to change.

Review threads are named by any of their comments' IDs. Shoal does not sign in
to a forge's web UI, so it cannot resolve threads on Forgejo, whose API has no
endpoint for it. Resolving a thread nobody has answered needs confirmation,
because the reply tells the reviewer why.

### Commit statuses

Shoal posts a commit status on a commit, such as the
[review status](reviews.md#the-review-status), on every forge. A post
replaces the status of the same context on that commit: GitLab's `name` and
Bitbucket's `key` hold the context. Each forge maps Shoal's three states,
pending, success and failure, onto its own. A pending status runs on GitLab,
since nothing waits to start it. Bitbucket requires a link, so a status
without one links its commit's page there.

[Activity reads](links.md#reads) include checks on a PR's head commit even
after merge, since checks can finish later. Only an open PR can have merge
conflicts. A request for PR status reads checks only for an open PR.

### A PR's commits

The forge lists a PR's commits even when no workspace has its branch. Shoal
reads the Git author from each commit because the author may have no forge
account. GitHub lists parents first. Forgejo, GitLab and Bitbucket list
children first, so the view reverses their lists after reading every page.

Cleanup and reverts use the IDs from the same read. An entry without
a full commit ID fails the read so a prefix cannot authorize cleanup.

### A PR's diff

`shoal diff` of a PR prints the diff its forge serves in Git's format. It keeps
the diff's bytes as served, since its files need not be UTF-8. It never
rebuilds one from a list of changed files where the forge serves the whole
diff: GitHub's list leaves out the patch of a file too large to show, so the
diff would not apply. A GitLab instance older than raw diffs serves only the
list, and Shoal writes Git's format from it. It refuses a merge request with a
file the list leaves out, rather than print a diff that applies without it.

### Merges

A PR merge, now or automatic, names a head commit: the one a scoped request's
approval bound, else the one Shoal read before merging. The forge thus refuses a
head pushed since, instead of merging a commit nobody approved. Bitbucket takes
no head commit.

A forge checks that head when an automatic merge is set. Only GitLab keeps it
bound to that head until the merge. Elsewhere, a later push still merges, and
the `auto_merge_at_head` capability tells the forges apart.

A PR whose commits its base branch already holds, such as one a merge queue
pushed, is marked merged at the commit that holds them, without a merge. Only
Forgejo and Gitea offer this, through the merge endpoint's `manually-merged`
style, which the repository's `allow_manual_merge` setting permits. A refusal
for that reason names the setting, and one for a commit the base branch lacks
names the commit. The `mark_merged` capability tells the forges apart; the
others mark such a PR merged on their own or not at all.

### Reverts

A revert uses the forge's own where it has one. Elsewhere Shoal reverts the
merge with Git in a new workspace, which opens the PR and goes once it merges.
The daemon picks the path, so `shoal pr revert` only starts the revert and
follows it.

The daemon records each step in a `shoal-links` operation before a worker
takes it. If a worker exits early, the daemon [replaces the worker](daemon.md#replacing-a-lost-worker)
and keeps the caller connected to the same operation. The daemon checks
the claim and worker ID on each report. It gives the caller the final
result even if the worker exits before getting the reply.

A daemon restart loses the caller's connection. The daemon resumes from
the same record in its own environment with the original caller's scope.
Only a restart makes Shoal send an alert when the revert ends.

The forge's native revert takes one request. If the worker or daemon exits
before recording the answer, Shoal fails the revert and asks the caller
to check the forge. A second request could open a second PR.

A Git revert creates a workspace below the space that asked for the revert.
It reserves the workspace ID and a free branch name before creation.
Recovery finds the workspace by that ID. While the daemon stays up, it
keeps the preparation ID so a replacement can follow the same setup and
post-setup hook.

Shoal records the merge facts before it starts and the workspace's HEAD
after setup. The Git step aborts a half-made `git revert` and recognizes
the revert commit on that starting HEAD. It needs no forge lookup after
committing.

The workspace opens a PR or proposes one, then marks its work done. The
daemon keeps the full opening result in memory before replying to the
worker. Even if that reply never arrives, the next worker only has to mark
the workspace done. The record keeps the PR URL or approval request number
for the alert after a restart. If opening runs again, it looks up the
branch's PR and reuses an identical pending proposal. Shoal keeps copies
of attachments under the state directory until the revert ends.

A failure before the revert commit removes the workspace. A failure to
open the PR keeps the commit and names the `shoal pr open` command to try.
Cancellation before opening stops preparation and removes any workspace
and commit. From opening onward the revert finishes. An interrupted removal
resumes with the original failure or cancellation reason.

`crates/shoal-links/specs/reverts.qnt` models the steps, their effects
and reports, failures, cancellation, worker loss and daemon restart.
Its invariants limit a revert to one workspace, one commit, one publication
and one native forge request. They check which endings keep the workspace.

The daemon runs the Git revert under the workspace's lifecycle reservation
and the repository's Git gate, after it verifies the worktree and its branch.
Its commit takes the workspace's `[env]` and `agents.git_profile`, as a
publish's commands do. It runs without hooks, which could wait on the
reservation it holds.
Backing out a merge thus needs no agent. A conflicting revert would need one, so
Shoal abandons it rather than leave it half done.

Shoal establishes which commits the merge added from their trees and patches,
and never assumes them. Reverting a guess could undo someone else's work.

## Reads

A scoped caller reads as the agent account, and anyone else as the user's own
logins. This holds in another repository too, since checking for a duplicate
before filing an issue there is only a read.

A registered repository's open issues and PRs also reach clients through
subscriptions. One machine reads them for the whole hub, as
[Open items](links.md#open-items) says.

A search uses each forge's own search, and reads pages only until the limit is
met. A search with text lists the forge's best matches first where the forge
ranks them, as Forgejo and GitHub do, so the limit keeps the best of loose
matches. Elsewhere, and without text, a search lists newest first.

A search for words matches them both ways by default. GitHub's search by
meaning misses exact matches that keyword search finds, such as an error
message or a flag, so `both` lists the keyword matches first and then the
matches by meaning they miss, each in its search's order. When search by
meaning fails, such as under GitHub's stricter rate limit for it or on a
server without it, `both` gives the keyword matches alone. The default thus
never fails a search that keyword matching answers.

A forge's rate limit for some requests, such as GitHub's for searches, holds
back only those requests, never the watches and reads the others serve. A pause
the forge puts on the whole account, such as a `Retry-After`, holds back every
request.

A list ends at its first short page, except a Forgejo timeline. Forgejo cuts a
timeline page before it drops review code comments from it, so a short page
can come before longer ones, and its total count header counts only the page.
Shoal reads a timeline until its pages fall short by a page more than the PR's
code comments, which the PR's reviews count. That slack also covers comments
the count leaves out, such as another account's pending review comments.

### Sub-issues

GitHub records sub-issues natively, and Shoal reads an issue's sub-issues
through its REST API and its parent through GraphQL. Forgejo, GitLab and
Bitbucket have no sub-issues Shoal reads, so a parent lists its sub-issues
in a `## Sub-issues` section of its body, one list item per sub-issue,
bulleted or numbered, that names it first: `#12`, `owner/repo#12` or its URL. GitLab names a project
in the same group by its name alone, as in `lib#12`. GitLab's tasks are not
counted. The section ends at the next heading of its level or above.

Shoal adds and removes a sub-issue through the same backend: through
GitHub's REST API, which names the sub-issue by its ID, and elsewhere by
rewriting the parent's section as an edit of its body. A new line names an
issue of the parent's repository by number and others by URL, and a body
without the section gains it at its end.

A child names no parent, so Shoal finds one among the issues whose bodies
reference the child and keeps each whose section lists it. Forgejo records
those references in the child's timeline, and GitLab in its system notes.
Bitbucket records none, so Shoal searches the repository's issues whose
content holds `#<number>`, which finds only parents in the same repository.

### Lists of changes

For the [background poll](links.md#choosing-what-to-read), Forgejo and
GitHub list issues in every state with `since`. The list includes PRs.
Both also list repository comments with `since`, since a comment edit can
leave the issue timestamp unchanged. GitHub lists inline comments
separately. GitLab filters issues and merge requests by `updated_after`.
Bitbucket filters issues and pull requests by `updated_on`.

### Repeated reads

Forge reads go through one request layer in the daemon. Polls repeat the same
reads, so the layer keeps them cheap and steady.
[Rate limits and retries](../reference/issues.md#rate-limits-and-retries) says
what it does.

The layer remembers each account's last response per URL and repeats the read
as a conditional request. An unchanged item thus costs a `304 Not Modified`,
which GitHub does not count against its primary rate limit. The memory is not
persisted, so a restart reads everything once in full.

The layer reads each forge's rate-limit headers. It sends nothing to a forge
that limits the account until the limit ends. A 429 is such a limit, so the
layer never resends it within seconds as it does a 503.

The layer sends a read again after a failure that may pass. Reading twice
changes nothing, and one refused connection would otherwise fail a whole poll.

### API requests

`shoal forge api` passes any request under the repository's forge API root
through the daemon, for reads no command models. The path stays under the API
root, so the login reaches only the API of the forge its repository is on.

The daemon cannot tell what a method other than GET changes. A scoped caller
therefore sends one to its own repository only as its `api_writes` permission
allows. `"direct"` accepts that its writes may merge, approve or skip required
labels, and `"propose"` asks for each write, bound to its method, path and body.
To another repository it sends only GET, since that setting does not speak for
it.

### Downloads

`shoal forge download` reads a file, such as an image in a description, through
the daemon the same way. A client without forge logins thus shows a private
repository's images. It takes only URLs on the repository's forge host. The
daemon sends the bytes back in frames, since the caller, not the daemon, chooses
where they go.

The daemon sends the token only to that host, never to the object storage a
redirect leads to. It follows at most five redirects, and only to HTTP or
HTTPS. GitLab's web routes for uploads take no access token, so its backend
maps an upload URL to the API route for the same file. It reads that route with
the host's token, like every other GitLab request. Bitbucket's files need a
browser session, so it has no downloads.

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

Branch deletion and the merge queue's pushes use it.

## Branch deletion

`shoal branch delete` deletes branches on the forge. The daemon runs it for a
chat as for a workspace, since a chat has no `git push --delete`. The `push`
permission governs it as it governs a pushed deletion, with one `"propose"`
request per branch, bound to the commit the branch points to.

The daemon deletes each branch with a
[leased branch update](#leased-branch-updates) as the caller's account, leased
at that commit. The lease makes the forge keep a branch that a push moved after
the checks.

The daemon checks every named branch before it deletes any.
[Delete branches](../reference/branches.md#delete-branches) lists what it
refuses. A space's branch is active while the space exists without a recorded
completion and the default branch lacks its changes. Named deletion can
remove a finished space's forge branch. The space keeps its local branch.

For `--merged`, the daemon selects branches from the same rows as
`branch ls` and checks both ends of open PRs. It skips every workspace's
branch until removal because deleting its upstream would make its commits
count as unpushed. It checks the upstream and every mapped
[push destination](git.md#pushes) in this repository even when their names
differ from the local branch name. A workspace in another registered
repository can publish to this one, for example when it pushes to a fork.
The daemon reads each local workspace's Git config, using its registered
checkout while the worktree is pending.
The daemon matches the upstream by its fetch URL and checks every effective
push URL for mapped branches. Both checks include remotes defined only
in global Git config because Git can push to those remotes even when
`git remote get-url` refuses them.

The CLI confirms a plan of repository IDs, branch names and heads in branch
name order. A plan can span several response frames, but the confirmation
request must fit in one. The CLI sends the plan's
SHA-256 digest. The daemon rebuilds the plan from a fresh listing and
requires the same digest before the usual commit checks, approvals and
pushes.

## Other repositories

Agents also find problems that belong to another repository, such as a tool the
project uses. Decision: every command that only talks to the forge names any
repository, registered or not, by `--repo` or by an item's or run's URL. It
needs no space or checkout. A registered checkout is one way to name a
repository, never a requirement. Commands that need a space or checkout, such
as `link`, `watch` and `pr open`, keep their rules.

Every caller reads another repository as it reads its own, since `forge api`
already reads it. Changing it stays the user's, with the user's own logins, and
a scoped caller's change there is refused.

### Issues in other repositories

`issue open --repo` is the exception: it files an issue in another repository,
on any forge, as the agent account. People outside the project see such an
issue, so the `issue_other_repositories` permission governs it apart from
`issue_open`. The workspace's required labels and templates describe its own
repository and do not apply there. The issue cannot be linked, since an
assignment's cleanup follows the workspace's repository. A proposal records the
repository it opens in.

### Registered checkouts

Item commands that need only a repository also run from a registered checkout
outside any space. Only the user acts there, so they act with the user's own
logins under the repository's settings, and open without a proposal. They link
and record nothing, since a checkout holds no links. Workspace processes act
from their workspace.

A chat acts from its repository's checkout too, but as the agent account, under
its own scope. It records what it opens as a workspace does: a new issue is
linked as opened, or assigned with `--link`, and its item actions default to its
linked items. [Chats' links](links.md#chats-links) says how a chat holds them.

An unscoped client such as Quay names a repository with `--repo` instead of
picking a workspace, whose worktree Shoal would check first. A registered
repository's checkout is the place to act in, so it reaches PR, view and CI
commands from anywhere. An item URL of a registered repository selects it
outside a workspace and checkout. Where `--repo` names a registered repository
to read, Shoal reads it through its checkout the same way.
