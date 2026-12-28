# Runner and triggers

[shoal-runner](../../crates/shoal-runner/src/lib.rs) fires triggers and
registers, queues and runs CI jobs. The daemon supplies launches, spaces,
permits and tracked executions. Both kinds of work use the [queue](queue.md)
but they have different authority. Triggers act as the user. CI steps can
come from a fork.

## Triggers

Keep [trigger definitions](../reference/triggers.md) in configuration.
Ignore tracked definitions in contributions because the contributor cannot
authorize launches as the user. Commands change runtime state only.

A source supplies JSON. Filters, templates and keys consume that document
independently of the source. Serialize manual firings and polling under one
[claim](daemon.md#claims) so two passes cannot take the same timer tick.
Read the forge's issues and PRs before taking the claim, so a webhook's
firing never waits for a slow forge. Decide on those reads under the claim,
where a pass that read nothing of a trigger or an issue leaves it to the
next. Drop a trigger's reads if it fired, or its taken requests changed,
after they began: another firing may have acted on what they saw. A pass
leaves that trigger to the next one; `trigger run` reads again. Launch
through the same operation as `shoal start` to preserve admission,
permissions and cleanup.

Store an accepted webhook request before answering `202`, and answer `500`
when that fails. The transaction that records its firing's run removes it,
so it fires once. A pass fires the requests a restart or a failed firing
left, and gives up one whose firing keeps failing for a day.

### A firing's launch is found again

A crash can separate queuing a launch from recording its outcome. Keep
enough evidence on both sides to distinguish an unsent launch from one
that already left the queue.

1. Record a `launching` run with the firing. Before sending, save the launch
   with a fresh firing ID. Carry that ID through preparation and the hub pool.
2. Record the firing's space in the transaction that queues it. Keep that
   mapping for 30 days, even after failure or cancellation. Otherwise a
   restart could revive cancelled work.
3. Settle pending runs before firing again. Look in the hub pool first,
   then locally. A local claimant records the launch before releasing the
   pool entry, so a concurrent transfer cannot hide it. If the hub is
   unavailable and there is no local match, wait.
4. Use the recorded space if found. After a definitive miss, resend the
   saved launch with the same ID. Fail a run that never saved a launch.

Recovery has limits. A remote placement can be sent again once it leaves
the pool, including after cancellation. A continuation message carries no
firing ID. A crash after delivery can fail the run and a later firing can
repeat the message.

### Continuing work

Keep each subject's live space separately from prunable run history.
[Continuation](../reference/triggers.md#continuing-a-subjects-agent)
wakes the existing session and starts no space, so overlap rules do not
apply. For reviews, use the review operation. A message alone cannot move
a reviewer to a new head or record a request. Remember the reviewer the
operation actually picks. A retry can then find a pending review.

### An issue nobody works on is a source

Use assignments and planning links from unfinished spaces, including the
hub directory and pending launches. Count a launch until its space records
the links. Ignoring queued work would start a second agent. Forge assignees
alone tell little because Shoal assigns issues to its own account.

[Unowned issue triggers](../reference/triggers.md#unowned-issues) are opt-in.
A blocking issue may need a human decision. Persist the start of the delay
so a restart neither cuts short the reporter's chance to take the issue nor
postpones it indefinitely.

### Consuming a PR label

A persistent [PR condition](../reference/triggers.md#pull-requests) normally
keys on the head. A consumed label instead represents one request per
addition, even at the same head.

Record the request as taken with the firing. Release it in the transaction
that fails or skips the run. After acceptance, retry label removal as the
agent account without launching again. Reconcile pending launches first.

Keep the claim across read failures and temporary mismatches. If a PR
disappears from the open list, check whether it merged or lost the label
before forgetting it. That check runs under the claim, since a label
added again after it would otherwise count twice. A confirmed removal
counts even if the following read fails. After an ambiguous timeout a
newly added label may count as the old request. See the [consumption model](../../crates/shoal-runner/specs/consumptions.qnt).

## Running CI jobs

Poll for matching jobs so runners need no public webhook. Register per
repository to limit what work a runner can take. Admit the job before
claiming it on the forge. Until then another runner can take it.

Implement forge-specific operations through [Runners](../../crates/shoal-forge/src/ci/runner.rs)
in shoal-forge so adding a forge keeps the daemon independent of its API.
Keep workflow execution, actions and log streaming in the forge's runner.
Forgejo accepts a specific handle with `one-job`. GitHub can give a
just-in-time runner any matching job. Gate its steps on the actual run's
commit or a check could pass on the wrong tree. Give each job a copy of
GitHub's runner because it writes credentials into its installation.

### The hub pools the jobs

The hub gives a waiting job one space across machines. Merge reports by
pool revision because clocks disagree and replies can arrive out of order.
Only a poll that could see the job and knew a revision later than its last
sighting can remove it by omission. Remember removals for an hour to reject
stale sightings. Likewise, reclaim a missing grant only from a report
that knew a later revision and shows neither the job nor its claim.

Offer jobs using the forge's label comparison and reported backend support.
Only local [admission](../reference/ci.md#job-admission) knows available
room. A [bid](hub.md#bids) reserves a slot and expected memory but displaces
work only after winning. Prefer free room, then intermittent hosts to leave
always-on capacity for lasting work. Local placement takes the first bid.
Allow extra time for a [warmer seed](hub.md#waiting-for-a-warmer-seed).

Keep the grant visible while the forge lists the job. If the winner becomes
unavailable or loses a permit before starting, remove its local entry before
returning the job with its space. A winner waiting for reserved room keeps
its place.

A slow hub must not stall CI. Queue locally on timeout and report those
spaces on reconnect. Drop a local copy if another machine won. Return
still-waiting jobs for bidding because no bid reserved their room.
See the [pool model](../../crates/shoal-hub/specs/pool_jobs.qnt).

### A job keeps one space

Create a [task space](spaces.md#task-spaces) with the queue entry. Reuse it
for the workspace so queue commands and status keep the same number.
Release the space if the job disappears unclaimed. On a normal give-back,
release the permit and undo worktree preparation but retain the number.

Keep a claim during launch so cleanup preserves the job directory and
admission counts starting work. Persist whether the forge assigned the
job to this runner. Record the claim and its workspace in one transaction,
so ending an interrupted claim always removes its space. The next poll then
allocates a fresh one.

Limit how long a claim may take, because the job reserves its memory
meanwhile. End one that hangs as a restart would, so the same recovery
removes its space. Pass the job over and tell the user, as for a claim that
fails. Let a launch that has begun finish, because abandoning it stops a
runner that may have taken the job.

### A job runs in a disposable space

Put the job under the [system space](spaces.md#the-system-space), never
under the agent that opened the PR. Links give visibility only. Deny every
Shoal permission. Host steps still run as the user and can read that
account's files. Treat host workflows as trusted code.

Choose the backend from [job labels](../reference/ci.md#labels) before
recording the claim. Advertise only that backend to the step runner.

- Host jobs can reuse the repository's warmed caches.
- Plain Docker jobs check out in runtime volumes. Skip the worktree, fetch
  and Git gate. Supply no Shoal mounts or environment.
- Workspace containers need identical paths for Git metadata, caches,
  temporary files and the worktree. Pass variables explicitly without the
  host PATH prefix. Require rootless Linux so container root writes as the
  user and cleanup needs no privileged helper. Mac VM bind mounts are too
  slow for large build trees.

Never expose the runtime socket to containers. It grants control of the
host account or root and lets work escape accounting and cleanup.

### A job's steps reach its jobserver

For workspace builds with known estimates and memory readings, pass
[concurrency](queue.md#concurrency) tokens through a FIFO. The step runner
drops inherited descriptors. Put the FIFO in the private space directory
mounted for the job, independent of a possibly shared TMPDIR. The wrapper
owns it across daemon restarts.

Set only `CARGO_MAKEFLAGS` through runner configuration. GNU make 4.3
rejects FIFO syntax in `MAKEFLAGS`. If the path contains whitespace,
clients split it, so omit the jobserver and budget the full estimate.

### Cache isolation

Share a machine-local [cache](../reference/ci.md#cache) server across
Forgejo runners so concurrent jobs never open competing databases.
Keep entries in each repository's disposable `runner.actions` cache.
Persist the loopback port and server secret across restarts for live jobs.

Authenticate each runner proxy with a per-claim secret and check the
repository and run against that claim. Paths and run IDs alone can collide
across forges. Host jobs can read other jobs' configuration under the same
account. Take the ref from the forge. Allow writes only to a known run ref
so a fork cannot seed a branch's cache.

## How a job ends

Detach the wrapper from the daemon service. A daemon signal alone cannot
distinguish a restart from a stop. Reattach on restart and use the forge
as the authority on completion. An explicit job stop cancels the run.
After a finished run's grace period, terminate runners held open by stray
processes. Remove leftover processes, leases, temporary files and worktrees.

### Cut-off jobs rerun

Protection, sleep and shutdown can interrupt one job. Cancelling the run
would also end its siblings. On Forgejo report just that job cancelled
through the registered runner before signalling where possible. A signalled
wrapper asks the daemon because only the daemon has the login. GitHub
instead sees the stopped step fail. Stop processes before container cleanup
so no step can create more containers.

Disk protection snapshots starting and running claims. Recheck admission
after command preparation. Wait out launches already underway and retain
each claim until its retry is recorded or identification fails, even if the
wrapper exited. A crash before persistence loses the in-memory plan.

Serialize retry and hub handoff. Forgejo reuses job IDs, so compare attempt
handles before retrying or clearing either side's record. A different
handle means the job already retried. Without a handle only attempt one
is safe. Recheck after success and keep a still-stopped attempt pending.
Record a retry only for an attempt this machine's runner took. A claim
whose runner took no job cut nothing off: the job still waits for any
runner, and a cancel of its run must not bring it back.
Other backends wait for run completion. See the [retry model](../../crates/shoal-runner/specs/stopped_jobs.qnt)
and [retry limits](../reference/load.md#stopped-ci-jobs).

Before sleep or shutdown transfer pending retries to the hub. Forget only
those it accepts. Without a reachable hub check locally before stopping.
An unannounced disappearance leaves the job to the forge timeout.

A cut-off is news of the machine, so its owner and agents hear of it as
[machine news](coordination.md#machine-news). They lost no work of their own
to it. The spaces the job runs for have nothing to do until it runs again, so
tell them only then, as activity of the run, PR or branch they follow. Keep
the job's trigger and repository origin with its retry, since the machine that
reruns it may have neither. The hub passes the news to every connected machine,
and each finds its own spaces. A machine that is offline then reads the run's
state once it connects.

### Shoal finds a job's containers by their labels

Label containers and services with both state directory and space.
Multiple daemons can share a runtime. Include step containers named after
labelled containers because `docker://` steps miss the runner's labels.
Use the same ownership for [accounting](protection.md#work-usage) and
cleanup. Keep workflow options from overriding it.

Volumes and networks can outlive the only container naming them. Record
the runtime endpoint before launch and proxy creates through the wrapper's
private socket so daemon restarts preserve streams. Record names before
forwarding creates, or record runtime-assigned names before returning
the response. Wait for an unavailable daemon and fail refused creates.
Only unscoped callers may record resources for deletion.

Serialize updates and removal under a claim. Persist the deletion plan
before acting and keep it on timeout or runtime failure. Sweep unclaimed
records and orphaned labelled containers. List containers **before** reading
claims and records because ownership precedes creation. Reversing that
order could delete a new job. See the [cleanup model](../../crates/shoal-runner/specs/job_containers.qnt).

## Attested checks

A repository decides which full commands can [stand in for CI](../reference/ci.md#attested-checks).
Check the clean commit at admission and completion. A queued run can span
a commit, so verify that the command definition the wrapper read still
matches. Reject extra arguments, failures and runs readmitted after restart
without evidence of their initial state. Require push permission other than
deny so system jobs cannot attest their own checks.

Post a separate status because the forge overwrites the job's status when
it starts. Keep the required job and let it decide whether to skip steps.
The forge must know the commit first. Retry on push and PR polls, and let
the action wait through a poll. Losing an unpublished attestation on restart
is safe because the job runs normally.

## Proposals

GitHub container jobs, opt-in socket access for branch jobs, restores from
non-default PR base branches and additional forges remain proposals.
