# Scope, approvals and permissions

This file covers what a scoped caller may do, how it asks for approval, the
permissions of spaces, and proposals and pushes.
[Approvals](../reference/approvals.md) and
[Mode permissions](../reference/modes.md#mode-permissions) say what the
commands do.

## Scope

### The scope token

A workspace's processes and every chat's agent carry a scope token, which the
daemon validates. A chat's token lasts as long as the chat. Only the user's own
terminal sends none, and acts as the root, the caller at space 0.
[Spaces](spaces.md) says which spaces a scope reaches.
Scope is cooperative, as
[Scope is cooperative](overview.md#scope-is-cooperative) says.

### Nested processes keep scope

A nested execution keeps its scope. The CLI refuses scoped operations to a
process whose ancestor carries scope for the same state directory. Removing the
token from a descendant's environment thus lifts nothing.

A tracked execution's wrapper records its own process identity in the state
directory before it spawns the command. It keeps that record until the command
exits, and records the command's identity while it lives. The records are
needed because macOS hides the environments of its own platform binaries, such
as shells. An exported environment is recognized only where an ancestor's
environment is readable.

### Exported environments

An app starts its own processes in a space, outside any tracked execution.
`shoal internal env` gives it the space's environment with a fresh token, for
any space the caller's scope reaches.
[Export a space's environment](../reference/modes.md#export-a-spaces-environment)
says what it holds and how long the token lasts. An exported token registers
no execution, so it keeps no space from cleanup.

### Creating and removing spaces

A caller creates only children of the spaces its scope reaches. A top-level
space is a child of space 0, so only a scope that reaches space 0 creates one.
A scoped caller lets a space read only worktrees its scope reaches, as
[Readers](spaces.md#readers) says, and never takes over a workspace outside
it.
[Spaces](spaces.md) says where a new space goes.

The daemon confines a scoped caller's resources to its own worktree. It refuses
the caller every allocation, removal and recovery of a workspace, except:

- creating a child of a space its scope reaches,
- removing a space below its own,
- moving a space below its own to another place in the tree, below a parent
  its scope reaches,
- restoring a removed space whose recorded parent its scope reaches. The
  caller must also control any parent it chooses for a restore or import.

A scoped caller releases the user's holds, and removes a space the user holds
or one with such a space below it, only as its `user_holds` permission allows.
Administering Shoal and the other actions a permission key governs follow that
key. `config reload` needs no key, since it applies the config on disk and
stops nothing. A scoped caller reads the effective configuration of its own
workspace.

### The spaces below

A scoped caller manages the spaces below its own as the user would, since only
it knows whether their agents still have work. For example, it holds them,
stops, restarts and resumes their agents, converts and renames them, and
prioritizes or cancels their queue entries. It talks with them through alerts
and threads. [Spaces](spaces.md) says what a coordinator does and receives.

The daemon starts the agents such a caller queues or resumes detached, a
chat's in the place it ran in. `start --here` instead runs an agent in the
caller's terminal, under the scope of the agent's own space.

### Its own space

A scoped caller takes the actions that concern only its own space without
approval. Examples are running setup and demos, linking and watching items,
marking the space ready, taking checkpoints and completing its assignment.
Holding its own space is the exception, as [Holds](cleanup.md#holds) says. It
sends alerts and opens threads up, to its coordinator.

It posts in the threads it, or a space below it, takes part in, resolves those
it opened and forwards those it holds. It reads and links the threads of every
space it reads.

### The forge

A scoped caller reads the issues, PRs and CI runs of any repository. It writes
to its own repository's: it opens and changes issues and PRs, and runs,
reruns and cancels CI. Its CI covers the default branch and the branches of
the workspaces its scope reaches. A chat without a repository counts every
registered repository as its own.

Writes that reach further follow a permission key: issues in other
repositories, forge API requests other than reads, and PR reviews. A review
goes out as the host's `review_token`.

### Reviews

A scoped caller views and watches the reviews and findings of every space it
reads. It runs, cancels and answers the reviews of its own workspace and those
below it, and writes its own reviews of those below it.
Where `[review]` requires it, opening a new PR, a ready mark and a merge wait
until a review covers the commit they act on.
[Review gates](reviews.md#review-gates) says when a review covers it.

## Approvals

An approval is the daemon's way for a scoped caller to ask for a yes or no. A
scoped caller requests approvals and reads its own. Unscoped callers decide
any request. [Spaces](spaces.md) says how a request goes up the tree to the
space that decides it.

A decision binds to the record its decider was shown or authorized, whoever
decides, the user or a coordinating agent. A request that took a reused
number meanwhile is never decided by mistake.

### Where a request stands

A request waits as pending until it is approved, denied, withdrawn or
outdated. Only a pending request takes a decision or a withdrawal, so one
that another path closed meanwhile refuses it and names where it stands.
Repeating the decision it holds changes nothing. A decided request becomes
outdated once the commit it binds moves on. Outdating one already outdated or
withdrawn leaves it as it is.

### The spec

`crates/shoal-daemon/specs/approvals.qnt` models one space's requests
from the command that records them to the use their approval lets, as
[the spec](states.md#the-spec) says of each machine whose bugs come from the
order of its steps. It tries the command, new commits, the gate, the parent's
and the user's decisions, escalation, withdrawal, an approved push's worker and
daemon crashes in any order. Its invariants state that an approval lets its
command proceed once, only at the commit it binds, and only from a party that
may give it, and that nothing decides a request while a push the daemon knows
of runs for it.

### A record that does not decode

A list of approval requests leaves out a request whose stored record does not
decode. One bad record then fails neither the other requests nor what reads
them, such as cleanup and the machine's reports to the hub. The daemon logs
each such request once, as it starts: a record stops decoding only across
versions, which takes a restart. A lookup of that one request, by its
number or key, still fails with the error.

Cleanup treats a request left out as gone, so the copies of files it
attached go too.

## Permissions

### Permissions belong to spaces

Permissions belong to spaces, not repositories. The user may trust a
top-level chat they talk with more than a worker several levels down.

A space's permissions come from its agent's mode. The parent then caps each
key, so a child gets no more from its mode than its parent has.
[Mode permissions](../reference/modes.md#mode-permissions) says how the values
combine.

### Built-in defaults

By default, an agent opens issues and PRs in its own repository and pushes at
once. Of the actions only the user could otherwise take, the key defaults
propose those a parent can judge and deny the rest. The user keeps an action
by setting its key to `"propose"` or `"deny"`.

Modes that coordinate open and decide their children's issues in other
repositories, so they hold that key at `"direct"`. The `orchestrate` mode does
what the user would, so it holds most keys at `"direct"`. It still proposes the
actions that stop or bypass every agent. The
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#permissions)
lists each mode's defaults.

### The machine's own work

A CI job runs a PR's code, a fork's included, so the machine's own work runs
with no permissions. It sits below [the system space](spaces.md#the-system-space),
whose built-in `system` mode holds every key at `"deny"`. The parent's cap
then denies every space below it each key, without a key that proposes. For
this, `issue_open`, `pr_open` and `merge` take `"deny"`, as every other key
does. Its processes cannot open issues or PRs, push, merge, write the forge
API, approve CI or propose any of these. They keep leases, `shoal run` and
reads within their own space.

Launches without an agent take their push gate from their workspace's own
`push` permission: a job's, a demo's, and a command a process acting as a
space starts, such as a job step's `shoal run` or `shoal setup`. Only a
publish and a merge, whose pushes Shoal authorized itself, go without. A seed build's steps take the gate of their
task space. A nested command sets the gate after its workspace's variables,
so its `[env]` cannot turn off the gate it inherited.

The approvals refuse to record any request from below the system space,
whatever governs it, such as a resource that needs approval, so nothing such
a process does reaches the user's approvals.

### Given permissions

`shoal start --permission KEY=VALUE` gives one agent a permission. The value
applies as given, whatever the mode or the parent allows. It is a decision
about that agent, not a default: the user may trust one worker to merge, or a
parent may give a child less than it has.

The giver bounds the value. A value is accepted only from one who holds it:
the user, who holds every permission, or a space's agent up to its own
effective value. The daemon checks this wherever a scoped process brings a
value in.

A given value is recorded with the agent's mode, since it belongs to that
agent as its mode does. Restores and restarts keep both, and a new agent in the
space brings its own. A restore or registration brings back only what the space
recorded. An agent thus cannot raise its permissions by replaying a record.

### Changing given permissions

`shoal resume` and `shoal restart` change the given values key by key. A parent
thus changes what a child may do without ending its session or restating the
rest. The mode stays, since a new mode would change the agent's rules
mid-session.

A dropped key falls back to the space's value without one. The giver must hold
that value too, so a drop cannot hand a child what a space between them was
given.

The change goes into the record that every restore reads. A wrapper that
restores its own agent, after an in-place restart or a protection stop, reads
it too, and rebuilds its push rewrites when they changed. The daemon claims
the record until the agent starts, so no change lands unseen.

### Computed at each check

Shoal computes effective permissions at each check, from the current config,
the recorded modes and given values, and the tree. It never stores them, so a
config change reaches running agents. Only the push rewrites wait for a
restart, since they are Git environment fixed at launch.

A check uses the acting space's permissions. A parent that acts on a child
acts under its own.

### Actions a key governs

What only the user could do is an action a permission key governs. Examples
are administering Shoal, stopping the daemon, reading the user's alerts and
deciding any request below. Scope answers which spaces an agent acts on. Trust
answers which actions it takes, and the user sets trust per mode.

With `"propose"`, the action becomes an approval request bound to what it
does. Approval lets the same action proceed once. An approval thus never
covers a later, different action.

An action may show its decider more than its name, such as the diff of a skill
that `shoal skill add` writes under the `skills` key. The request binds that
too, and the action names a digest of the files it writes, so a rerun with
other files, or against a source that changed, asks again. The agent reruns
the command once approved, as for every other key, rather than the approval
performing the write: one path then carries every key's actions.

A command sends several requests. Approving it grants a scope token that its
requests carry. The token takes that key's actions without asking again, for
an hour at most, and ends with the daemon.

Reading the store is the action of the `read_store` key. The change log, the
records the store holds and a copy of the database hold every space's records
and may hold credentials, so scope cannot narrow what they show. Trust decides
instead: `shoal daemon dump`, with `--records` or `--database`, takes the key.
A dump pages through the log in many requests, which the approval's scope
token covers.

### Agent tool calls

An [ACP agent](agents.md#acp-agents) asks its client before the tool calls its
tool's own config holds back. It has no terminal where the user could answer,
so the `agent_tool_calls` key decides those calls as any key decides an
action. The tool keeps deciding which calls ask, since only it knows them.
The key defaults to `"direct"` in every mode, since the tool's config already
chose what to ask about.

The wrapper asks the daemon about each call, so a config change reaches a
running agent. Under `"propose"`, the call is an action request that binds the
call's ID and ACP session with its title, kind and input. Each call is thus its
own request, even one that repeats an earlier call or reuses an ID of another
session. The request keeps a bounded part of the input, so a call fits in a
daemon request whatever its input's size. The wrapper reads the request until it
is decided, and the agent learns the decision from the option the wrapper
picks. Its space thus gets no message of the decision.

### Deciding for others

Deciding is a key of its own, `decide`. A space that holds it decides any
request of a space below as the user would, with or without a grant, even one
routed to a space between them. It never decides its own requests. It approves
an action only where it holds that action's key at `"direct"`. A key an
`orchestrate` chat proposes thus never passes through a child it starts.

### Reaching any space

The daemon asks two questions of a caller and a space: whether the caller
reads it, seeing the space and what it holds, and whether it controls it,
acting on the space and changing it. A caller reads and controls its own
subtree. A caller that controls a space reads it. Beyond its subtree, a key
answers each question, and any mode can hold either. Scope is then no special
case beside the tree: what a space reads and controls follows from its place
and its permissions, never from its kind.

- `read_any_space` decides what it reads. It is `"direct"` in every mode,
  space 0's `root` included, and `"deny"` only in the `system` mode, which
  holds every key at its narrowest.
- `control_any_space` decides what it controls. It is `"deny"` by default.

Each key takes the same values:

- `"direct"` lets the space read, or act on, every space as those below it.
- `"propose"` lets a command ask to read, or to control, the space outside its
  subtree that it names, as every key's approval binds a command.
- `"deny"` keeps it to its subtree.

One pure decision answers both questions from where the space lies, the
caller's grants, the keys' values and whether the caller, as the root does,
reads or controls every space. The machine that owns a space answers a
request another machine forwards with the same decision, from the answers and
grants that machine vouches for.

Under `"propose"`, the daemon refuses a request or a lookup that names such
spaces as ones to ask about, naming each by ID and the key it asks under. The
CLI then asks under that key with its command line. Each approval binds that
command, the key and one space's ID, never its number, which may name another
space later. A request that names several such spaces uses up no approval
until each is approved, so a rerun never asks again for one of them. Together
they grant a scope token whose requests read, or control, those spaces and the
spaces below them, on any machine, while the key still proposes, and the
refused request goes again under it. A list shows the subtree and the spaces
granted to the command, since a list names no space to ask about.

A request to control a space the caller reads but does not control is refused,
naming who coordinates that space, such as "space 12 is outside this space's
scope; space 4 coordinates it".

### What a request needs

Each request declares one need of the space it targets:

- to read it, which the read question answers;
- to read what only a caller that controls the space reads, such as its
  agent's updates;
- to change it, which the control question answers;
- to act for the caller's own space only, such as reporting its agent's state;
- to act on a space below the caller's own, never its own, such as stopping,
  restarting or removing it.

A reading need also says whether the request records something on the way,
such as marking alerts read or handing out a login. A read-only scope sends
only a request that records nothing, so that follows from the need.

One pure decision answers every need from the caller's stances, where the
space lies for it, whether the space is the caller's own, and whether the
caller's space reads its worktree. A request that only reads takes a space
whose worktree the caller's space reads, and a change of that space is
refused. The decision also words each refusal. The user's scope confines
no request, so the user meets every need for every space.

`shoal status`, `view`, `log` and `list`, and the lookup of a workspace that
they and other commands make, need a read. So do the reads of a space's work: its
diff, conflicts, changes and checkpoints, its linked and watched items, and
what its demos show. So do the reads of what it holds: its threads, reviews,
attached files and agent sessions. A request that changes the space needs
control, such as linking or watching an item, restoring a checkpoint, and
opening a demo or typing into one. `shoal read` and `start --read` ask the
read question of the worktrees they read. `files add --from` needs a read of
its source and control of the space it adds to.

### Listing what meets a need

One operation lists the spaces that meet a need: the subtrees the caller
takes for the need's question, this machine's spaces within them, and the
spaces whose worktrees its space reads. Lists, pickers, the hub's view of
other machines, alert routing and the log check all ask it, and the hub
keeps the other machines' spaces below those subtrees. A list thus shows the
spaces a request takes, every space for the user. A list of spaces also shows the task spaces of the
CI jobs run for the spaces it lists.

### Reaching a worktree

A worktree lies in no subtree, so the same keys answer for it through the
spaces with [access](spaces.md#worktree-access) to it. A caller reads a
worktree when it reads any space with access to it. It controls the
worktree, which write access and holds need, when it controls a space with
write access to it. A worktree no space has access to lies outside every
subtree, so the keys alone answer for it.

A caller gives a space access to a worktree when it controls that space and
reads the worktree for read access without a hold, or controls the
worktree for write access or a hold. A space with write access thus passes
it to any space it controls without asking the worktree's other spaces, and
access passed on is never wider than the caller's own. `shoal read` gives
read access by this rule.

Proposed, for `shoal worktree rm` (#4377): removing a worktree for every
space needs control of each space that holds it, and is otherwise refused
naming the others.

Under `"propose"`, an approval to read or control a worktree binds the
worktree's ID, and one to remove it binds each holder's. One pure decision
answers each question from the worktree's accesses, where each of those
spaces lies for the caller, the caller's grants and the two keys.

A parent caps each key as it caps every key, so a child of a space that
reaches only its subtree never reaches further. Space 0's `root` mode holds
both keys at `"direct"`, and so does `orchestrate`.

### Where the checks run

The daemon checks every request it receives, so a protocol client cannot step
around the CLI. The CLI asks the daemon before what a command does itself, such
as writing the config. The two thus never disagree.

`shoal queue start` of this machine's entry and `shoal run --now` ask for
their approval after the daemon's scope check, so an out-of-reach target
raises no request. A command whose CLI asks for the approval first, such as
`shoal start --now` and `shoal resume --now`, asks before that check.

The caller's machine keeps the approval requests for its actions, including
[actions on other machines](hub.md#vouching-for-callers). For a start of a
pooled space or another machine's queue entry, the CLI asks its own daemon
first and sends the request with the grant.

Config sets permissions, so a scoped process edits it key by key. It sets a
permission only to a value it holds, as it gives one with `--permission`.
Replacing the file could drop a narrowing, so that stays the user's. A
configure agent writes the file through `config set`, so each of its writes
follows `admin`, and starting one asks for nothing.

Forge writes these keys allow go out as the agent account, so the forge shows
who made them.

## Proposals

### Why agents propose

In a shared repository, other people see everything an agent opens. The
`issue_open` and `pr_open` permissions can thus make a scoped `issue open` or
`pr open` propose instead of open. Unscoped callers always open. Other agent
writes, such as comments, edits and closing, stay direct.

### What a proposal records

A proposal is an approval request. Its record carries the command's options
with their defaults resolved, the workspace, branch, commit and agent. Copies
of its attachments wait in its repository directory until no pending proposal
uses them, and a move of that directory carries them over.

The command reports the proposal and exits 0. The agent goes on with its work
and hears the decision as a message. A decided proposal is deleted, since the
message carries the outcome.

### Who approves a proposal

A proposal goes up the tree like any request. Publishing to a forge other
people see is the review the setting asks for. A space above thus approves a
proposal only where its own permission for it is `"direct"`. It could then
publish the item itself, so reviewing a child's is within what it may do.

A space above without that permission denies the proposal, with a reason or as
a duplicate, or passes it up. A duplicate only adds a finding to an existing
issue or proposal, so it opens nothing.

The decider may replace the title and body. The daemon then opens the item as
the agent account, through the same path `issue open` and `pr open` use, and
records and links it.

### Issue proposals belong to the repository

An issue proposal belongs to the repository, not to the space that made it,
since agents file follow-ups just before `done`. Once the space is gone, the
issue opens through the repository's checkout and agent account.

Shoal keeps the requested [issue blockers](progress.md#issue-blockers) with
the proposal. Two requests with different blockers need separate decisions.
The approval list, picker and prompt show the proposed numbers and URLs.
After approval, Shoal resolves the numbers in the issue's repository and
records the blockers once the issue and its duplicate comments are complete.
A failure warns the approver and the proposing agent. The issue stays open.

### PR proposals

A PR proposal binds the branch and its commit, as a merge request does. The
push still happens unless the `push` permission holds it back. A renamed
branch or another commit, locally or where the push went, outdates the
proposal. Shoal checks this at approval and when the agent proposes again.

### Label proposals

Every issue and PR of a repository can carry its labels, and the user filters
and configures by them, so a change to a label reaches beyond the space that
asks for it. The `labels` key governs creating, renaming, editing and
deleting them,
apart from `api_writes`, which binds raw requests. It proposes by default,
since a coordinator can judge a label, and the `orchestrate` mode, which acts
for the user, makes changes directly.

A label proposal follows issue and PR proposals rather than permitted actions.
The approver may adjust the name, color and description, which a rerun of
the same command could not carry, and approval makes the change at once.
The proposal binds the repository and the label it targets as the forge
listed it, with its ID. Approval checks both again before it writes. A label
that changed or a name taken since outdates the proposal rather than change a
label the approver never saw. A label already as the change leaves it
approves the proposal without a write, since an earlier approval may have
written it before its decision was stored. Approval plans the approver's
edits as a proposal is planned, so the forge refuses a bad edit before
anything is stored. It then stores them before the write, so a retry makes
the same change. The proposal belongs to its space, since its
agent waits for the result, and goes with the space.

Deleting a label removes it from closed items too, which no count shows, so a
deletion is confirmed rather than adjusted. The CLI asks the user, or takes
`--yes`, only where the caller deletes directly. A proposal binds the plan the
agent's command made, its label and its counts of open issues and PRs, and the
approval is that plan's confirmation. The daemon reads both again before the
delete and outdates the proposal when either differs, rather than delete a
label whose reach the approver never saw. It never finds a refused deletion
made, since a label that went may have been deleted by someone else.

## Pushes

### Why pushes are held

A proposed PR still publishes its branch, and agents also push with plain Git.
A `push` permission of `"propose"` thus holds a scoped caller's pushes to the
hosts of the workspace repository's remotes. `"deny"` refuses them, for repositories that
should get no agent push, and records nothing. Unscoped callers always push.

### What a push request binds

A push request binds exactly what the push changes: the remote, its push URL
where it has several, the ref and the object. A forced push or a deletion also
binds what it replaces. Approval thus cannot push something its decider did
not see. A newer push to the same ref outdates the request, and so does a
moved branch at approval.

A push of the workspace's branch also binds that branch, since a remote's
push refspec may publish it under another name, as one to a fork PR's head
does. A renamed branch, or one the workspace gives way to, outdates the
request, whatever ref it names.

A new PR whose push is held becomes one PR proposal that carries the push,
whatever `pr_open` says. The PR cannot open first, so one approval pushes and
opens.

### Plain `git push`

Shoal holds plain `git push` by rewriting the agent's push URLs to a Shoal
remote helper. The rewrites sit in a system Git config file that Shoal writes
for the launch and names in the agent's `GIT_CONFIG_SYSTEM`. That file then
includes the system file Git would read without it: the one the agent's
environment names, with the space's and the agent's configured variables, or
that of the Git its `PATH` finds. It includes none where that environment turns
the system file off. Shoal sets the gate after those variables, so none of
them removes it.

The gate records `GIT_CONFIG_SYSTEM` and `GIT_CONFIG_NOSYSTEM` as they were.
Where it gives way, it restores them, except where a command sets one of its
own. An enclosing agent's gate gives way first in a nested launch, so the
launch's own variables replace what it recorded.

The helper asks the daemon about each ref. It reads the refs where the push
goes, after the user's push rewrites, since those decide what the push changes.
Git applies no fetch rewrite to a push rewrite's result, so the helper reads
that URL past them, with a rule that maps the whole URL to itself. A fetch
rewrite of exactly that URL still applies to the read, since Git reads that
rule last.

The rewrite covers each remote's URL and every repository on its host, in that
URL's own form and in the HTTPS and SSH forms forges serve. The rewrites are
fixed at launch, so they cannot follow remotes. A remote added later, by Shoal
for a fork or by hand, thus reaches the helper too, and a push to it waits for
the same approval. A remote given by a path covers only that path.

Git takes the longest matching prefix, and of equally long ones the first
configured. Git reads the system file first, so Shoal's rewrites come first.
Shoal restates the prefix of each push rewrite the user configured on such a
host. A push to a URL that starts with or equals that prefix thus reaches the
helper with its URL unchanged. The user's rewrite applies once, when the helper
pushes without Shoal's file, so the push goes where it would without Shoal.

Shoal chose the system file over the `GIT_CONFIG_COUNT` settings that carry
the agent Git profile. Git reads those last, so a user's rewrite with an equally
long prefix would win over Shoal's.

The gate thus covers every push to a URL on the host of a remote the repository
had at launch, in the forms above, and to each push URL configured then. It
does not cover a push to another host, or to a remote added later with its own
push URL. Git rewrites a push URL only through `insteadOf`, which would rewrite
fetches from the host too, so a host-wide rule would break them.

Shoal chose the rewrite over a pre-push hook for two reasons. `--no-verify`
skips hooks, and a Shoal hook would replace the repository's own. Like scope,
the rewrite stops accidents, not a process that clears its Git settings or
names another system file.

A push URL that a fetch URL starts with cannot be rewritten without breaking
fetches. The agent's launch refuses it rather than leave those pushes unheld.

### Approval runs the push

Approval runs the push without the agent, with the agent's Git profile, as
`pr open`'s push does. The end of that operation decides the request. Nothing,
the gate included, decides, withdraws or replaces a request while its push
runs, since the push lands regardless. Pushes Shoal authorized itself run
without the rewrites.

A push that another party's approval starts takes its request off the gate,
which no longer decides it, so a failed push leaves the request to the user.

#### The recorded push

An approved push is one of `shoal-links`'
[operation records](daemon.md#operations-recorded-in-the-store). It keeps the
workspace, the request's key and the push the approval binds: its remote,
destination, commit and lease. Every attempt pushes that push, whatever the
workspace's branch has become, so an approval never carries over to another
push. The request names the operation that carries the push out while the
record exists. The write that ends the record concludes a decided request, or
leaves any other to its decider again.

The daemon records `pushing` before the worker pushes, and `deciding` before
the daemon decides the request, which opens a proposed PR. The worker first
reads the destination on the remote. Where the remote has the approved
commit there, or for a deletion no ref, the push landed and the worker sends
nothing. Otherwise it pushes and reads the remote again when the push fails,
since a remote can accept a push whose answer never arrives. A push of a
moved destination fails without that commit, and so does its lease.

Both steps are safe to repeat. The registry thus
[replaces a worker](daemon.md#replacing-a-lost-worker) that exits before the
push ends, under the same operation ID, and the daemon answers the
replacement's first report from the recorded state. A report from a replaced
worker no longer matches the record and changes nothing. A restarted daemon
starts a new operation for each push an earlier run left, which the request
then names. The decision of a request repeats safely: opening the PR links an
open one before it opens one, and keeps the PR it posted on the request.

The remote accepting the push is the point of no return. A cancel during the
push is recorded and interrupts the worker. A push that landed meanwhile
goes on to decide the request. Otherwise the push ends as cancelled and the
request waits for its decider again. A worker that starts after the cancel,
as a replacement or after a restart, only reads the remote. If that read
fails, the push fails and says that the remote's state is unknown. Approving
the request again reads the remote before pushing. A cancel once the push
landed changes nothing.

`crates/shoal-links/specs/approved_pushes.qnt` models the push: its steps,
cancels, restarts, replaced workers, late reports and a remote that moves.
Its invariants approve a request only for a push that landed, and keep the
request naming a push exactly while its record exists.

### Merges and reverts

A scoped `merge` is an approval request bound to the branch and its HEAD,
unless the caller's `merge` and `push` permissions are both `"direct"`. A
merge may push the default branch, so `push` governs it too. A scoped
`unmerge` is a request bound to the merge it undoes. Approval lets the agent's
retry merge that commit, or undo that merge, once, through the normal checks.
It thus replaces only the user typing the command.

A forge's `pr revert` opens its PR and pushes at once. A scoped caller thus
reverts through the forge only where both `pr_open` and `push` are
`"direct"`.

## Resource approvals

A configured resource may require approval for a scoped acquisition. The
daemon persists the request with the caller's reason and the effective
allocation settings. Approval binds those settings, so changed settings need a
new request. It never overrides capacity, scope or simulator cleanup rules,
and a pending request takes no capacity.

Resources are not permissions, so a resource grant is the only measure of what
a space may hand on. A space approves a request below it only where it holds an
approved grant with the same target and settings, or holds
[`decide`](#deciding-for-others). Otherwise it denies the request or passes it
up, and space 0, the user, decides at the top.

The decision reaches the requesting workspace's agents as a message, so they
need not poll. Requests and grants survive a restart and a failed removal, and
go with a successful removal. A malformed record blocks only the lookups that
select it, never access through other records.
