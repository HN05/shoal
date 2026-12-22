# Spaces

This file covers `shoal-spaces`' workspaces and the tree of spaces: launches
and creation, the tree, stacking, adoption, workspaces at a commit, copies,
refresh, conversion and numbers. [Workspaces](../reference/workspaces.md),
[Child workspaces](../reference/create.md),
[Agent queue](../reference/queue.md#launch-a-new-workspace) and
[Give a chat a worktree](../reference/chats.md#give-a-chat-a-worktree)
say what each command does; this file gives the reasons.

## Spaces

### One name for both kinds

The user reads a workspace and a chat by their names and selects both by
number or ID. What applies to both is therefore named for the space, and the
flag that selects one is `--space`.

Each space owns its labels from the transaction that creates it. A
queued start keeps the labels on its launch. Moves and restores carry
the space's labels and the worktree's separate labels. The removal
record keeps the worktree labels with its checkpoint. The creation
transaction restores them when both IDs match. A parent, issue,
repository or machine supplies none of them.

The space's machine checks the name, labels, priority and
[blocker changes](progress.md#editing-space-blockers) before committing
them in one transaction. It reads a local caller's priority in that transaction.
For a remote caller, the caller's machine vouches for the priority. An
omitted priority keeps its current setting, including inheritance. The
[hub](hub.md#recording-a-grant) edits a pooled start's name, priority and
blockers together until a machine claims it.

### Numbers

Each space has a number: the smallest that no other space holds when it is
recorded. One sequence covers every repository and every machine of a network, as
[Space numbers](hub.md#space-numbers) says. The number thus stays short to
type and read.

The number lasts as long as the space. It survives renames and stops, and the
space's removal frees it.

Every argument that takes a space selects it by number or ID. One resolver in
the daemon and one in the client read them. The client refuses text that is
neither before it asks the daemon. An issue or PR URL in its place selects the
space whose own work the item is, which the client resolves to an ID through
the daemon's item lookup, as [Targets](cli.md#targets) says.

A name is a label people read. It never selects a space, so names may repeat.

A number selects only a space that exists. A removed space is selected by
ID.

Text for people, such as a message, an alert, a refusal or the command it
suggests, names a space by its number, with its name where that reads
better. An ID is long and has to be copied by hand. Only a space without a
number is named by its ID: a removed one, which `shoal restore` takes that
way, the copy a second machine holds of another machine's space, whose
number the hub lists for the owner's, and [the system
space](#the-system-space).

`--add-blocker` is the exception, since it names blockers: a bare number there
is an issue, as `shoal start` takes one.

### Hidden spaces

A space's record says whether it is hidden. Lists, the inbox, pickers and the
hub's view of every machine's spaces leave a hidden space out, through one
rule that reads the property, so no list leaves a space out by its kind, its
task or its ID. The hub's summary of a space carries the property.

Only the daemon sets the property, when it records the space: it hides space
0, the system space and task spaces. No command or creation option sets it.

A hidden space keeps its number, and selection treats it as any space.
`shoal list --hidden` also shows the hidden spaces, as far as the caller
reads.

### Task spaces

A task the daemon runs for a repository, such as a
[seed build](repositories.md#seed-builds) or a waiting
[CI job](runner.md#a-job-keeps-one-space), gets a space of its own while it
waits or runs. `shoal queue` then shows the task with a number, which
`queue start` and `queue cancel` take as they take any space's.

A task space has a repository, a name and a number, and no worktree, agent,
work or children. It records its task, a closed type, as what it has instead
of a worktree. A workspace cannot record one. Code asks a space whether it has
a task, as it asks whether it has a worktree, so no new kind branches the code.

The daemon records the space before it queues the task, and the queue entry
names it. The space goes when the task ends, fails, is stopped or is
cancelled, which frees its number. A task that queues again gets a new space.
A restart forgets queued seed builds, while a waiting CI job's entry and a
running one's claim stay in the store. So startup removes every task space
that neither a queue entry nor a claim names before it serves a request.
Cleanup keeps a task space, since only its task's end removes it.

A CI job's claim takes its task space for the job's workspace, which keeps
the space's ID, number and name. A claim that gives way before the job runs
removes the worktree and gives the space back to the job as its task space,
as a [conversion](#conversion) keeps a space whose worktree goes. A job that
needs no worktree, as
[A job runs in a disposable space](runner.md#a-job-runs-in-a-disposable-space)
says, runs in its task space instead, which stays a task space. Its claim
shows the space, so `shoal list` lists it below the first space its run is
for, as it lists a job's workspace. A claim that gives way hides it again.

A task space owns nothing the task works in. A seed build's space never owns
the seed worktree or its snapshot, so removing it leaves both.

Only `shoal status` and `shoal log` read a task space, and `shoal queue`
acts on its entry. While a CI job's claim names the space, `shoal stop` and
`shoal rm` act on it too, as on a job's workspace, and so does the start of
the job's runner. Every other request refuses it, naming its task, wherever
it names the space. Selection refuses a task's space unless a claim names it,
and the request's check refuses a claimed one for any other request. The
selector resolver takes a claimed task space, which its claim shows, as any
space. It refuses a hidden one in every set, relation and selector but one:
a status of that space's number alone, which prints a task line with the
state of the queue entry or build that names the space. The log and
the queue's lookup of an entry resolve the space through the one lookup that
takes it. No space takes it as its parent. The daemon records it
[hidden](#hidden-spaces). It sits below [the system
space](#the-system-space), as the machine's own work.

A seed build's task space stays on its machine and never enters the hub's
pool. On a machine joined to a hub, a waiting CI job's space waits in the
hub's pool until a machine claims the job, as
[The hub pools the jobs](runner.md#the-hub-pools-the-jobs) says. The hub
numbers a task space as any space and lists it with its task.

## The tree of spaces

### One parent link

Spaces form one tree through one parent link, a record each space keeps of
its parent. It records a workspace created below another and a chat opened
below one alike.

Every space but space 0 has one parent, never a space below it. A top-level
space links to space 0. The store requires each space except space 0 to
reference its own parent link. The link in turn goes with the child and
names the parent by ID, since the parent may run on another machine.

[Reparenting](#reparenting) says how a space moves below another parent.
Any other parent is a ready workspace or a chat
of the space's own repository, a chat without a repository, or the system
space. Shoal refuses a child in another repository, so spaces of several
repositories share a parent only in a chat without one, in space 0, or in the
system space.

### Where a new space goes

A new space goes below its caller's space, or below the space `--parent`
names, which the caller's scope must reach. The user's terminal outside any
space acts at space 0, and triggers start spaces as the user, so their spaces
are top-level. `--parent 0` names space 0, so a caller whose scope reaches it
creates a top-level space. A start that reopens an existing workspace leaves
it where it is.

The work the machine starts by itself, which no party asks for, goes below
[the system space](#the-system-space) instead: a CI job's space and a
seed build's task space. One placement function answers where such work goes.
Trigger agents, local reviews and every start a user or agent asks for go
where the rule above puts them.

### Restoring a space

A restore checks a chosen parent as a [reparent](#reparenting) checks its
destination. The restore records the parent when it opens the space, so the
space starts under the chosen coordinator. Only a restore that uses the
recorded parent can fall back to space 0. [Permissions](permissions.md#scope)
covers who can choose a parent.

### Reparenting

`shoal reparent` moves a space, with the spaces below it, below another
space, or to the top level with space 0 as the parent. The new parent is any
space a new child could go below, as [One parent link](#one-parent-link)
says, never the space itself or one below it. The machine's own work stays
below the system space. The space keeps its ID, number, branch, base, PR,
links, threads, files and agents. The base stays because it is separate from
the parent, as [Stacks](#stacks) says; `shoal branch base set` changes it.

A removal or a move that holds the space, its old parent or its new parent
refuses the change. A removal that listed the spaces below one of them would
otherwise miss the space or take it. Moving a space up one level refuses
through the same removal check.

The parent link records the change, whose `parent_changed` entry the log
shows. The same write records:

- the alert to the space's agent, and the alerts to the coordinators it
  leaves and gains, each once. The party that asked for the change hears
  nothing. A coordinator's refusal is only logged.
- the work of passing on the moved spaces' requests, which reads
  permissions and the spaces above on other machines, so it runs after the
  commit. A later move of the space replaces it. Work that cannot read the
  hub or reach a machine keeps the record and runs again after a growing
  delay, from the daemon's start too. A later move whose work is also
  kept runs it at once and starts the delay over.

The work then passes on the requests:

- The pending approval requests of the moved spaces go up the tree they are
  in now, past a decider that is no longer above them. A request whose
  decider is still above them stays. Until the work runs, a decider the
  space left may still decide its requests. The write that routes one
  checks again that it waits and that the tree still puts its new decider
  above it.
- Each machine of the hub passes on the requests of its own moved spaces.
  The moved space's machine asks the hub which other machines run a space
  below it. It never goes by the tree it last learned, which may lack a
  space started since or a hidden one. When another machine runs one, the
  moved space's machine waits until the hub lists the space below its new
  parent, since each machine reads the spaces above from the hub. Then it
  passes on its own requests and asks each of those machines to pass on
  theirs. The work stays until each one has answered, so a machine that is
  offline is asked again at the next try once it is back, however long it
  was away. Nothing wakes the work when a machine reconnects, so that try
  comes up to ten minutes later. A message the hub held for it would
  expire after seven days.

Open threads keep their parties, which `shoal thread forward` changes.

Permissions follow the new parent on their own, since each check caps them by
the space above. A new parent on another machine of the network is judged as that
machine last reported it, as a start below it is. The request goes to the
machine that runs the space.

### Space 0

Space 0 is the root of the tree and stands for the user, as root does on
Linux. Every machine records it under the same ID and the number 0, without
a repository, in the built-in `root` mode. That mode holds every permission
at `direct`, and config cannot change it, so every request has a party that
can decide it and the user cannot lock themselves out.

Space 0 holds no work of its own. It is [hidden](#hidden-spaces), and
`shoal list --hidden` shows it to a caller that reads every space,
working in `root_dir`. `shoal status` shows no row for it, only `--parent`
selects it, and as a [built-in space](#built-in-spaces) cleanup, removal,
moves and conversions never reach it. A space restored where its parent is
gone goes below it.

A request without a scope token comes from the user, and acts as the root,
the caller at space 0. Its scope and permissions come from space 0 as any
caller's come from its space: its scope reaches every space, and its `root` mode holds every
permission at `direct`. What the user does that no space's process does, such
as confirming on a terminal or managing the network's machines, the daemon asks
of the root by name.

Records still name the user as a party apart from the spaces. The daemon
writes space 0's ID where a column names the user as a party, and reads it
back as the user.

Everything a space sends up goes to the nearest party above it that takes
it, and that walk ends at space 0. The user's inbox and alerts show what
reaches space 0.

Every space has one record of the `spaces` kind, with what every space
has. A `workspaces` record extends it with its worktree, as
[Spaces](daemon.md#spaces) in the daemon's design says. A conversion keeps
the space's record. Removing it removes the space with what each record and
table of spaces holds for it.

### The system space

The system space holds the work the machine starts by itself, so that work
sits apart from the user's part of the tree and runs with no permissions.
Every machine records it below space 0 under one fixed ID, beside space 0's,
without a number, repository, worktree or agent. It is
[hidden](#hidden-spaces), and `shoal list --hidden` shows it, with the spaces
below it, to a caller whose scope reaches every space.

It runs in the built-in `system` mode, which config cannot change.
[The machine's own work](permissions.md#the-machines-own-work) says how that
mode leaves every space below it without permissions or approvals.

The machine's own work starts no spaces: a space below the system space
takes no children, on its machine or another, so none escapes its
restrictions. It runs no hooks and starts no demos either: a PR's worktree
config could name their commands, which the daemon runs as the user.

Each process of that work acts as its space. A job's steps carry its
workspace's scope token. A seed build's steps carry the token of its task
space, which lasts as long as that space, and the state directory of the
daemon that issued it.

The system space has no agent, so what its children send up, such as a
failed seed build's alert or a cut-off job's rerun notice, goes on to space
0. The user's scope reaches it and its children through the tree, as it
reaches every space.

Each machine of a network records it under the same ID and never reports it to
the hub as one of its spaces. A child's summary names the system space as its
parent and its own machine as where it runs.

### Built-in spaces

Space 0 and the system space are the built-in spaces: Shoal records both
itself on every machine, and neither holds work of its own. One check for a
built-in space keeps every request from taking either as its target, so
selection, cleanup, removal, moves, conversions and restores leave both
alone. A list of every chat or every space leaves them out the same way, so
no operation over all spaces reaches them.

### Walks

Every reader of the tree takes one walk up or one walk down the parent link,
with no branch on kind. The store offers both walks, as
[Composition](daemon.md#composition) says.

A walk up for a coordinator asks each space whether it has an agent that acts
now: one that runs, or one whose restore waits in the queue. Space 0 always
counts as having one, so the walk always ends at a party. A space that this
machine does not have ends it too, and the event goes on to that space's
machine, as [Hub](hub.md) says.

### An agent of its own

A space has an agent of its own while one runs, is recorded, waits in the agent
queue or is saved for `shoal resume`. An agent Shoal did not launch counts while
it reports its turn state. One rule decides this for every space, whatever its
kind. A stopped space thus keeps an agent of its own. A space whose agent was
discarded has none, until another starts there.

### Scope through the tree

A space's process reads and controls its space and every space below it.
Space 0's, the root's, reads and controls every space. Beyond its subtree,
the [`read_any_space`](permissions.md#reaching-any-space) permission decides
what it reads, and `control_any_space` what it controls. One decision answers
both questions for every check, here and on the machine that owns a space.

A list shows every space the caller reads, its own subtree first, and marks
those it controls. A picker offers the spaces the command may act on: those
the caller reads for a command that only reads, and those it controls for
any other. The inbox, and the activity of the spaces below that reaches a
coordinator, stay with the spaces it controls.

The CLI resolves a scoped command without a target, a workspace's or a
chat's, to its own space, whatever directory it runs in. An agent names a
space below, such as a child it opened, by its selector. Agent hooks always
report for the agent's own space.

[Scope](permissions.md#scope) says what a scope allows.

### Coordinators

A space's coordinator is the nearest party above it with an agent, whatever
its kind, or else space 0, the user. One operation queues a message for it.

The events about the space that go up become the coordinator's messages, as
[Coordinators](../reference/create.md#coordinators) lists. Space 0 takes
only those for the user, and takes what the coordinator could not, such as
an event while its messages are full.

Events that a process causes in a child without an agent of its own are the
coordinator's own work, since it acts there. They go on to the party above
the coordinator.

The coordinator answers the threads opened below it, or forwards them up. It
may stop, restart, resume and convert the spaces below it and discard their
stopped work, since only it knows whether a child's agent still has work.

The coordinator resumes a stopped agent, whoever stopped it: the user, Shoal or
a crash. A workspace's agent goes through the queue, which starts it detached.
A chat's starts in a background place, as the coordinator starts chats.

The coordinator confirms, as the user does, that an execution Shoal cannot
prove ended did end. The check of a survivor's birth identity still keeps
unknown ownership from authorizing a kill.

Every such check asks whether the caller's scope reaches the target. A refusal
names the space outside it.

### Alerts in the spaces' writes

A change to the spaces records the alerts it causes in its own transaction,
so a failed write leaves no alert and a stop after the commit loses none.
An alert for a space's agent queues as the agent's message, with the wake
its kind or its writer chooses. One that goes up the tree routes through
`Alerting`, as coordination routes its own, by the agents that ran here as
the write began and the conversions the write reads. These alerts commit
with their change:

- a space's [blocked notice](progress.md#editing-space-blockers), and the
  agent's notice of blockers that moved or went, or that a coordinator or the
  space's issue dependencies changed;
- the end of a reader's access to a worktree that a removal or conversion
  takes;
- the notice that the user's prompt dropped a turn's alert mark;
- a [reparent](#reparenting)'s alerts.

A notice of an outside result follows that result, such as a final message
that failed to send.

### Activity of the spaces below

The parent's agent, a workspace's or a chat's, receives the issue and PR
activity of the spaces below it that have no agent of their own, and of theirs
in turn. Each update names its space. It arrives through the same cursors,
deliveries and acknowledgements as the parent's own.

A child's [agent of its own](#an-agent-of-its-own) takes over its subtree, and
receives what arrived once it next runs. A stopped child thus keeps its
activity, and one whose agent was discarded hands it to the parent.

The coordinator still hears, as one line, when such a child's assigned PR
merges or closes unmerged. It acts on the state of its children's work, and a
ready mark alone would leave it believing the PR still waits. Only the end of
the PR goes up: comments, reviews and CI results are the child's agent's to
act on. The user sees the PR's end on the forge, so space 0 takes none.
The poll that first sees the end records the line in the transaction that
records the end, for a coordinator on this machine or as an event in the
hub's outbox for one on another. A later poll thus never passes an end whose
line a stopped daemon lost.

### Stops

Stopping a space stops the spaces below it, workspaces and chats, since their
agents work for it. `--skip-children` stops only the space.

### Approvals

Approval requests go up the tree, since each space knows best what its
children need. A request that a permission governs goes to the nearest party
above with an agent, of either kind, that holds that permission at `direct`.
Any other request goes to the nearest party above with an agent. Space 0 holds
every permission at `direct`, so the user decides what no space above can.
A request that a space without an agent of its own makes comes from its
coordinator, which acts there, so it goes to the parties above that
coordinator.

A parent space approves a request that a permission governs where its own
value for that permission is `direct`. It approves anything else only where it
holds an approved grant for it, and it approves a hold on its child. Otherwise
it denies the request or passes it up. A parent on another machine holds its
grants there. The requester's machine records the request and its decision,
so to approve under a grant the requester's machine asks the parent's
machine for the requests the parent made. While that machine cannot answer, the parent may still deny
the request or pass it up.

A parent whose `decide` permission is `direct` decides any request below as
the user would. It still approves a request that a permission governs only
where it holds that permission at `direct`.

A chat whose agent stops passes the requests it had not decided on to the
parties above, since it can decide no more. So does a deciding space that is
removed. Space 0 holds such a request until it passes on.

A space lists the requests it decides beside its own, whatever its kind, since
it must find them to decide them.

### A child's lifetime

A space below a parent, here or on another machine, keeps the parent from idle
and merged cleanup. Those rules would otherwise take the child's work, or stop
its agent mid-work, because the parent itself looks unused. Each child goes
through its own cleanup first, so whatever keeps a child keeps its parent too.
The parent's idle timer starts once its last child is gone. The parent's
completion cleanup follows its own rules.

A child never outlives its parent. To keep a child, move it elsewhere in the
tree first with [`shoal reparent`](#reparenting). Every removal of a parent,
manual or unattended, first removes the spaces below it, deepest first, whatever their
work, holds or threads. It takes the shared [removal path](cleanup.md#removal),
which keeps a checkpoint and the branch of each workspace, and a record of
each chat, but of no disposable space. A child that cannot go retains the
parent. The journal and the removal's output name the children it took.

While a parent's completion with cleanup stands at its HEAD, the spaces below
it go too after the grace period, whatever their own work. Their own
keep-reasons, or a space still below them, keep them, as
[A parent's completion](../reference/create.md#a-parents-completion) lists. A
child's own `done` follows the usual rules.

The parent owns its children, so its processes may remove and hold them. They
remove a space with the user's hold on it or below it only as their
`user_holds` permission allows, as [Creating and removing
spaces](permissions.md#creating-and-removing-spaces) says.

### Subagents in a child

A subagent may work in a child's directory instead of an agent of the child's
own. The child then has no agent of its own, so its activity reaches the
parent. The subagent reports to the parent directly, and Shoal need not relay
that supervision.

Shoal does not track those subagents. Their hooks report under the
coordinator's scope from its directory, so Shoal cannot tell which child a
subagent works in.

A space without an agent of its own, a workspace or a chat, is therefore its
coordinator's work. It lists as `parent working` while the coordinator's agent
works. Idle cleanup keeps it while that agent runs, in any turn state, since
subagents may outlast a turn and a coordinator may wait for the user
mid-delegation.

Claude Code's worktree hooks make the worktree it creates for a subagent such a
child. Its isolation thus needs no worktree that Shoal does not own.

A subagent inherits its agent's scope, and under Codex its instructions and
directory. A `SubagentStart` hook therefore names the workspace the subagent
works in. Without that hook, a Codex subagent finishes its agent's assignment,
as the instructions say. [Subagents in a
child](../reference/create.md#subagents-in-a-child) says what the hooks do.

## Launches

### One request for every start

Every start goes through one request, `Launch`, whoever makes it. It starts a
new space or an existing workspace's agent. An app thus needs no configuration
of its own to start an agent as the CLI does.

A launch carries what `shoal start` takes, as its command line gave it. Another
command's start adds what only it has, such as the workspace and mode that
`review request` gives its reviewer. The daemon records a client's launch as
`manual`, and names the source of a launch it makes itself. A launch it sends
to another joined machine carries its source there, as
[What a launch carries](hub.md#what-a-launch-carries) says. The agent's queue
entry carries the source to the agent's start, and the journal records it
there.

Each dialogue round, independent check and launch starts with the same
argument decision. The daemon refuses conflicts before it requests a reviewer
or chooses a machine. A positional number names an issue unless `--branch`,
`--issue`, `--pr` or `--ci` makes it a repository. Chats and workspaces use
that decision. A CI run can then supply a branch or PR and keep its link.

The daemon alone decides what the launch leaves out, with the steps in
`shoal-core`:

- the mode, which says whether the space has a repository and a worktree;
- the repository, from what the launch names, from what its issue or link
  belongs to, or from the checkout or worktree it was made in;
- the branch, from a PR, a branch link, the typed name or earlier work on its
  issue.

The launch then queues the agent of the workspace `--in` names, or of the
workspace that has the branch. `QueueAgent` queues an existing workspace's
agent the same way, on the workspace's issue. Otherwise the launch starts a new
space. One settling step places it: its repository, or none, the issue it
starts on, and the worktree it asks for. A mode with a worktree asks for one
only once the launch names a branch or issue to start it on, so its space
starts without one and its agent adds one once it knows the work.

Every launch answers with the space it started in, as it created or found it,
and how it started the agent there. A caller thus reads the space without
asking what it has. A background place's worker reports only where the place runs.

A check may defer to another machine. Locally, checks and launches select
named spaces, resolve the CI run and check the arguments against the kind of space
the chosen mode defines. A launch takes carried inputs before selecting spaces and
inherits the parent's repository when applicable before reading the run.
A check verifies the repository and caller's permissions even when the mode
remains open. It checks only what all modes share in that case. Only a
launch requires a definite mode and checks machine admission.

### Settling a start

Before `shoal start` sends its request, the daemon settles
the launch with them in a dialogue. Each round sends the launch with the
answers so far. The daemon runs the start's steps on it and answers with the
first refusal, else what it leaves open, else the settled start. It keeps
nothing between rounds, so a round goes through the hub as any request does.

An open choice is one of a closed set of kinds, with its options, the default
first:

- the workspace a bare `--in` or `--copy` names, or the space whose session
  `--fork` forks, where the caller's own space gives none;
- a repository the launch names that none registered is, to register;
- the repository, among this machine's and then the origins only other
  machines of the network register, each with its machine, or only those of the
  machine `--machine` names;
- the issue, PR or CI run the launch asks for without naming it, or the
  mode;
- what a new workspace starts from, and the name of a creation's new branch;
- the agent, where no default names one;
- the stopped agent of the workspace the start goes into, which the caller
  resumes or the start replaces.

The steps run in one order. What the arguments refuse comes first, a
repository they name included. The spaces the start copies, starts in or
forks from come next, since its repository and settings otherwise follow from
them. The start's repository follows, as a value every machine reads alike:
the one its arguments, those spaces, its parent or its directory give, else
one the caller picks. A start needs one unless its arguments need none and
its mode starts without one. The machine the start goes to comes next, by the
rules of [Placement](hub.md#placement). What its settings refuse or leave
open comes last, the mode before the choices it decides, such as a new
workspace's source. A picker thus never asks for what would be refused
whatever it picks. A refusal that depends on the pick, such as a copy in a
mode the copied workspace's repository defines as a chat, follows it.

A start whose mode alone decides whether it needs a repository asks for the
mode before the repository. That is a start of an agent that found no
repository, names no mode, takes none from an item's labels, and
whose arguments call for no repository, as a bare `shoal start` outside a
checkout. Its caller's machine offers the modes that fit, the usual mode
first, from the config of the machine `--machine` names, else its own global
and shared config. A mode only a repository's config defines is thus not
offered; `--mode` or a named repository reaches it. The picked mode goes into
the launch as a named one, so the repository step asks for a repository only
where that mode has one, and the machine the start goes to refuses a mode it
does not define, as it does for `--mode`. Placement does not choose a
machine by its modes. A caller that does not pick takes the default mode,
which needs a repository.

A start the hub places asks for its mode before placement, where the caller
picks and nothing else settles the mode: it names none, takes none from a
setup, and picks no item whose labels could. The hub answers with each mode,
by its name, that a machine fitting the start could run it in, among those
its policy may choose, which under `local` is the caller's alone: those the
item's labels select there, else every mode that fits. The caller picks
among them, the usual mode first, even where only one is offered, and the
picked mode goes into the launch as a named one. Placement then weighs the
mode the start runs in, as [Policies](hub.md#policies) says. Where the hub
cannot be asked or offers none, the machine the start goes to asks after
placement instead.

The caller's machine runs the steps up to the machine the start goes to.
Where that is another machine, it forwards every later step there through
the hub, with the repository by its origin, so that machine settles the
start as if it had been started there. That machine never looks for a
repository of its own. A start the policy places answers its round with the
machine it chose, which the caller names in its later rounds, so the start
settles on one machine throughout. The settled start names the machine that
settled it, which the launch the caller sends then names.

The caller says what it answers: nothing without a terminal, prompts on a
terminal without a picker, and every choice on one with a picker. Where it
answers nothing, the daemon takes the default, or refuses where there is none,
naming the flag that gives it, such as `--repo <repository>`. A start whose
caller's machine runs it may name the repository by its directory too. An
agent that no default here names stays unnamed instead, since the machine
the hub places the start on may have one. Only the user's own terminal
registers a repository.

The CLI puts each answer back into the launch, which leaves unnamed the mode
and agent the user did not pick. The machine the start goes to thus resolves
them under its own config.

The settled start also says how its caller runs the agent. Each round carries
what the caller's terminal reports: `--here` and `--focus`, whether a user is
on it, the hosts that serve it and those whose sessions it can attach to. The
daemon places the agent from those facts under the settings it settled the
start under, so the CLI reads no settings to place it. It refuses there an
agent the caller would run whose programs the caller's `PATH` lacks, the
session host's among them. An agent the daemon starts in the background needs
its programs on the daemon's own `PATH`, which its queued start runs with.

### One sequence for every new space

`shoal start` and apps start a new space through one sequence,
whatever it has. `StartWorkspace` and `StartChild` take it,
and so does a launch's new space. The sequence:

1. refuses an agent that cannot run, an issue that is not open, or a branch
   that is not a literal Git branch name, before it creates anything;
2. names the space as the launch names it, else after its issue's or PR's
   title, else after where a space without a worktree runs;
3. records the space with its repository, or none, and runs the worktree step
   where the start asks for a worktree, or reopens the workspace on the branch,
   PR head or record it names;
4. assigns the issue, removing a new space it cannot assign;
5. queues the agent the request asks for through the queue's one request, with
   its mode, model, arguments, prompt, fork, issue and the caller's place;
6. starts a workspace's preparation.

The request names an agent, mode or model only where the caller chose one. The
daemon resolves the rest under the space's settings, `agents.default` for the
agent. A named issue stays in the [first message](modes.md#system-text-and-first-message)
when the caller adds a prompt.

Only the worktree step depends on what the space has. A space without a
worktree runs in its repository's checkout, else in `root_dir`. The daemon
reads the issue the same way for every space. The worktree step adds the
worktree to the space, and preparing that worktree is the only later step that
depends on it. For a new space, the step records the space and its worktree in
one transaction.

So a launch refuses for a space without a worktree only what opens or shapes
one, such as `--branch` or `--copy`. One operation works out what holds every
launch's agent, in a new space or an existing workspace: what `--add-blocker`
names, plus [issue blockers](progress.md#issue-blockers) in an implementing
mode. A task or prompt leaves these waits unchanged. A start
with `--now` waits for neither. A space without a repository takes an issue
blocker by URL only.

The daemon records every new space before its agent runs anywhere, below where
it goes and linked to what it starts on. The caller's terminal, a background
place, the queue or an app only runs the recorded space's agent. A start that
names nothing to link thus sends no link request.

### Every start starts an agent

One rule covers a new workspace, a new chat, `--in` and `contribute`, whatever
else the start names. [Start an agent](../reference/agents.md#start-an-agent)
says which agent starts. The daemon applies the default and the refusal, so a
start from any client follows the rule.

A space is thus the user or an agent. A worktree without an agent of its own
is one a space holds, which `shoal worktree add` adds. An agent whose work
needs another PR starts a child or adds a worktree instead of switching
branches or creating worktrees Shoal does not own.

### A workspace's own agent

`--in` starts the agent of an existing workspace, in a mode that opens a
worktree. A mode without one starts a new space instead, which reads the
workspace with `--read`, as [Readers](#readers) says. A workspace has one
editing agent, its own.

The queue uses the workspace's assigned issue as the subject only when
the launch supplies no item, prompt or agent arguments.

The daemon keeps that agent one. It refuses to queue a launch in an existing
workspace while that workspace's agent runs, waits in the queue or is stopped
awaiting `shoal resume`. The CLI, coordinators and apps thus get one answer.
A start on a terminal asks instead of refusing, since the user is there to
choose.

A last session gives way, since its agent ended on its own. A stopped or
asleep agent gives way only to a start with `--replace`. That start discards
it through the operation `shoal restore --discard-agent` runs, so replacing
needs the right to discard. A running agent never gives way, so a start never
cuts off a live turn.

### Fresh or forked agents

`shoal start --fork` gives a child the parent's agent from a fork of its
session, so the parent need not restate what it learned. [Fork the parent's
agent](../reference/create.md#fork-the-parents-agent) says which session it
forks.

A fork of the same model reads the parent's prompt cache. It still re-reads the
whole context on each of the child's requests, and fills its context window
sooner. `start` therefore keeps a fresh agent as its default. The shipped
`work` rule tells agents to fork for a short task that needs their context, and
to start fresh for long work or a task that most of it does not concern.

The new agent holds its own space's scope, never the caller's.

### What the CLI keeps

The CLI reads `--prompt -` from standard input once before the first
[settling round](#settling-a-start). Each round and any remote launch carry
the text in `Launch.prompt`, separate from arguments after `--`.
On a terminal the CLI asks the user for choices the daemon leaves open.
It sends the daemon its directory, environment and terminal capabilities
so the daemon can place the agent. A creation
without an agent asks the daemon, the same way, how its terminal enters the
workspace it made.

The CLI keeps what attaches a terminal: a start here, a focused start that
opens its place beside the terminal and shows the preparation there, and an
agent that runs its own way, such as Happy's. Happy's agent starts in the
caller's process for a chat as for a workspace.

Such a launch says so with `here`. The daemon queues the agent as for any
start, and keeps its entry for the caller. The caller holds the entry while it
follows the preparation, then claims it. The claim starts the agent in the
caller at once where the start asked for that, else when the limits admit it.
Otherwise it leaves the agent to the queue's background start.

Any other start reports the recorded space and its agent's entry without
following the preparation, unless `--wait` asks it to.

One `shoal_client` call sends the request and follows the preparation. It
returns the prepared workspace, or the typed failure with the workspace as the
failure left it: ready when only what follows setup failed. The CLI makes that
call, and keeps its prompt for a failed setup and an agent it runs in the
terminal.

An interrupt or termination of the CLI cancels the preparation, which
interrupts the worker as it interrupted the CLI. A CLI that ends otherwise
leaves the preparation running.

### Places

Every agent start has a queue entry, admitted at once where no limit applies.
The queue starts every admitted agent the same way, opening a place for any
recorded space. The CLI runs a recorded space's agent through one placement
step for both kinds: here, beside, in a background place or detached. A
workspace's agent starts once its preparation ends.

One place worker runs any recorded space's agent in a place, in the space the
daemon opened for it. No other process reopens a workspace or links what its
start names. One builder makes the agent's command from the space's records.
Only what the record holds differs by kind, such as a chat's home and the
instructions its agent receives first.

A chat an agent starts opens in a background place, which the queue opens once
it admits the chat's agent. The agent cannot hand over its terminal.
`start --here` instead runs the chat in the caller's own terminal. The start
returns once the daemon has recorded the chat and queued its agent.

A chat run in the caller's terminal is the chat's own execution, as a
workspace's agent is. The caller's stops leave it running. Places drop the
marks and scope token of the space that opened them, so what runs there is the
new chat's.

### Warnings and failed starts

What linking a new space warns of, of either kind, goes to its coordinator,
which may be space 0. It never goes only to a terminal that the agent then
takes over.

A start that fails fails its queue entry. A space whose place never starts its
agent stays, whatever its kind, with its launch as a `failed` entry. Nothing
admits that entry, and it keeps no space from cleanup. The failure reaches the
starter the same way as a warning, naming `shoal resume <space>`, which queues
the launch again as it was, and `shoal rm <space>`. A new launch in the space
replaces the entry. The space's removal record keeps it, so it stays failed
wherever a restore or a move opens the space again.

### Scoped starts

A scoped caller queues agents only for the workspaces its scope reaches, but
not its own. [The spaces below](permissions.md#the-spaces-below) lists what
else it may do there.

A scoped caller's start that a blocker holds records its workspace below the
caller at once, as any start does. The waiting preparation records the
caller's space, in whose scope it runs once the work is done. Where another
machine runs that space, it also keeps what that machine vouched for the
caller with the start, and runs as that vouched caller, as the start would
have.

## Preparing a workspace

### Recorded first

A start records a new workspace as `preparing`, without its worktree, then
starts its preparation. The preparation creates the worktree, sets it up,
links its PR and runs a new workspace's post-setup hook. Its agent waits in the
queue for the preparation.

The request answers once the workspace is recorded. A caller thus gets its
number and its agent's entry without waiting for Git or setup. Until the
worktree exists, commands that need the worktree refuse the workspace.
Removal takes only its record and leases.

While the worktree is pending, the status lines of its issues and PRs read
the registered checkout's `origin` to look them up. The
[machine that owns the workspace](hub.md#requests-across-machines) handles
the lookup even when a coordinator asks from another machine.

A failed preparation reaches the workspace's coordinator, as other news does
that the caller does not wait for. The message names `shoal setup`, which
retries the preparation, and `shoal rm`.

The preparation is an [operation](daemon.md#operations), which a client
follows by its ID.

### Creation claims

An active worktree creation holds an exclusive `Creation` claim keyed by its
worktree ID, so a space can create several worktrees at once. Immediate
creation records the claim, workspace and worktree plan in one transaction. A deferred plan has no claim until a transaction checks
the plan and moves the workspace to `Preparing`. A competing attempt leaves
the active claim and plan intact. Adoption in place creates no worktree and
needs no creation claim.

The creator carries the claim through Git work, seeding, a copy's starting
checkpoint, recording success or failure and cleanup. It releases the Git
gate before seeding and never reacquires the gate while holding the claim.
An early error or cancellation releases the claim too. Startup releases an
earlier daemon run's claims through [claim recovery](daemon.md#claims);
the pending plan remains available for retry.

Setup waits for the claim, takes its Git gate, checks the claim again and
reads the workspace again. Manual removal waits for the claim and reads the
workspace again. Only a pending worktree needs the Git gate and a second
claim check: a deferred creator may start after the first check and release
the gate to seed. A created worktree has no creation left to start. Its
removal reserves the lifecycle before stopping executions, since a merge can
hold the Git gate until that stop.
Lifecycle reservations refuse an active creation in their write transaction.
Repository removal holds the Git gate, drains every workspace's creation
claim, then stops the paused seed. Waiting reads claims through the store
and its release signal; waiting never acquires a Git gate as a barrier.
`Preparing` alone does not mean a creation is active: a blocked or interrupted
workspace without a claim remains removable.

### Recorded steps

The daemon records a running preparation as an
[operation in the store](daemon.md#operations-recorded-in-the-store) on its
workspace. A worker carries it out one step at a time. The worker reports how
a step went, and the daemon records the state of the next step before it
answers with that step. The daemon, not the worker, ends the operation, with
the result the last report decides. The steps are the worktree's creation, setup, the
PR's link, the post-setup hook and the agent's queuing. A preparation leaves
out the steps its request did not ask for, and setup for a new worktree that
is ready at once.

A worktree or setup that fails, with an agent to start there, moves the
preparation to a last step, which leaves the agent waiting in the queue for a
retried setup. Any other failure ends the preparation. The workspace keeps
what the finished steps left, in the state its lifecycle records, and
`shoal setup` goes on from there.

A cancel is recorded and interrupts the step under way. The preparation's
point of no return is the agent's queuing, since the queue may start the agent
as it admits it. Before that point, the worker's next report stops the
preparation as a failure of the interrupted step would. From that point on,
and while the preparation leaves its agent waiting, the preparation finishes.

A preparation recovers from the step it recorded when the daemon restarts or
its worker is lost. A worker is lost when it exits before the daemon ended
the preparation. Both make one decision from the record:

- A queuing whose agent already has its place in the queue ends the
  preparation as prepared. The agent queue refuses a second agent, so the
  decision reads that refusal and queues none.
- A recorded cancel before the queuing stops the preparation as a failure of
  the step would.
- Any other step repeats with a new worker: a repeated creation finds its
  worktree, and a repeated setup runs as `shoal setup` runs it. A step that
  failed fails again on its own path.

The worker of a daemon that was killed outlives it and finishes the step it
runs, though the next daemon refuses its reports. The repeated step never runs
beside it. A setup is refused while the workspace still runs the earlier setup
command, as `shoal setup` is, and fails on its own path. A worker holds a lock
in the worktree's Git directory while it runs the post-setup hook, so the
repeated hook waits for the earlier run to end and reports that it waits. A
stop that waits for the daemon's own work cuts no worker off.

The daemon [replaces a lost worker](daemon.md#replacing-a-lost-worker) under
the same operation, so callers keep following, cancelling and receiving the
result by the ID they hold. Each worker has its own ID in the record, and the
daemon refuses the reports of any other. A daemon that starts resumes each
preparation an earlier run left in a new operation, in the scope and
environment the record keeps. No caller follows that operation, so its
failure reaches the workspace's coordinator. A request that takes such a
preparation over before the daemon resumed it follows the new operation, which
also keeps the recorded scope and environment.

A request follows a preparation under way that still takes every step the
request asks for, as a revert's repeated request after a restart does. A step
the preparation finished is no longer the request's, and an agent's launch is
always its request's own. A setup command's own request never follows, since
it would wait for the step it runs in. Any other request gets a preparation
of its own, with its own worker and record. A request that a cut-off
preparation covers resumes it rather than wait for the daemon to. A
preparation whose space is no longer a workspace, as after a conversion to a
chat, ends as failed.

### Preparations that wait

A preparation that creates a new worktree first waits for the blockers of the
agent's launch, in a record beside the workspace. It then creates the worktree
as any start does, since a blocker never chooses the base.

A `--base` that names a space resolves when the worktree is created, not when
the start runs. The pending worktree's plan keeps the space, and the creation
reads its branch and stacks on it. A chain of blocked starts can then build on
work that does not exist yet: in A, B, C, where C waits for B and builds on
A, A is done before C's worktree exists. Until the space has a branch with a
worktree, the preparation waits, as it waits for blockers. A space removed
before then fails the creation, as a base ref that is gone does.

A blocked start's base ref resolves at creation too, as its blockers may make
the branch it names. The creation then stacks the workspace on the workspace
that owns that branch, which the start's record could not find.

A start that nothing follows also waits while disk protection holds back new
starts.

The queue's dispatcher starts the preparation once that allows, in the scope of
the space that started it. A stopped agent leaves it waiting for an explicit
preparation.

The dispatcher checks a waiting preparation when a record it reads changes:
its own record, its space's blockers, its launch's entry and blockers, what
those blockers name, such as a launch, a space's removal or a completion
that settles a space or an issue, and the base space or copied workspace its
creation waits on. A change checks only the preparations that depend on it,
on either side of the commit. The dispatcher's other wakes, [What wakes the
dispatcher](queue.md#what-wakes-the-dispatcher) lists them, check every
waiting preparation, which covers free disk space and how the hub's directory
lists a space elsewhere. `shoal setup` refuses to start it while its base space has no
branch yet, and the preparation keeps waiting.

### Opening for an admitted agent

Before any process runs an admitted launch's agent, the daemon opens its
workspace for it:

- The workspace must still be its ready, verified worktree.
- A branch that holds nothing of its own fast-forwards to what it builds on, as
  `shoal refresh` does, so the agent starts on a current branch.
- The daemon links the PR that the start names. A refused link warns the
  starter.

A copy is made when its preparation runs, which has waited for what the copy
waits for. A copy of a workspace that is still preparing waits for that
preparation the same way, as a copy of a workspace that waited in the
hub's pool may reach its machine first. The copy is recorded on a new
branch, and reads its base once its source has one. A source removed, or
whose preparation failed, before then fails the copy's creation, which its
coordinator hears of.

### Commands during a lifecycle operation

Some lifecycle operations return the workspace to ready or failed on their own,
such as the update an admitted agent's opening makes. A command, merge or
unmerge whose start falls in one waits for it to end. It is then prepared again
for the workspace the operation leaves. The window is Shoal's own, not a reason
the command cannot run.

A waiting registration watches its space and the lifecycle of the worktree
the space uses. Closing registrations wakes it even if the worktree remains
reserved through shutdown.

The store counts each workspace's lifecycle changes. If a
registration fails after an operation began and ended since the first look,
the daemon prepares the start again. The worktree may have been unverifiable
during the operation.

Removal, a failure and setup still refuse the command. They may wait for other
work first. They refuse an agent's registration the same way. That
registration holds the queue admission that a stop of its workspace needs.

### Ending a lifecycle operation

An operation that holds a workspace in a transient state ends by moving it out
of that state, and only out of it. When another path already moved the
workspace where the operation would leave it, or removed it, the operation
ends without a change. When another path moved it elsewhere, the operation
fails and names the state the workspace is in. A write that ends a preparation
or a setup leaves a workspace that a removal took meanwhile to the removal.

An operation whose work ends without its finish, as when it panics or its
finish's transaction rolls back, fails the workspace it still holds. No
workspace thus stays held with no operation running, which commands would
wait out and other operations refuse until the daemon restarts. A hold
whose own transaction rolled back held nothing, and fails nothing. The
failure is queued as the operation ends, so an operation that holds the
workspace after it keeps its hold. A store that refuses the failure, as a
full disk does, gets it again until it stores it.
A removal's workspace fails as when the daemon stopped it, so `shoal rm`
finishes it.

### One path for every worktree

Every other creation records the plan of its worktree with the workspace and
creates it through the same path, only at once. That covers a split, a
conversion, a restore, a copy, a workspace at a commit, a CI job's workspace
and a linked worktree's copy. A failure at any step thus leaves a workspace that `shoal setup` retries.

A restore whose worktree fails still opens the space with its links and agents,
and the workspace is failed. The retry thus needs nothing of the removal
record.

### Cut-short creations

A workspace's record says whether Git created its worktree. A pending one keeps
its plan and what an earlier try recorded. The store refuses a created one
without its base and admin directory.

Git creates a worktree before Shoal records its admin directory. A retry or
removal of a pending workspace without one therefore takes the admin directory
whose `gitdir` names its path, unless another workspace marked it. A pending
workspace without such a directory has no worktree.

An add that Git still marks as under way was cut short before its checkout
finished. A retry deletes it and adds the worktree again while its directory
holds only the `.git` link the add wrote. It refuses while the directory holds
files, which may be someone's work.

A retry that writes files into a worktree an earlier try left first keeps what
it holds in a checkpoint.

Only a created worktree is checked for a move when it goes missing. After a
`git worktree move` during a cut-short creation, `shoal rm` forgets the record
and keeps the branch and the moved files.

## Issues and links

### Issue workspaces

An issue's workspace needs an open issue. The start records the issue's
canonical URL before tracked setup or the agent's launch.

Reopening first follows the issue's association, then an existing local branch
with the derived name, rather than suffixing a new branch. A conflict fails
before the agent picker. Associations are idempotent and cannot be replaced.

The derived branch is the issue's number and at most three title words, short
enough to read in full in branch lists. The workspace takes the issue's title
as its name, which says what the work is.

### Links

`start <link>` opens the work the link names, as
[Start from a link](../reference/workspaces.md#start-from-a-link) says.

A fork's PR has no branch in the repository, so its head opens in a
[workspace at a commit](#workspaces-at-a-commit).

A CI run's start goes where the run ran. A run on the default branch, a tag or
no branch names no work, so its start begins as a chat. The run says nothing of
the mode, so a PR's labels choose none.

`--ci` without a run offers only the newest run of each workflow and ref, so a
failure that a later run fixed is not offered.

## Stacks

A stacked worktree records the worktree whose branch it builds on. Shoal
infers it when the creation base names another workspace's branch, locally or
on a remote. Stacks thus span workspaces on any forge. Commands that change a
stack still name workspaces, and act on the worktree each works in.

The base is local metadata, not a link. When the base worktree goes, the
worktrees stacked on it move down to its own base, and each move is journaled
for the space working in it.

The PR sweep does the same once every watched PR of the base merges and
covers its HEAD, before cleanup can remove it. It also retargets the stacked
workspaces' PRs, as [Stacked
workspaces](../reference/workspaces.md#stacked-workspaces) says. Retargeting
goes through the same REST transport as issue and PR actions.

Agents rebase their own branches. Shoal moves a workspace's branch only by a
fast-forward: the one `shoal refresh` makes when asked, or the one an admitted
agent's start makes.

## Adoption

`shoal worktree add --adopt` takes over an existing linked worktree in place
for the adding space, which holds it. It keeps the worktree's files and Git
settings, and records it ready without setup or hooks. [Adopting a
worktree](../reference/workspaces.md#adopting-a-worktree) says which worktrees
it accepts. The worktree lives as long as its holder, as any held worktree
does, and automatic cleanup leaves it alone. A space with a repository
adopts only in that repository. A space without one adopts in the
repository the request names, else the one whose checkout owns the worktree,
else the only one sharing its origin, which the daemon finds, else the one
the request was sent from; the `admin` permission is checked in that
repository. A chat with a repository adopts none, since a conversion that
fails takes its new worktree down.

Adoption refuses a worktree Shoal records, held or worked in, and a marker
naming one. It cannot repair a moved managed worktree. It repairs one whose
metadata was replaced only by reclaiming it at its recorded path, as [Lost
worktrees](cleanup.md#lost-worktrees) says.

`worktree add --copy PATH` records a preparing worktree before it creates the
copy, so a failure keeps its plan, as [One path for every
worktree](#one-path-for-every-worktree) says. Its retry copies the source again,
and fails naming the source once it is gone. The copy also drops the checkout
files that the source deleted, at any depth.

## Workspaces at a commit

A workspace may sit at a commit instead of on a branch: a worktree at a
detached HEAD with no branch of its own. It starts from a commit, a tag, a
branch or a PR's head, a fork's included. Comparing with another commit,
researching older code or reviewing a fork's PR thus never disturbs another
worktree.

It takes an agent of its own as a branch workspace does, through the same
launch, queue, ready, completion and cleanup paths. That agent's opening says
the workspace has no branch, and names `shoal branch create`, which gives it
one to push and open a PR from, as [Branch
changes](git.md#branch-changes) says.

Without an agent, whoever created it runs things in it, such as a CI job, a
reviewer, the parent's agent or the user's shell. Everything else goes through
the workspace paths: the seed clone, executions, leases, scope tokens,
children, holds, checkpoints and removal.

A fork PR's head opens in one, placed as a start in a commit mode places one. Shoal
reuses that workspace for the PR, and moves it to the PR's new head while it
holds nothing of its own.

An agent delivers a change to a fork's PR in one of two ways, and its opening
names both. Where the PR lets maintainers push to its head, the agent pushes
its commits there, so the PR keeps one discussion and the contributor's
credit. The agent adds commits rather than rewrite the contributor's. The
workspace then is a branch workspace whose upstream is on the fork, and the
PR stays assigned. `ready`, cleanup and the review gates treat it as any branch
workspace, reading that upstream. `refresh` fast-forwards it to the PR's head,
which it fetches through the ref `origin` serves for the PR, since the daemon
has no login for a private fork, and records that head as the fork's.

Otherwise the agent delivers from a new PR that builds on the fork's. Its
branch starts at the fork's head, so it keeps the contributor's commits, and
the fork's PR stays linked as related. Shoal never closes the fork's PR, which
stays the contributor's. [Branch changes](git.md#branch-changes) says how each
branch is made. Chats have no worktree, so this does not apply to them.

Its starting commit counts as kept on removal, since a fork's head or a local
commit is on no remote. Commits made on top count as unsaved work. A restore
reopens it without a branch, and branch-only commands refuse it.

### Creation options

`--skip-setup` and `--disposable` are general creation options of `start`,
not special cases for a runner:

- `--skip-setup` skips what gates readiness, with the removal hooks that tear
  it down.
- `--disposable` makes every removal delete the space without inspecting it,
  asking or keeping a record or checkpoint.

`disposable` is a property of the space, which its own row keeps, not of a
worktree. A chat started with it is disposable, and a conversion keeps it.
Removal, moves and status treat a disposable space alike, whatever its kind.
A hub handover places it as disposable work.

A package carries the flag, so a space handed over, copied or imported stays
disposable where it continues. Its restore records the flag with the space.
A disposable workspace's removal deletes its branch, so its restore never
takes a branch the machine has, even one at the packaged HEAD. Its record
reserves a new branch, which the worktree's creation makes, as for a new
disposable workspace, and a retry takes the branch an earlier try made. A
copy's import leaves that branch to the restore too.

## Copies

### Two flags

A workspace can start from a copy of another's current files, `--copy`, or
from one of its checkpoints, `--checkpoint`. They are two flags because spaces
are also named by number. Neither combines with `--base`, which names a Git
ref or a space's branch, and so committed work only.

A copy is an ordinary workspace, on a new branch or at a commit. It has one
editing agent of its own: a fresh one, or with `--fork` one forked from the
source's.

### Built on checkpoints

A copy of current files gets a linked worktree that Git creates without
checking anything out. Shoal gives it the source's index and clones the
source's files, ignored ones included. These replace the seed and
`setup.copy_ignored`. A plain folder copy would share the source's `.git` file
and index.

The copy then takes a checkpoint of itself, which is private at that moment.
The record thus matches the copy's files even when the source's agent kept
editing during the clone.

A copy of a checkpoint writes the checkpoint's files into a new worktree, as a
restore does.

### What a copy was given

Either way, the copy's starting checkpoint keeps every unsaved file. The copy's
record keeps that checkpoint from expiring. Commits up to the copy's HEAD count
as kept, and files that match the checkpoint count as unchanged.

What a copy was given is thus never its own work, and cleanup removes an
untouched copy as it removes an empty workspace. That decides only whether
cleanup may remove the copy. Its branch goes only once a remote or the default
branch has its commits, as any branch does.

A copy takes nothing that belongs to the source's work, as [What a copy
takes](../reference/create.md#what-a-copy-takes) lists.

Agents copy only within their scope. A removed workspace's checkpoint stays the
user's to copy, as reopening the workspace does.

## Refresh

`shoal refresh` brings a workspace up to date with what its record says it was
made from: its upstream or the branch it builds on, a PR's head or a branch's
tip for a workspace at a commit, or a copy's live source.
[Refresh](../reference/branches.md#refresh) says what each moves to.

A refresh moves a branch workspace's branch only by fast-forward. When
the branch still points at its recorded starting commit, the refresh moves
that starting commit too. This keeps merged cleanup from counting upstream
commits as the workspace's own work.

A copy's branch follows its source's HEAD even after a rebase, since the
copy holds no commit of its own. A checkpoint keeps its old HEAD first.

A refresh refuses the workspace's own work, naming it and the command that
deals with it. It never rebases, merges or carries the work over: resolving
those is the agent's or the user's work, and a refresh must never lose any.

Ignored files are nobody's work, as cleanup counts them. A refresh of a copy
thus replaces its ignored files with the source's, which are mostly setup
outputs.

A refresh runs only when asked, since a checkout that moves under a working
agent would surprise it. Like a restore, it refuses while another command or
agent runs there.

## Conversion

### Why spaces convert

A chat becomes a workspace with `shoal worktree add`, since only its agent
learns what the work is. A workspace becomes a chat when `shoal worktree rm` removes
the worktree its agent works in, since a merged workspace's conversation can
still be worth keeping.

A start without a branch thus begins as a chat in its mode, whose agent
converts it once it knows the work. A workspace on a placeholder branch would
keep a meaningless directory name.

### The same space

One transaction adds or removes the space's `workspaces` record and keeps
its `spaces` record, with its ID, number and name. What belongs to
the space by ID thus stays: its links, tree, threads, files, progress and the
places Shoal opened for it. The agent carries on in the place it ran in, where
the user may be watching it.

A chat becomes a workspace through the creation path that every workspace on a
branch takes. The agent keeps its mode and agent tool, since `shoal convert
agent` changes the tool, and `worktree add` is about the worktree. The running
agent can use the worktree before its turn ends, so the daemon checks the
agent's mode against the machine's [heavy agent limit](queue.md#limits) before
linking an issue or creating the worktree. The chat's record turns into the workspace's at insertion, and
comes back if the worktree cannot be made. The worktree's directory comes from
the branch.

A workspace becomes a chat through the shared removal path. That path keeps a
checkpoint, the branch and the spaces below, and commits the chat in place of
the workspace's record. It takes the worktree for every space, as
[Removing a worktree](#removing-a-worktree) says.

### The agent moves after its turn

A conversion moves its agent only once its turn ends, so the command that asked
for it finishes. The daemon records the conversion as an
[operation](daemon.md#operations-recorded-in-the-store) of the space, whose
kind is the kind of space it makes, or the agent tool that takes the work
over. Its state says how far it got, so it resumes after a restart.

A chat's conversion into a workspace records the preparation its agent waits
for and how it ended. Its point of no return is its worktree's creation. A
worktree that cannot be made is taken down as a removal does, and the chat
gets its record back, since nothing ran there. That is tried once: when it
fails, the workspace stays, failed, and the conversion waits for its repair,
as any conversion waits for a setup that failed. A retried creation or setup
takes over from a recorded undo. From then on the conversion no longer turns
back, so nothing removes what a retry made, even when it fails again. Once the worktree exists, a
cancel of the preparation lets the conversion go on, and the workspace waits
for its setup, or for the repair of a setup the cancel cut off. A conversion
that waits for a turn to end changes nothing until its hand-off, so a cancel
before then only forgets it.

A stop that keeps the agent down until `shoal resume` holds the conversion, so
its hand-over leaves the agent stopped in the new place. If the user queues
a restore of that agent before a chat replaces its workspace, the conversion
releases the hold in the transaction that removes the queue entry. The agent
then restarts in the chat.

When a chat becomes a workspace, the stop hands the agent over at once,
in whatever step it finds. A move's step on the space keeps it from doing
so. Once the move lets go, the hand-over finds the conversion held.

One task watches agent states. It stops the agent and starts it again in the
new place from a fork of its session, as `start --fork` and a copy's restore
do. A session resumed in another directory would not find its files there. The
agent restarts in the terminal place it ran in, as [An agent that continues in
its place](terminals.md#an-agent-that-continues-in-its-place) says, so a user
attached there stays attached.

The restart is a step of its own. The transaction that hands the agent over
records it, with how the agent restarts, so a daemon restart before the
agent's restore is queued leaves the step for the next relocation pass. Only
the restart's end forgets the conversion. A workspace becoming a chat records
the leaving agent before its removal forgets the executions that report its
session, and its restart saves the fork from that record. The restart starts
nothing while a restore of the space's agent waits in the queue or runs, so a
repeated step starts no second agent. The agent queue admits the restarted
agent before the conversion ends. A restart that a stop held, or whose
workspace's post-setup hook failed, leaves the agent stopped, and the user
hears of the failed hook.

### Handing work to another tool

`shoal convert agent` hands a space's work to another agent tool, so work goes
on when one tool's usage limit hits. It takes the same pending conversion and
relocation, since the running agent's turn must end first. A stopped agent has
no turn to end.

Context reaches the new tool as copies of the earlier sessions' files in the
space's attached files. Shoal never translates one tool's session format into
another's, which it never reads. The new tool starts a new session, told where
the copies are. That holds for a tool the space used before too, since its old
session would miss what happened since.

The copies outlive the tools' own files and moves between machines. Shoal
copies a session again only once its files changed, so repeated handoffs keep
one copy of each.

A handoff settles every refusal before it stops the leaving agent. It saves
the new tool's agent as the space's last session in the transaction that
discards the leaving one, so a failure keeps the leaving agent. Only recording
the handoff follows.

A handoff is recorded with the session it left. The new tool's first session
report completes it, since that is when the new session is known. The report
gives the new session's `continued_from` and journals the handoff, so apps show
both transcripts with the tool of each.

Switching tools automatically on a usage limit is a proposal for a later
change.

## Worktree access

A worktree is a record of its own, with an ID and a number that no other
worktree here holds. A space reaches a worktree through its access to it:
`read` or `write`, each with or without a hold, which keeps the worktree.
A space has at most one access to a worktree, and a worktree is open to any
number of spaces. A start gives its new space write access to the worktree
it creates, with a hold, and the space's agent works there. A reviewer's
space gets read access with a hold instead, since the reviewer only reads.
An agent works in a worktree its space reads or writes. Actions that change
a worktree, such as pushing, `pr open`, `merge`, `refresh`, setup and
restoring a checkpoint, need write access. A space's
record names the one worktree its agent works in, whatever its access to
it; its accesses hold the rest. A worktree belongs to its repository, not
to a space. A start gives its worktree an ID of its own, which the owner
marker in the worktree's Git admin directory names. A restore opens the
worktree under the ID its removal checkpoint names, which keeps the
worktree's checkpoints its own, and a copy's worktree takes a new one.

### Removing a worktree with a space

A removal or conversion of a space ends the space's access to each
worktree. It removes a worktree only once nothing keeps it: no space it
leaves works there or holds it. A removal decides this across every space
it takes, as a space's removal takes the spaces below it. The worktree then
goes with the removal record of the space that worked there, which keeps the
worktree's checkpoint. Once that space is gone, the worktree goes with the
first holder the removal takes, nearest the root first, and a removal record
keyed by the worktree keeps its checkpoint and every access and hold, as
`shoal worktree rm` keeps one; the holder's record names it. One record type
thus keeps every removed worktree whose worker is gone, whichever command
removed it. Spaces whose access had no hold lose it and are told. The
holder's restore opens the worktree again from that record, as
`shoal restore w12` does with the holder opening it: each space here that had
access gets it back with its hold, and its setup runs, since setup belongs to
the worktree whoever holds it. A worktree that fails to open keeps its record, so
`shoal restore w12` opens it later. A move of a space that would take a
worktree whose worker is gone is refused, since the move cannot carry it.

A space that holds a worktree without working there reaches it through a
worktree of its own: a creation can open a worktree for an existing space,
which gets write access with a hold while its agent goes on working where
it did. `shoal worktree add` is that creation, on a new branch, from a copy
or at a commit, whose setup then runs as the space's in the new worktree, or
of a linked worktree it adopts as it is, without setup. The creation's steps act on
that worktree, not on the one the space works in.

A space without a repository of its own may act in any repository, so it
holds a worktree `shoal worktree add` makes in the repository the request
names, or in the one whose registered checkout the request was sent from.
Space 0, which stands for the user, is such a space, as is an orchestrator's
chat, so a worktree the user adds from a terminal has a holder from the
start, as every worktree has a space with access to it. The rule follows
from the space's repository, never from which space it is, so a request
without `--space` reads the caller's own space by its ID.

A worktree that stays loses its worker when the removal takes that space,
and stays for its holders. The removal still stops the worker's processes
and takes its containers, simulators and leases down. It holds the
worktree as stopping meanwhile, so no lease starts there for the leaving
space, and returns it once it ends. The worker's record stays on its
machine, since it names a worktree only this machine has. The worker's removal
record names the worktree, so its restore gives the worker its access and
hold again and its agent works there again. Another space working there,
or a worktree that went, refuses that restore.

The space's step that takes a worktree reserves it, which holds the
worktree's lifecycle, keyed by the worktree, in `removing`, so no grant
reaches a worktree on its way out. The transaction that deletes the
space's record decides again: a removal that planned to keep the worktree
refuses there when a concurrent removal of its worker or of its other
holders ended first, since keeping it would leave it with no one.
`crates/shoal-spaces/specs/worktree_removals.qnt` models these steps with
grants, the end of read access, restores and daemon restarts between them.
A grant gives access only to a space without one, so no grant drops a hold.

A move of a space whose worktree another space holds stays refused, since
the move cannot take that worktree along.

A space's processes, demos, containers, ports, simulators, resource
permits and secrets belong to the space, and go with it. Its processes,
demos and containers run in the worktree its agent works in.

A record of the spaces' `worktree_accesses` kind keeps each access, and goes
with its space or its worktree. A space's record lists its accesses, each
with the worktree's number and path and the spaces that write it.

### Removing a worktree

`shoal worktree rm` removes a worktree for every space with access to it,
those that hold it included, so a worktree can go without its spaces. The
caller must read the worktree and control every space that holds it, so no
space loses a worktree it keeps against the caller's reach. A hold the user
placed on the worker or on a space that holds the worktree refuses the
removal, as it refuses the removal of that space.

Without a worker, the worktree goes as a held worktree goes with its last
holder: its lifecycle is reserved as removing, then its pre-remove hook runs,
its processes stop and a checkpoint keeps its unsaved files. The removal acts
as a space with access, which stays, so only the processes tied to the worktree
by directory or program stop; a post-remove hook's leftovers carry that space's
identity and stay with it. As for a conversion, the branch stays and a worktree
that builds on it refuses the removal. A worker restored meanwhile refuses it,
since the restore refuses a worktree held for removal and the reservation
checks again for a worker. With a worker, the removal is the
worker's conversion into a chat, which waits for its agent's turn as every
conversion does. A stopped agent's conversion is held, so the chat stays
stopped; a space whose agent never ran converts at once.

Either way the removal record is keyed by the worktree, not a space: it keeps
the checkpoint number, branch and base, each access and hold the removal
ended, and the worker. The worker stays, so a record keyed by the space would
collide with it. Each other space with access hears that its access ended, and
the worker's coordinator hears that the worktree went. The record is written
once a checkpoint keeps the worktree's files, before Git deletes it. A removal
that fails while the worktree's directory is still there forgets the record, so
no restore takes a worktree that is here; one that deleted the directory keeps
it for the retry, since its checkpoint keeps the files. The record also keeps
the worktree's number, which no new worktree takes while the record lasts, so
`w12` names one removed worktree and its restore brings the number back.

### Restoring a removed worktree

`shoal restore w12` opens a worktree `shoal worktree rm` removed again from its
record, at its removal checkpoint, with the same ID and number. Each space left
that had access to it gets that access back with its hold; spaces removed since
lose nothing. The caller must control one of those spaces, as the removal
required control of each holder.

The worker works there again only when it is a chat whose agent never ran: the
worktree then opens as that chat's workspace, as a conversion opens one, and the
space takes back the mode it had there; the command then runs its setup, as
`shoal restore` runs a restored space's. A worker with a saved
agent, stopped or running, gets write access with a hold and stays in the
repository checkout, since its agent's session belongs there; its agent stays
there. Proposed in #4377: a relocation moves such an agent into the restored
worktree, a running one after its turn and a stopped one when it resumes.
Without a returning worker, the caller's space opens the worktree when it held
it, else the first space left that did, as a held worktree opens, and the
command runs its setup as that space's, as `shoal setup w12` does. A restore
that leaves the worktree neither a
worker nor a holder is refused, since nothing would keep it.

The transaction that records the worktree again gives each space left its access
back and forgets the record, so no crash leaves a restore halfway. A failure
before that leaves the record, which keeps the worktree's checkpoints, so the
restore can run again. A worktree recorded before its creation failed has no
record left, so `shoal restore w12` creates it again for its worker, else for a
space with access to it. A disposable worker's worktree keeps a record too.

## Readers

Read access to another space's worktree is a relation, not a kind of space.
Any space may read the worktree of a ready workspace on its machine.
`shoal read` and `shoal unread` change what the caller's space, or the one
`--space` names, reads, and `shoal start --read` sets it at the start. A
space that writes a worktree reads it already, and `shoal read` refuses it.

### What a reader gets

A reader keeps its own working directory: its worktree, else its
repository's checkout, else `root_dir`. Its agent tool gets each other
worktree it has access to as a directory of its own, through the `add_dir`
arguments the tool's config gives, and its rules list the worktrees it
reads with their paths and the spaces that write them. An agent that is
running gets a new directory when it next starts.

A reader changes nothing in a space it reads. Its scope reads that space, so
its Shoal commands read it with `--space`, and refuses every request that
would change it. A post's code reference may point into a worktree it reads.

A caller makes a space read only spaces it reads itself, as
[`read_any_space`](permissions.md#reaching-any-space) decides. A reader keeps
reading them, and stops with `shoal unread`.

A start checks each worktree it reads before it records the space. One that
goes between that check and the grant is left out with a warning, and the
start goes on, as a removal just after the grant would end the reading and
keep the reader.

### When reading ends

A worktree that goes from its machine ends every access to it: with the
removal of the spaces that keep it, and with a move of its space to another
machine. Each reader's agent hears of it. Nothing removes, moves or keeps a
reader for the space it reads, and read access without a hold keeps nothing
from cleanup.

A reader that is removed or moved ends its own access. Its restore and its
move bring none back.

## The crate's boundary

The `Spaces` service keeps the records of workspaces and chats and the tree
they form. It keeps their marks and progress, worktrees, checkpoints and the
files they send. It runs their lifecycle, removal, restores, conversions, moves
and launches, the cleanup sweep's own steps and the startup audit of what they
own.

The crate's [interfaces](daemon.md#interfaces) reach the agents, links,
repositories, hub, CI jobs, reviews, leases and demos, one per capability. They
give the service coordination's service to call, and the daemon that
coordination's operations take. The service reads and writes what other
subsystems record of a space through each subsystem's records interface, in its
own transactions. It reads executions through the store's shared readers.

The daemon keeps the cleanup sweep's order across subsystems, the request
dispatch with each request kind's target check, and the connections requests
arrive on. It gives an operation that streams its answer, such as a diff, a
file or a followed session, the writer its frames go to.
