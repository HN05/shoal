# Runner and triggers

This file covers `shoal-runner`: the triggers that start agents and the CI jobs
this machine runs. It also covers the CI checks that `shoal run` attests.
[Triggers](../reference/triggers.md),
[Runner](../reference/ci.md#runner) and
[Attested checks](../reference/ci.md#attested-checks) say what each does; this
file gives the reasons.

## Triggers

### A trigger is config

A trigger is config like every other setting. No command creates or changes
one; commands change only its runtime state, such as whether it is paused.

A contribution's tracked config defines no trigger. Its repository's
maintainers are not the user who runs it, and a trigger starts agents as that
user.

### One interface for every source

Each source, such as a timer or a webhook route, is a module behind one
interface. A firing carries a JSON input document. Filters, templates and keys
read that document without knowing the source. So a new source adds a module,
and every trigger option works with it unchanged.

### A firing launches as `shoal start` does

Every firing launches through the operation `shoal start` uses, as the user.
The [agent queue](queue.md), `max_heavy_agents` and cleanup thus apply to a
trigger's agent as to any other.

Each firing, and each pass of the triggers' loop, claims the triggers'
firings, one [claim](daemon.md#claims) for all of them. A trigger thus never
fires twice for one time.

### A firing's launch is found again

A crash between a firing's launch and the record of its run must neither lose
the launch nor send it twice. So the transaction that records the firing
records its run as launching. Before the launch goes out, the run records it
with a new firing ID, which the launch's source carries. The waiting
preparation and the hub's pool entry keep that source. The transaction that
queues the launch records the space it starts in under its firing, a record
that outlives the entry's start, failure or cancellation. So Shoal finds the
launch by its firing, and does not send a cancelled queued launch again.
Shoal looks in the hub's pool before this machine's records. A machine that
claims a pooled launch records it before the pool lets it go, so a launch
claimed during the lookup is still found.
While the hub cannot answer, Shoal still finds a launch this machine holds.
A run whose launch it does not find there waits for the hub.

Each pass, and each firing, first settles the trigger's runs a restart left
launching. A run whose launch Shoal finds started that space. A run that
recorded a launch Shoal cannot find sends it now, as the same firing. A run
that recorded none launched nothing, and fails. A trigger whose launching runs
do not all settle does not fire, so Shoal never acts on a launch it cannot
account for. Shoal keeps the space of a firing's queued launch for 30 days,
which bounds how long a restart may come after it.

A continued firing's message carries no firing, so a crash after the message
but before its run ended fails the run, and the next firing sends the message
again. A launch that placement sends to another machine is found only while
the hub's pool holds it, so a restart after that machine took it, or after
the pooled start was cancelled, launches it again.

### A trigger can continue its agent

A reviewer that a trigger started for a PR should take the PR's next review
request in its own session, which holds what it already read. So a
`continue` trigger sends a firing to the live space it started for the
firing's subject, the PR or issue its launch starts on, rather than starting
another. The option is generic: any source and any mode can use it.

The trigger keeps the space it last started for each subject. A firing reads
those, and this machine's spaces, and a pure decision picks the live space of
its subject and the subjects whose spaces ended, which the trigger forgets.
So the record stays as small as the trigger's live spaces, and the history's
pruning never drops a live one.

The task reaches the agent as `shoal send` from the user does, since the
trigger acts as the user. That wakes an asleep agent with its session, where
`shoal start --in` would refuse while the space has an agent. A continued
firing starts no space, so `overlap` never meets it.

A message alone neither moves a reviewer to the PR's new head nor records a
review. So a firing whose launch starts a reviewer instead makes the review
request `shoal review request` would make of that launch's PR, through the
reviews subsystem. That request picks the reviewer, which may be a new one
when another party influenced the old one, so the trigger keeps the space the
request reached for the subject. A crash after the request fails the run, and
the next firing's request finds the pending review the first one recorded.

### An issue nobody works on is a source

When `main` breaks, agents block on its issue, and nothing makes anyone fix
it. The `unowned_issue` source starts an agent on such an issue, by a
condition the config names, rather than by knowing about `main`. A label or a
space's blocker are conditions any repository can use.

An unfinished space owns its assigned issues. A plan chat also owns its
starting issue. These links count from the time the agent queues. A launch
without a space counts until the space records its links. The hub directory
supplies the assignments and plans of other machines and pooled starts.
Shoal ignores forge assignees because it sets them for its own agents.

The source polls about once a minute. Blockers and links are the daemon's own
records, and a blocker goes once its issue closes, so they cost no forge call.
Each label costs one listing per repository per pass, whatever the number of
spaces.

An issue fires only after it has been unowned for a delay. An agent that files
or labels the issue has that long to take it. The time it became unowned is in
the store, so a restart does not reset the delay. A run for an issue keys it
by the issue's URL for a day, so an agent that ends without closing the issue
is followed by at most one more a day.

No such trigger is on by default. A blocking issue nobody owns often waits on
a plan or on the user, so a repository opts in.

### A PR can ask for a review

A person asks for a review on the forge: they add a label, request a
reviewer, or take the PR out of draft. The `pull_request` source turns that
into a firing, so a forge's PR asks for a Shoal review without a webhook or a
review bot. It polls in the same pass as the `unowned_issue` source, about
once a minute. A listing shows each PR's labels and draft state, so the
source reads only the PRs those match, for their head and requested
reviewers. A trigger without a label therefore reads every open PR each
pass. The forge's request layer repeats each read as a conditional request,
as [the forge design](forge.md#repeated-reads) says, so an unchanged PR
costs a `304 Not Modified`, which GitHub does not count against its rate
limit.

A condition that stays true, such as a requested reviewer, fires once for
each head: the default key holds the head commit, and its window outlasts a
PR. The source skips a PR whose key is live without recording a run, since
every pass sees the PR again.

A consumed label is one request each time it is added, so no key holds it.
Consuming takes steps that a crash can split, and Shoal records each before
its effect. The firing takes the PR's request in the transaction that
records the firing, before it launches. The run that follows gives the
request back when it fails or is skipped, in the transaction that ends the
run, so the next pass fires again. An error before the launch ends in
such a failed run too. Otherwise the label goes, and Shoal
forgets the PR. A pass that finds a taken PR's label still there only
removes it, so a crash or a failed removal never launches the request twice.
A crash between the firing's record and its launch neither loses the request
nor launches it twice, since the next pass
[finds the launch again](#a-firings-launch-is-found-again) first.

A taken PR is forgotten only once Shoal sees its label gone. A PR the
listing of open PRs leaves out, as when it closed, is read first, and stays
taken while it carries the label and has not merged. A PR that cannot be
read, or stops matching for a while, stays taken. When the forge accepted
the removal but the read after it failed, the label went, and Shoal forgets
the PR at once. A label added again while Shoal cannot tell whether its
removal went through, as after a request that timed out, counts as the old
request and only goes. A run that fails leaves the label, so the request
stays visible on the PR and the next pass retries it.
`crates/shoal-runner/specs/consumptions.qnt` models these steps.

Shoal removes the label as the agent account, which the forge shows as
Shoal's change, not the user's.

## Running CI jobs

### Shoal runs the jobs

Shoal runs the CI jobs of the repositories registered with it. A job then
starts from the [seed build](repositories.md) and rebuilds only what its commit
changed. The agent queue admits jobs with agents, as
[Each machine schedules its own work](overview.md#each-machine-schedules-its-own-work)
says, and [Agent queue](queue.md) says what a job is expected to use.

### The forge's runner runs the steps

The forge's own runner runs a job's steps:
`forgejo-runner one-job --handle` on Forgejo, a just-in-time `actions/runner`
on GitHub. It keeps the workflow semantics, actions and log streaming.

Shoal decides only which job runs when. It lists the jobs waiting for its
labels as agent queue entries and claims a job only once the queue admits it.
Until then any other runner may take the job.

### The runner's labels name its host

A Shoal runner takes the jobs it can run on its host, so by default it
registers `shoal`, its host's system and architecture, and `docker` where the
host runs containers, as the [reference](../reference/ci.md#labels) lists. A
workflow asks for a Shoal workspace with `shoal`, for a platform with the
plain names any other runner of that platform shares, and for containers with
`docker`, as it does of any Forgejo Docker runner. `[shoal, docker]` asks for
both: a Shoal workspace whose steps run in the job's image. Config replaces
the list, with placeholders for the host's system and architecture, so one
config serves every host.

A host runs containers where a runtime serves its API there: forgejo-runner
starts them only through the API. A Mac registers `docker` too, since Docker
Desktop and Podman run Linux images there.

### A job's labels choose its backend

Shoal reads each waiting job's `runs-on` labels already, so it picks the
backend per job: containers for a job that asks for `docker`, the host for
every other. Containers reach the job's workspace only where the job asks for
`shoal` too. It passes forgejo-runner each label on that backend alone, so the
runner cannot pick another for the job. A container job runs in its
`container:` image, else in the configured default, whose Node the JavaScript
actions need.

The host's labels and its container label share one runner. A job thus waits
in one queue, takes one pool entry and passes one admission, whichever backend
runs it.

### A container job gets nothing of Shoal

A container job runs as on any Forgejo Docker runner: in its image, as the
image's user, with its own checkout in Docker volumes. Shoal adds no mount,
variable or file, so a workflow written for another Docker runner runs here
unchanged, and one written here runs there.

No container of the job gets the runtime's socket. Whoever holds it controls
the runtime, which is root on the host under rootful Docker and the user's
account under a rootless runtime. Containers started through it would also
escape the job's accounting and its stops. A job that builds images or starts
containers of its own therefore fails here.

### A workspace's steps can run in the job's image

A job with `runs-on: [shoal, docker]` runs in a Shoal workspace started from
the seed, as a `shoal` job does, with its steps in the job's `container:`
image. So a repository builds in its own toolchain's image and keeps the
seed's head start. The image needs only its toolchain and `/bin/sh`, which
the Cargo preset's wrappers run in. The workflow holds what is Shoal's: its
working directory is `SHOAL_WORKSPACE_PATH`, and it has no checkout step.

Shoal mounts the workspace, the repository's Git directory, its shared caches
and the job's `TMPDIR` into the job's containers, each at its host path. So
the worktree's `.git` file, `{cache.NAME}`, `[env]` and the presets' wrappers
name the same paths inside as outside, and Git works in the workspace there. The
steps get the variables a `shoal` job's steps get, through the runner's
configuration, since no container inherits the runner's own environment. The
`PATH` prefix a preset sets stays out, since it prefixes the host's `PATH`.

Only a rootless runtime runs such a job. Its user namespace maps the
container's root to the user, so an image that expects root works, and every
file the job writes in the workspace is the user's, which Shoal removes with
the workspace as any other. Running the container as the user with `--user`
would break images that expect root, and handing files back after each job
would need a root helper. A machine whose runtime runs as root therefore
takes no such job: it passes the job over, and tells the user why once.
Docker and Podman both list `rootless` among the security options their info
reports.

Only Linux runs such a job for now. On a Mac, bind mounts through Docker
Desktop's VM make a large build tree slow. The job starts from the seed
built in the configured image, as
[Seeds in an image](repositories.md#seeds-in-an-image) says, and without a
seed otherwise.

### Shoal finds a job's containers by their labels

Shoal gives every container of a job two labels: the job's space, and the
daemon's state directory. forgejo-runner applies its configured options to the
job's container and its services. A step's `docker://` container gets none,
so Shoal counts a container named after a labelled one as the job's too. The
job's own options add no labels, so a workflow cannot move its containers to
another job.

The space label lets the stats reads that [protection](protection.md#work-usage)
makes count the containers in the job's usage. Admission thus learns what a
container job uses, and load protection sees what stopping it frees. The
daemon label keeps each daemon to its own jobs' containers where several
daemons, such as a development build's, share one runtime.

### One cache server per machine

forgejo-runner serves `actions/cache` through a proxy in each runner, which
forwards to a cache server. Left alone, each `one-job` would start its own
server, and concurrent servers clash over one directory. So the daemon serves
the cache, one server per machine, and writes it into each job's
`config.yaml` as the runner's external server. A job on another machine
misses and saves its own copy: restores stay on local disk and work without
the hub.

The daemon implements forgejo-runner's server protocol itself, rather than
running its `cache-server`. That server keeps every repository's entries in
one database, deletes them on fixed timers and scopes writes only by PR. The
daemon's server keeps each repository's entries in its
[shared cache](repositories.md#shared-caches) `runner.actions`, so
emptying a repository's caches empties them too. A dot keeps a configured
cache from taking that name.

The server listens on the loopback interface, which only the runners' proxies
on the machine reach. A host job's steps reach the proxy there too. A container
reaches it at `host.docker.internal`, which the runtime's `host-gateway`
maps to the host's address on the job's network. Each proxy signs its requests
with the job's own secret, which the daemon derives from the server's secret
and the job's claim and writes into the job's configuration. The signature
covers the repository and the forge's ID of the job's run. The daemon accepts
a request only from the claim of that run whose secret signed it. A container
that reaches the server directly therefore cannot name another job, even one
of another forge with the same repository path and run ID. A host job runs as
the user and could read any job's configuration: its isolation is the user's
account, as for every other file it writes. The runner's records keep the port
and the server's secret across a restart, so a job the daemon left running
reaches the next daemon's server.

Entries are scoped by the ref of the job's run, as GitHub scopes them. A job
restores its own ref's entries, then the default branch's, and saves under
its own ref alone. A PR's job saves under the PR's ref, so a fork's PR never
saves an entry that a branch's job restores. A run whose ref the forge does
not name, such as one of `pull_request_target`, saves nothing. The forge's
run, not the job, names the ref, so a job cannot claim another.

No size limit applies. Entries are disposable, so disk cleanup deletes the
ones jobs restored least recently, across repositories, before it empties
whole caches. An upload no job finished for an hour goes first.

### One runner per repository

Shoal registers its runner per repository, with the user's own login. It never
registers one for a user, an organisation or an instance, so the runner takes
only the jobs of repositories registered with Shoal.

What one forge does its own way is a `Runners` operation in `shoal-forge`.
Another forge adds an implementation, not daemon code.

### GitHub's runner takes any job

GitHub has no handle and no label that keeps a runner to one job. Shoal
therefore registers one runner per job, and that runner may take another job
its labels match. A job-started hook holds a job of another run until its
workspace is at that run's commit. A check thus never reports on another
commit.

GitHub's runner writes its credentials and work into its installation. So each
job runs a copy of the installation.

### Polling finds jobs

Shoal finds waiting jobs by polling. Polling works without the webhook listener
and the tunnel it needs.

Shoal polls often while a job could start and seldom while none can. So the
queue shows new jobs and drops those other runners took. A claimed runner that
another runner beat to its job, or whose job a cancel ended, stops at the next
poll. It then holds neither its slot nor the memory its job is expected to use.
Conditional reads keep unchanged answers off the forge's rate limit.

### The hub pools the jobs

Every machine of a network that registers a repository polls its jobs. Each
queueing what it found would list one job on several machines, and whichever
polled first would claim it. So a machine in a hub reports each poll to the
hub instead, and the hub keeps one entry per forge job in its
[pool](hub.md#the-pool), keyed by the repository's origin and the job's
handle. A task sits in one queue at a time: the pool, or the queue of the one
machine that claimed it. The pool keeps filling while any machine with the
repository is up.

The hub records a job's space, numbered from its sequence, when a report first
lists the job. It removes the job and its space once a report whose poll began
after the job's last sighting leaves it out, as when another runner took it or
its run was cancelled. Each merge of a report takes a revision of the pool,
which only grows, and the hub records a sighting in it. Each reply to a report
carries that revision, and a machine's report names the latest one it heard
before its poll began, as the member it is of that hub, since another hub's
revisions are of another sequence. Only a report whose machine heard of a
revision later than the sighting's removes the job, so neither a clock nor a
report's delivery delay can make an older poll remove a job. Only a report
whose poll asked for the job's labels could list it, so another removes
nothing. The hub remembers a removed job for an hour, so
a report polled before its removal does not add it back.

A machine claims a pooled job in its queue's admission, as it claims a
pooled start: through the hub's offers, a bid and the hub's grant, as
[Pooled starts](queue.md#pooled-starts) says. The hub keeps, for each machine
and repository, the labels of that machine's latest report, and offers a job
to each machine whose labels cover the job's, compared as the forge compares
them. Reports carry labels in the form the forge compares, as GitHub does
whatever their case, so the hub compares them as the forge does. A job in a
workspace's containers goes only to a machine whose report says it runs
them. A machine that never reported a repository gets no offers of its jobs. The offer's
scarcity counts the joined machines whose labels cover the job. The machine
drops the offers only it can judge: a job it passed over, and a job of a
repository whose runner is off. Its room plays no part in the offer, since
admission weighs it.

Admission weighs an offered job as a job, under `machine.max_jobs`, the CPU
rule and the [memory budget](queue.md#ci-jobs). Its claim holds a job's room:
it counts as one job under `machine.max_jobs` and keeps the job's expected
memory, and it displaces nothing until it wins. A bid that fits only by
displacing lower-ranked work waits for no free memory, since that memory frees
only once the job wins. The hub grants a job as it
grants a start, by the [bids](hub.md#bids) it collects over a short window.
It grants at once only where one joined machine takes the job, or once every
machine that takes it has bid. Otherwise it waits out the window, then
grants a bidder in free room before one that must displace, then an
`intermittent` machine before an `always_on` one, then as `balanced` ranks
the rest. A job is disposable, heavy work that needs no agent tool, so it
goes first to an `intermittent` machine, which leaves the `always_on`
machines' room to lasting work. The hub judges no machine that has yet to
bid, since only the machine's admission knows its job room. Under the
`local` placement policy, which keeps work where it is found, the first bid
wins at once. A job starts from its repository's seed, so the window stays
open longer for a machine whose seed is warmer, as
[Waiting for a warmer seed](hub.md#waiting-for-a-warmer-seed) says.

The winner queues the job in the same space under the same number, and its
claim keeps the job's room. Admission starts the job first, making room for
it as for its own work, so it does not wait its turn again. The hub keeps the
job's row, granted to that machine, while the forge lists the job, so no
report adds it back meanwhile.

Until the forge's runner takes the job, the machine gives it back at once
where it cannot start it: when it pauses, goes away or announces a sleep or a
shutdown, or when its `runner.permit` pool filled between the grant and the
runner's claim. Its next pass then finds the permits busy and bids no more.
It takes the job out of its own queue first, so neither machine starts it
while the pool hands it on. The job returns to the pool with its space and
number. A job that waits for room stays, since admission held its room when
it bid. Once admission starts it, the job stays on that machine.

CI stays pull-based, so a slow or absent hub never holds a job up. A machine
in no hub, or whose hub does not answer a report within a few seconds, queues
the jobs it found itself, each in a space numbered from its spares. Its next
report that the hub answers names those jobs with their spaces. The pool keeps
each as that machine's claim, with its space and number, so no other machine
claims a job that waits in its queue. No bid held room for such a job, so the
machine gives back each one that still waits, and the machines then bid for it
as for any pooled job. It drops its own copy only of a job that another machine
claimed meanwhile.

A report also names the pooled spaces its machine claims. The hub puts back in
the pool a job it granted that machine which the report holds neither as a job
nor as a claim, as when the reply that granted the job never came and its start
then failed. The job then waits for a machine again, with its space and number.
Only a report whose machine heard of a revision later than the one that
recorded the grant puts its job back. An older report, which a timeout may have left in
flight, read the machine's claims before the grant.

`crates/shoal-hub/specs/pool_jobs.qnt` models one job's row in the pool and
its entry and claim on two machines, through reports, offers, bids, held
room, grants, give-backs, the forge's runners and the hub going away, as
[the spec](states.md#the-spec) describes for specs.

### A job keeps one space

A waiting job gets a [task space](spaces.md#task-spaces) when the runner
queues it, in the transaction that queues it, so `shoal queue` shows the job
with a number that `queue start` and `queue cancel` take. Its claim takes
that space for the job's workspace, or runs the job in it as it is for a job
without a worktree, so the job keeps its number while it runs, and its end
removes the space. A job that leaves the queue unclaimed, as another runner
took it, its run was cancelled or superseded, or it was passed over, has its
space removed at once, which frees its number.

A claim can give way before the job runs: its repository's permit pool is
full, or the system shuts down. The claim then removes the worktree it
checked out, or hides the task space again, and gives the space back to the
job without the permit it took. The job waits again under its number. A
claim the daemon's crash cut off ends as any claim does, its space and entry
with it, and the next poll queues the job again in a new space. A
crash that came after the job's space became its workspace but before the claim
was recorded leaves the entry to claim again, which takes that workspace while
its worktree is still pending.

### A job runs in a disposable space

Each job runs as a tracked execution of its space. A job that carries `shoal`,
on the host or as `[shoal, docker]` in containers, runs in a disposable
workspace at its commit, checked out from the seed. A job whose containers
reach nothing of the host checks out its own code in Docker volumes, so it
gets no worktree: it runs in its task space, without a fetch of its commit or
the repository's Git gate. The choice is a pure decision over the job's
labels, made before the claim records anything. Its runner runs in the job's
directory under the state directory, never in the repository's checkout.

The space goes once the forge's runner exits, with its executions, leftover
processes, permit lease and temporary directory. A task space has no worktree
to remove and no checkpoint to keep. A job on the host runs at low CPU
priority, so a build takes only the cores agents and the user leave idle. A
container job's containers run at the priority their runtime gives them.

The space sits below [the system space](spaces.md#the-system-space), as the
machine's own work. Its steps run a PR's code, a fork's included, so the
system space's `system` mode denies them every permission: through Shoal they
open no issue or PR, push nothing and ask the user for nothing.

Claiming an admitted job records a [claim](daemon.md#claims) on its queue
entry until its runner launches. The sweep of job directories keeps a
directory that claim holds, and admission counts the job as starting. The
job's record keeps whether the forge said this machine's runner took it, so a
daemon restart does not ask again.

The spaces that link a run's PR, and the workspace that owns its branch, list
the job's space in their status. None of them is its parent, lends it a build
or reaches it with its scope.

### A job's steps reach its jobserver

A job whose steps reach Shoal, on the host or in a workspace's containers,
runs its builds under a jobserver whose tokens the daemon grants, as
[Concurrency](queue.md#concurrency) says. Its estimate must be known and
memory protection must read memory, since nothing else sizes its jobs. A
container job gets nothing of Shoal, so it gets no jobserver either.

forgejo-runner passes its steps no descriptor it inherits, and only the
variables of its configuration's `runner.envs`. A step thus reaches a
jobserver only by its fifo's path, as `--jobserver-auth=fifo:PATH`. The
runner picks the path before the launch, in the temporary directory Shoal
makes for the job's space, which a workspace's containers mount. `[env]`
may point `TMPDIR` elsewhere, such as `/tmp`, which jobs would share. The
runner names the path in `CARGO_MAKEFLAGS` through `runner.envs`. The job's wrapper makes the fifo there and holds it for the
job's life, so a daemon restart keeps it.

Only `CARGO_MAKEFLAGS` names the fifo, never `MAKEFLAGS`. Cargo, rustc, make
4.4 and ninja 1.13 read a fifo's path, but GNU make 4.3 fails on it, and
make 4.3 is current on Ubuntu 22.04 and Debian 12. Make and ninja in a job
thus run as many jobs as they choose. Where the temporary directories'
path holds whitespace, the job gets no jobserver, since clients split the
flags at whitespace, and admission counts it at its whole estimate.

## How a job ends

### Only the forge ends a job

A job outlives the daemon, which decides only when the job starts. A crash, a
failed start, a restart and a signal leave the job running for the next daemon,
which takes its wrapper back. The daemon cannot tell a signal from a service
stop. The wrapper runs apart from the daemon's service, as
[every detached worker does](execution.md#processes-the-daemon-starts), so a
service stop leaves it running too.

A job ends only on the forge's word. Stopping a job, as `shoal daemon stop`
does, therefore cancels its run on the forge.

### Cut-off jobs rerun

Some stops cut a job off on any machine: load protection, the machine's
announced sleep, the stop before a system shutdown, and a logout's or
shutdown's signal to the job's wrapper. These end the job without cancelling
its run, since that would end the run's other jobs too.

Disk protection snapshots running and starting claims before it signals
wrappers. A claim checks admission again after preparing the command.
If a launch is already in progress, the stop plan waits for the claim to
finish and keeps the rerun even if the wrapper has already exited.
The runner keeps each claim until it records the rerun or reports that it
cannot identify the job. A daemon crash before persistence loses the
in-memory plan.

For other stops, before it signals anything, Shoal reports that job alone cancelled through the
forge's runner protocol, as the runner it registered there. Only the daemon
keeps the forge's login, so a signalled wrapper asks the daemon to do it.
Shoal then stops the job's processes and its runner, then removes the job's
containers with their volumes and networks. The containers' memory thus goes
with the stop, and no step starts a container after the removal. The runner's report of the
stopped step changes nothing, since the forge keeps a finished job's result.
On GitHub, whose runner protocol Shoal does not speak, the forge fails the job
once the runner reports the stopped step.

The runner records the job handle with each stop and passes it to the hub
on handoff. Forgejo reuses a job ID across attempts and changes the handle.
If a new attempt stops before the previous retry finishes, the runner and
hub each remove a record only if its handle still matches the one they read.
`crates/shoal-runner/specs/stopped_jobs.qnt` models one job ID whose handle
changes on every retry, with one pending stop that the runner and the hub
each keep while a retry or handoff is in flight. A manual retry, or a retry
whose response is lost, restarts the job, and an unfinished job, a refusal
or a restart leaves the stop pending.

The forge backend decides when a stopped job can retry. On Forgejo the
runner checks the job even while its run continues. A different handle
means someone already retried the job, even if that attempt also failed.
For stops recorded without a handle, only attempt 1 can safely retry.
After a successful request the runner reads the jobs again. If Forgejo
left the same attempt stopped, the retry stays pending. Other backends
wait for the run to finish.

[Stopped CI jobs](../reference/load.md#stopped-ci-jobs) covers the retry
limit and admission. The runner serializes retries and handoffs under one
claim. It tells the user when it retries a job that sleep or shutdown cut off.

A machine that drops without announcing it leaves its job to the forge's
timeout.

### The hub reruns what a sleep or shutdown cut off

Before sleep or shutdown, a machine hands its stopped jobs to the
[hub](hub.md) it joined. The hub applies the same retry policy through
its own machine or a connected machine with the user's login for the forge.
The sending machine forgets the jobs the hub keeps.

A machine outside a network, the hub itself and a machine that cannot
reach the hub keep their own jobs and check them for retry before stopping.

### Leftover containers

The end of every job removes its containers with their volumes and networks,
as forgejo-runner may not have, after a kill or a crash. Before a job starts
containers, the runner records the job with the `DOCKER_HOST` of the API it
starts them on. Each removal lists the containers there, so a job keeps its
API when the machine's runtime or Docker context changes. The volumes and
networks carry no label, and only the containers name them, so the record
names them before the runtime creates them, as
[the job's wrapper serves the runtime's API](#the-jobs-wrapper-serves-the-runtimes-api)
says. forgejo-runner's own cleanup deletes the containers before their
volumes and networks, and a runner that ends between the two leaves the
record naming them. A removal records what it deletes before it deletes
anything. The record goes once the job has ended and its containers are
gone. A removal fails while the API does not answer, or once a request
outlasts a generous limit, and the record keeps the job's containers for a
later pass. A job's records and removals run one at a time under a claim,
each from its record as it stands then, so a stop's removal, the job's end
and the proxy's records never forget what another recorded.

Each pass of the runner also removes the containers of every job no claim
holds: those of each record a failed or cut-short removal left, and those a
runtime's API lists for a job its daemon labelled but no record names, as a
container a step started after its job's removal. The pass lists the
containers before it reads the claims and records. A job's claim and record
come before its containers, so a job it lists that neither holds has ended.
`crates/shoal-runner/specs/job_containers.qnt` models these steps.

### The job's wrapper serves the runtime's API

forgejo-runner reaches the runtime only through `DOCKER_HOST`. For a
container job, that names a socket the job's wrapper serves in the job's
directory, and the wrapper forwards each request to the runtime, hijacked
attach and exec streams included. Before it forwards a create, the wrapper
has the daemon add what the create names to the job's record: the container,
the named volumes it mounts, which the runtime creates with it, and a volume
or network of its own. Where the request leaves the name to the runtime, the
wrapper records the runtime's answer before forwarding it to the runner. So
no ordering of the runner's creates, deletes and exit leaves a volume or
network the record does not name.

Following the runtime's events instead would miss what happens while the
daemon is down, and a volume's event names no container. The wrapper serves
the API rather than the daemon, since the wrapper lives as long as the job:
a daemon restart then cuts no step's stream. While the daemon does not
answer, a create waits for it. A create the daemon refuses, as for a job
whose record is gone, fails without reaching the runtime. Only an unscoped
caller records creates, so a job's steps cannot name what a removal deletes.

The socket sits in the job's directory under the state directory, which only
the user reaches and no container mounts. So no container gets the runtime,
as [A container job gets nothing of Shoal](#a-container-job-gets-nothing-of-shoal)
requires.

### A runner that outlives its run

A process a step left can hold the forge's runner open after the forge has
finished the run. Once a grace period passes, Shoal ends such a runner with
every process of the job's space.

## Attested checks

### A run an agent made counts for CI

Agents run the tests CI runs, at the commit they then push, and CI ran them
again. So a configured command that `[ci.attest]` names attests a CI check,
and the check's job skips its steps on the attestation. Config names the
check, since only the repository knows which command does what a job does.

A run attests only when it tested the commit: the command in full, without
arguments that narrow it, at a committed HEAD with nothing uncommitted, as it
starts and as it ends, and with exit status 0. The daemon admits each run, so
it reads the workspace once it admits the run and once the run ends. A run
can wait for memory while the agent commits, so the daemon reads the
workspace at admission rather than at the request. The wrapper read the
command's definition before the run waited, so a commit that redefines
the command meanwhile leaves the run attesting nothing. A run that a restarted
daemon admits again while it runs attests nothing, since no daemon read it as
it started. A failed run posts nothing: the job runs then anyway.

An attestation is a forge write as the agent account, so only a caller that
may put commits on the forge attests: one whose `push` permission is not
`"deny"`. [The machine's own work](permissions.md#the-machines-own-work),
such as a CI job's step that runs `shoal run`, holds no permission, so a
fork's PR cannot attest its own checks.

### The attestation has a context of its own

Shoal posts `shoal/attest/<check>` rather than the job's own context. The
forge names a job's status by its workflow, job and event, and replaces it
once the job starts, so a status of that name would not last. The job keeps
its name, so a branch's required checks stay the same, and it decides itself
to skip its steps, through the action Shoal ships.

### The job waits for the attestation

A run usually ends before its commit is pushed, and the forge takes a status
only on a commit it has. So the daemon keeps the attestation and posts it
once the forge has the commit: right after a push Shoal makes, as
[the review status](reviews.md#the-poll-reconciles-the-status) is, and at
each poll of a PR the space follows. A plain `git push` thus posts within a
poll, and the action waits longer than one before the job runs its steps.

The daemon keeps attestations in memory, as it keeps the statuses it posted.
A restart loses the ones not posted yet, and their jobs then run as they
would without them.

## Proposals

Container jobs on GitHub, a repository's opt-in to the runtime's socket for
its own branches' jobs, a PR job's restores from a base branch other than the
default branch, and forges other than Forgejo and GitHub remain proposals.

## The crate's boundary

The `Runner` service fires the triggers from its timer loop and webhook
listener. It launches their agents through the crate's interface, as
`shoal start` does. It registers each repository's runner, and queues, claims
and ends its jobs. The jobs' spaces, permits and executions stay with the
daemon, which the interface reaches.
