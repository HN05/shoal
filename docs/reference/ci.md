# CI

This file says what the `ci` commands do and how this machine runs a
repository's CI jobs. [Links and watches](../design/links.md) and
[runner and triggers](../design/runner.md) give the reasons.

```sh
shoal ci run deps.yml                    # start a workflow run on the workspace's branch
shoal ci run deps.yml --branch main --input level=full
shoal ci run https://github.com/team/tool/actions/workflows/ci.yml   # a workflow by its link
shoal ci rerun                           # rerun every failed job on the linked PR's head
shoal ci cancel --pr 12 --check rust     # cancel one running or waiting check of PR 12
shoal ci rerun 2765 --failed             # rerun a run's failed jobs
shoal ci cancel https://forge.example/team/repo/actions/runs/2765
shoal view ci2765                        # a run's state, its jobs and failed jobs' logs
shoal view ci2765 --job rust             # the whole log of the run's job rust, in any state
shoal view https://github.com/team/tool/actions/runs/12      # a run of another repository
shoal ci ls --workflow deps.yml          # the newest runs on the workspace's branch
shoal ci ls --pr 12                      # the runs on PR 12's head commit
shoal ci approve --pr 12                 # approve the runs waiting on PR 12's head
shoal ci rerun --pr 12 --repo shoal      # in a registered repository, without a workspace
shoal ci ls --space 5                    # a chat's linked PR's runs
```

## Where the commands act

A `ci` command acts from the space `--space` names. Without it, it acts from
the current workspace, then the [chat](chats.md) it runs in, then the current
registered checkout, then a space a picker offers.

Outside a space, the commands act as
[issue and PR actions](issues.md#where-commands-act) do: in the registered
checkout they run in, or in the repository `--repo` names. There, `ci run` and
`ci ls` take the repository's default branch. `rerun`, `cancel` and `approve`
record no event and need a run or `--pr`.

A chat acts in its repository's checkout with its own links:

- `ci run` starts on `--branch` or the default branch, and links the run.
- `ci ls` lists the runs on its one linked PR's head, or else on the default
  branch.
- `rerun`, `cancel` and `approve` act on its linked PR without `--pr`.

### What an agent acts on

A scoped process, a workspace's or a chat's agent, acts only in the
repository it runs in. It reads any run there. It starts runs only on the default branch and
on the branches of the workspaces its scope reaches, on any machine of the
hub. It reruns and cancels
only runs on those branches, and runs of a PR whose head is one of them, on
any commit of the PR.

### Another repository

A run's URL, or `--repo`, may name another repository, registered or not.
Such a command needs no workspace or checkout. Anyone reads that repository's
runs with `view ci` and `ci ls`. `ci ls` there lists the default branch's runs
without `--branch`.

`ci run`, `ci rerun`, `ci cancel`, `ci approve` and [`link ci`](links.md#ci-runs) act
there with your own logins, as merging does.

## Start a run

`shoal ci run` starts a workflow run on the workspace's branch, or the one
`--branch` names. Each repeated `--input NAME=VALUE` passes an input. The
daemon starts it as the [agent account](agents.md#agent-accounts), or with
your own logins in another repository.

`ci run` names the workflow by its file name or by a web URL:

- its page: GitHub's `…/actions/workflows/<file>` or Forgejo's
  `…/actions?workflow=<file>`;
- its file on a branch: `…/blob/<branch>/.github/workflows/<file>` or
  `…/src/branch/<branch>/.forgejo/workflows/<file>`.

A file's URL runs on its branch unless `--branch` names another. A URL of
another repository starts the run there, on its default branch unless a branch
is named.

Each forge starts a run its own way:

- GitHub, Forgejo and Gitea dispatch the named workflow file, or a GitHub
  workflow ID. The workflow needs a `workflow_dispatch` trigger.
- GitLab runs the branch's pipeline. It takes no workflow and passes the
  inputs to the pipeline's `spec:inputs`.
- Bitbucket runs the named custom pipeline, or the branch's own without one.
  It passes the inputs as variables.

A started run is a new run, not a rerun of a PR's checks. On GitHub and
GitLab, a run on the PR's head commit reports checks there as any run does.
Forgejo attaches a dispatched run to no commit. A failed check there stays
failed for `shoal view` and PR cleanup until `ci rerun` reruns it, on Forgejo
17 or later.

Inside a workspace or chat, Shoal [links](links.md#ci-runs) the run as opened, so
`shoal watch` reports when it finishes. It links only a run whose URL the forge
reports, on a forge where Shoal reads runs, which Bitbucket is not.

`--json` returns `workflow`, `branch`, the run's `url` where the forge reports
it, which GitHub and Gitea do not, and `linked`, which says whether Shoal
linked the run.

## Rerun or cancel

`shoal ci rerun` and `shoal ci cancel` act on one run, or on the checks of a
PR's head.

The forges differ in what they support:

- Forgejo 17 and later, GitHub and GitLab rerun.
- Forgejo before 17, Gitea and Bitbucket cannot rerun.
- Every forge but Bitbucket cancels.

`shoal forge capabilities` says what the repository's forge supports.

### One run

Given a run's web URL, as `ci run` or a check links it, or the number in that
URL, the commands act on that run.

`rerun` reruns every job of a finished run. With `--failed` it reruns only the
failed jobs:

- GitLab retries only the failed and cancelled jobs, with or without
  `--failed`.
- Forgejo, with `--failed`, reruns each failed or cancelled job, one by one,
  with the jobs that need it.

Forgejo's `--failed` refuses a run that has not finished, and names its jobs
still running or waiting. It also refuses the run of a PR whose head moved past
the run's commit: only a new run on the head checks the head, and Shoal's
runner [cancels](#jobs-in-the-queue) such a run. After the reruns, it reads the jobs again. It
fails, naming them, when the forge accepted a job's rerun but left it failed or
cancelled at the same attempt. Otherwise it prints the jobs it reran.

`cancel` cancels a running run. `--json` returns the run's `url`, the `action`
and the `jobs` rerun one by one, which is empty when the action took the whole
run.

### A PR's checks

Without a run, the commands act on the current head of the linked PR, or of
the PR `--pr` names. `rerun` reruns its failed CI jobs, and `cancel` cancels
its running or waiting ones. Each repeated `--check` instead selects one check,
by a [name](#check-names), which must be a CI job in that state. Checks of
other providers stay as they are.

The daemon acts through the forge's job API as the agent account. It records
an `item_changed` event once a request succeeds. A failed request stops the
rest.

Each forge reruns and cancels its own way:

- GitHub reruns a failed Actions job, or every failed job of a run when
  several of its jobs are selected, since a rerun starts a new attempt of the
  run. It refuses a rerun while another job of the run still runs. It cancels
  a job by cancelling its run.
- GitLab retries or cancels each job.
- Forgejo 17 and later rerun a failed job with the jobs that need it. When
  several of a run's jobs are selected, they rerun the run, which waits until
  none of its jobs runs. Forgejo cancels each check's run.

After Forgejo reruns a job alone, Shoal reads its run's jobs again, as
`--failed` does for [one run](#one-run). It fails when Forgejo accepted the
rerun but left the job failed or cancelled at the same attempt.

A check whose run ran on an older commit than the head is cancelled with it,
but never rerun: only a new run on the head checks the head.

`--json` returns `url`, `action` and the `checks` acted on.

### Check names

`--check` takes the name `shoal view` shows. Forgejo names a check
`<workflow> / <job> (<event>)`, such as `ci / rust (pull_request)`, and also
takes that name without the workflow, without the event, or without both, such
as `rust`. A name that is a check's full name selects that check. A shorter
name must select only one check: Shoal refuses one that selects several and
lists them. When no check has the name, the error lists the head's checks.

## Cancelled runs

With [`[ci] cancel_on_conflict`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
on, Shoal cancels a PR's waiting and running runs at its head once it reports
that head's merge conflict with the PR's base, as a `merge_conflict` update
does. It cancels only the runs the forge says ran for the PR, so a push or tag
run on the same commit stays. The PR must be rebased before it merges, so nobody uses their results.
The daemon of the workspace assigned the PR, or that opened it, cancels as the
user and records the runs it cancelled in the space's log as
`CI cancelled on conflict`. A PR that no workspace owns keeps its runs.

With [`[ci] cancel_superseded`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
on, each sync of the default branch cancels its waiting and running runs on
older commits of each workflow that has a run on its new tip. Only the newest
head's result says whether the default branch is broken. A run on a commit the
checkout has not fetched may be newer, so it stays. Every daemon of the
repository may cancel, since a repeated cancel changes nothing. Without the
option, those runs queue like any other. A space that follows its merge's runs
then follows a later run that contains the merge, as
[merge runs](links.md#merge-runs) says.

A forge that cannot cancel runs, such as Bitbucket, keeps them, and the daemon
logs the skipped cancel.

Whatever the option says, the runner starts a job of a conflicting PR head
last. [Tiers](queue.md#tiers) says how it ranks.

## View a run

`shoal view ci` shows a run's state, branch, workflow and jobs. A number after
`ci` names a run; a number alone never does.

A run's state is one of these:

- `waiting` until a runner takes a job;
- `running`;
- `failed`;
- `finished`;
- `cancelled` when the only jobs that stopped short were cancelled.

Once the run has finished, the view adds its result as the forge reports a
check's, such as `success`, `failure`, `cancelled` or `skipped`. Each job has
one of the same states, or `cancelled` when it was cancelled, and its result
once it has finished.

The view shows the log tails of the failed jobs as
[`shoal view`](links.md#failed-job-logs) shows a PR's. `--job` shows one job's whole log
instead, in any state. Of a longer log than 8 MiB, it shows the end that
[`shoal view`](links.md#failed-job-logs) keeps, marked as such. It names the
job by name, or by the ID the view lists beside it, since several jobs may share
a name.

`--json` returns the run's `url`, `state`, `result`, `branch` and `workflow`,
its `jobs` with their `id`, `name`, `state`, `result` and `url`, the `logs` it
read and the `errors` of those it could not.

## List runs

`shoal ci ls` lists the newest runs: ten, or up to 100 with `--limit`. It lists
the runs on the workspace's branch, on the branch `--branch` names, or on the
head commit of the PR `--pr` names. `--workflow` keeps one workflow file's
runs, except on GitLab, which does not take it. For each failed run it reads
the jobs, to give its state and result as `view ci` does.

`--json` returns each run's `url`, `state`, `result`, `branch` and `workflow`.

`view ci` and `ci ls` read any run of the repository as the agent account, on
every forge but Bitbucket.

## Runs that wait for approval

Forges hold the runs of PRs from forks and first-time contributors until a
maintainer approves them. Until then those runs report no checks.

`shoal view` lists an open PR's waiting runs in `waiting_runs`, each with its `url` and `workflow`. The text names how to
approve them. GitHub reports the runs it holds. Forgejo and Gitea mark them
among the head commit's runs. GitLab and Bitbucket hold none.

`shoal ci approve` approves one run, which must be waiting. With `--pr`, or
with neither for the linked PR, it approves every waiting run on the PR's
head, and fails when none waits. It acts with your login. A scoped process
acts as the agent account, as its space's
[`ci_approve` permission](modes.md#permitted-actions) allows. A proposed
approval names the runs it approves, so a run that starts waiting later, as
after a push, asks again. The daemon records an `item_changed` event.

Only GitHub approves through its API. Forgejo and Gitea approve in the web UI,
so there the command fails before any request.

`--json` returns the `approved` runs' URLs.

## Attested checks

A [`shoal run` of a command](run.md#attest-a-ci-check) that
[`[ci.attest]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
names posts the success status `shoal/attest/<check>` on the commit it
tested. Shoal ships the action `actions/attested`, which a job runs as its
first step. It waits up to `wait` seconds, 45 by default, for that status on
the commit, and sets its output `attested` to `true` once it finds it. The
job's other steps skip themselves on it, so the job succeeds early under its
own name, and a required check stays the same. Without the attestation, they
run as before.

```yaml
jobs:
  test:
    runs-on: linux
    steps:
      - id: attestation
        uses: HN05/shoal/actions/attested@main
        with:
          check: test
      - uses: actions/checkout@v4
        if: steps.attestation.outputs.attested != 'true'
      - run: cargo test --locked
        if: steps.attestation.outputs.attested != 'true'
```

On Forgejo, `uses` takes the action's full URL,
`https://github.com/HN05/shoal/actions/attested@main`. The action runs
`python3` and reads the statuses with the job's token. It reads the statuses
of the commit the job tests, `github.sha`, which is a PR's head on Forgejo.
On GitHub, a PR's job tests a merge commit that no run attests. A job that
accepts a run of the PR's head in its place passes
`commit: ${{ github.event.pull_request.head.sha }}`, and a change on the base
that breaks the merge then goes unseen. Anyone who may post a commit status
in the repository can attest a check, and a fork's PR cannot.

## Runner

The daemon runs a registered repository's CI jobs on this machine while
[`runner.enabled`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#runner)
is on for it. Use `shoal config set --repo r12 runner.enabled true` to run
jobs on this machine alone. A local value overrides the shared repository
setting. Use `shoal config unset --repo r12 runner.enabled` to restore the
value from the layers below.

### Turn the runner on

The runner acts with your own login, the `user_token` of the repository's
[forge host](issues.md#logins). That login must be allowed to administer the
repository's Actions.

On Forgejo, the daemon registers a runner for the repository and keeps the
runner's UUID and token in its state. Turning the setting off, or removing the
repository, deletes the runner on the forge. When the forge cannot be reached,
removal goes ahead, and a `runner_failed` alert names the runner to delete by
hand.

On GitHub, the daemon registers a single-use runner for each job instead.
Turning the setting on only checks that your login may.

The runner needs one of these:

- Forgejo 15 or later, with `forgejo-runner` on the daemon's `PATH`;
- GitHub, with the `bin` directory of an
  [`actions/runner`](https://github.com/actions/runner) installation on the
  daemon's `PATH`.

Otherwise, or when the forge refuses the registration, a `runner_failed` alert
says why and the runner takes no job. The daemon tries again five minutes
later, or when the config changes. Gitea and other forges report the
`run_jobs` capability as unsupported.

### Labels

By default, the runner registers these `runs-on` labels, which
[`runner.labels`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#runner)
changes:

- `shoal`: the job runs in a Shoal workspace, started from the
  [seed build](setup.md#seed-builds), with `SHOAL_WORKSPACE_PATH` set;
- `<os>`: `linux` or `macos`;
- `<os>-<arch>`, such as `linux-x86_64` or `macos-arm64`;
- `docker`: the job runs in containers, as [container jobs](#container-jobs)
  says. The runner registers it only on Forgejo, and only where a
  [container runtime](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#container-runtime)
  serves its API on this machine, on Linux and macOS alike.

The forge gives the runner a job whose labels are all among these, such as
`runs-on: [shoal, linux]`. A job with `runs-on: [shoal, docker]` runs in a
Shoal workspace with its steps in the job's image, as [workspace container
jobs](#workspace-container-jobs) says. Only a Linux machine whose container
runtime runs rootless takes it. Another machine leaves it to other runners,
and a `runner_failed` alert says why once. A job that asks only for `linux` or
`macos` may run on Shoal's runner or on any other runner with that label.

### Jobs in the queue

The jobs the forge holds for the runner's labels join the
[agent queue](queue.md) as `job` entries named `ci-<job>-<ID>`. A job ranks
with the spaces its run links, as [queue order](queue.md#queue-order) says.

The daemon reads the waiting jobs every ten seconds while a job could start,
and every minute while none can. New jobs then show in the queue. The entry
of a job the forge no longer lists leaves it, as when another runner took the
job or a cancel ended it.

Until the queue admits a job, any other runner may take it. `shoal queue
start` admits a job regardless of the limits. `shoal queue cancel` passes it
over and leaves it to other runners.

### Jobs in a hub

On a machine joined to a [hub](network.md#placement), the daemon reports the
waiting jobs it reads to the hub instead of queueing them. The hub's pool
keeps each job once, with one space and number, however many machines report
it, and `shoal queue` lists it after the machines' queues. The hub removes a
job once a report read after its last sighting no longer lists it, which frees
its number.

The hub offers a job to each machine whose runner polls the job's
repository for labels that cover the job's. A machine bids for a job its
[job admission](#job-admission) has room for, and the hub grants it to one
bidder: at once where one machine takes the job, else after a window of two
seconds, an `intermittent` machine with free room before an `always_on`
one. Under `placement = "local"`, the first bid wins. The winner queues the
job under the same space and number, and starts it first in the room its bid
held. No other machine lists it.

Until the forge's runner takes it, a machine gives back at once a job it won
and cannot start: when it pauses, goes away or announces a sleep or a
shutdown, or when its `runner.permit` pool filled meanwhile. The job
returns to the pool with its space and number. `shoal queue start` on a job
in the pool wins it for the calling machine at once and starts it there.
`shoal queue cancel` takes it out of the pool, which then ignores reports of
it for an hour.

A machine in no network, or whose hub does not answer within 3 seconds, queues
the jobs it reads itself, each in a space of its own. Once the hub answers,
its next report gives the pool the jobs it queued, with their spaces and
numbers, as this machine's claims, which it gives back as it gives back a
job it won.

The queue also passes over a PR's job once the PR has a newer head: at the
next read of the waiting jobs, whatever holds it back, or when the queue
admits it. A job that waits in the hub's pool has its run cancelled at the
next read of a machine that reported it. Shoal cancels its run on the forge as
you, unless the run has finished, so the run no longer holds the PR's checks. A
cancel that fails sends a `runner_failed` alert.

### Job admission

[`machine.max_jobs`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
caps the jobs that run at once, and `dynamic` sets no cap. Under every value,
jobs start through the [memory admission](queue.md#memory-admission) that
starts agents. A job's start delays the next agent's by the spacing between
starts, but a job waits for no spacing, since it reserves its whole expected
memory from its start. With no job, command or seed build running and memory
healthy, one starts whatever it is expected to use, since the agents beside it
free no memory by its waiting. It still waits where memory outside Shoal, with
the [margin](queue.md#memory-and-rank) kept for its growth, leaves too little
for its central prediction. Where that prediction fits but its margin does
not, it starts with what is left, and a stop past that raises its estimate.
Low disk holds back every job, the first too.

A job is expected to use a central prediction of the resident memory it
reaches, plus a margin for how far its predictions miss, by repository,
workflow and job name:

- The central prediction is the median peak of its latest 20 whole runs.
- Each run with whole runs before it records how far it missed their median,
  in bytes. The margin covers nine in ten of the job's latest such errors, and
  at least nothing. A job with fewer than 10 errors borrows those of every job
  and command of its repository.
- A run stopped or killed by the kernel's OOM killer after its peak passed the
  estimate it started at needed more than it reached, whatever stopped it,
  such as load protection, `shoal stop`, a sleep or a shutdown. Until a whole
  run follows, the central prediction is at least its peak. Its miss joins the
  job's errors. A stopped job thus waits for more than it reached before it
  starts again.
- A run stopped within its estimate counts for nothing.
- A runner that ends without taking its job records no run: one GitHub
  registered whose hook reported no job, or a `forgejo-runner` whose job's log
  names no runner of this machine.
- A job that has not run, or whose repository has no errors yet, has no
  estimate. It counts at what a starting agent counts at, starts whatever it
  needs while no other job, command or seed build runs, and never starts ahead
  of one that waits ranked above it. The builds ranked below it wait until it
  starts.

`shoal queue` names a waiting job's estimate, its margin, and whose runs and
errors set them. The [design](../design/queue.md#expected-memory) says why.

Until its runner ends, a job reserves what it is expected to use beyond what
its workspace holds now. On Linux that is the working set of the scopes its
work runs in, as its peaks count it. Elsewhere, and where it runs in no scope,
it is the latest usage sample. Before either reading it reserves all of it.

### Jobs at once

While memory protection reads memory, a `shoal` job whose estimate is known,
or a `[shoal, docker]` one, runs its builds under a make jobserver of its own.
`CARGO_MAKEFLAGS` names its fifo, in the temporary directory of the job's
space, so cargo and rustc
follow it over their own `-j`. `MAKEFLAGS` stays unset, since make before 4.4
fails on a fifo's path: make and ninja run as many jobs as they choose. The
job starts with one job, so it waits only until one job fits, and Shoal adds
and takes back jobs as memory allows, as for a
[command](run.md#jobs-at-once). The curve of its recorded run keeps the jobs
it ran. The [design](../design/runner.md#a-jobs-steps-reach-its-jobserver)
gives the reasons.

Shoal reserves no CPU for a job. Instead, under `dynamic`, a job beside running ones waits
while the machine's CPU has been busy at or above `[machine.overload.warning]
cpu_used_percent`, on average over its `cpu_sustained_seconds`, niced time
included. It also waits while the CPU has not been read that long. The first
job starts whatever the CPU reads.

A job also waits for a permit of the pool
[`runner.permit`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#runner)
names.

### Run a job

An admitted job runs the forge's runner as a tracked execution, at the
[work's priority](load.md#priorities). A job that carries `shoal`
runs in a disposable workspace at the job's commit, fetched from its PR's or
branch's ref, or else by commit. The workspace takes the job's own space,
and its directory takes its queue entry's name. It skips setup and starts from the
[seed build](setup.md#seed-builds) like any workspace, so the job rebuilds
only what its commit changed.

A [container job](#container-jobs) without `shoal` checks out its own code in
its containers, so it gets no workspace: it runs in its own space as it is,
with no fetch and no checkout. Its runner runs in the job's directory under
the state directory.

On Forgejo, the runner is `forgejo-runner one-job --handle <handle>`. A job
whose labels include `docker` runs with each label on the Docker backend, as
[container jobs](#container-jobs) and
[workspace container jobs](#workspace-container-jobs) say, and every other job
with each label on the host backend.

On GitHub, the runner is a just-in-time runner for the labels. It runs from a
copy of the installation in the job's directory under the state directory,
cloned where the filesystem clones files and copied otherwise. Keep the
installation updated, or each copy updates itself before its job.

GitHub gives that runner any job its labels match. A job of another run than
the admitted job's waits before its first step, until the daemon moves the
workspace to that run's commit. Shoal then lists, counts and cancels it as the
job the runner took. A workspace that cannot move fails the job.

A job's steps get its workspace's environment, its scope token, `TMPDIR`,
[`[env]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#environment)
and the variables its [presets](setup.md#build-tool-presets) give jobs. They
get no agent secrets and no forge login besides the token the forge gives the
job. Its scope holds every [permission](modes.md#the-system-mode) at `deny`, so
a step's `shoal pr open`, `shoal issue open` or `git push` to the repository's
remotes is refused, and nothing it does reaches your approvals.

### Write a job for the runner

`forgejo-runner`'s host backend starts each step in a directory of its own,
not in the job's workspace. A job for this runner therefore names the
workspace as its working directory, and has no checkout step, since the
workspace has the commit already.

Shoal gives every job's steps, and its `env` context, `SHOAL_WORKSPACE_PATH`
and `SHOAL_SPACE`. With them, one job that asks only for `linux` serves this
runner and other Linux runners.
On GitHub, a job-started hook gives the steps these variables after the job's
defaults are read. The job's default working directory there is the workspace,
so the same job works:

```yaml
jobs:
  rust:
    runs-on: linux
    defaults:
      run:
        working-directory: ${{ env.SHOAL_WORKSPACE_PATH }}
    steps:
      - uses: actions/checkout@v4
        if: ${{ !env.SHOAL_SPACE }}
      - run: cargo test --locked
```

### Container jobs

A job with `runs-on: docker` runs as on any Forgejo Docker runner, and the
workflow and the image need nothing of Shoal. Its steps run in its
`container:` image, else in
[`runner.default_image`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#runner),
as the image's user, with the job's own checkout in Docker volumes. Its
`services:` run beside it on a network of the job's own.

Shoal adds no mount, variable or file to its containers. None of them gets the
runtime's socket, so a step that builds an image or starts a container of its
own fails. Its containers carry two labels: `shoal.space`, the job's space,
and `shoal.daemon`, the daemon's state directory. With them, Shoal finds the
job's containers, and only those.

The job's containers count in its space's usage, which `shoal list`
shows, and in what admission learns the job uses. Load protection counts them
when it picks the work to stop.

Once the job ends, however it ends, Shoal removes its containers with their
volumes and networks. A stop or a cut-off removes them once it has stopped
the runner. The runner's next pass removes what a crash left: the containers of
this daemon's jobs that no claim holds. Shoal removes a job's containers through
the API that started them, also after `machine.containers.runtime` or the
Docker context changes, and retries a removal while that API does not
answer. forgejo-runner reaches that API through a socket in the job's
directory, which records what each create makes before the runtime makes it.
So Shoal also removes the volumes and networks of containers that the runner
deleted itself before it ended.

The job runs in its own space, without a worktree, as
[Run a job](#run-a-job) says.

### Workspace container jobs

A job with `runs-on: [shoal, docker]` runs in a Shoal workspace, as a
`shoal` job does, with its steps in its `container:` image, else in
`runner.default_image`. The image needs only its toolchain and `/bin/sh`.
The workspace starts from the [seed](setup.md#build-in-an-image) built in
`[setup.seed] image`, while that image's ID is the one the seed was built in,
and otherwise without a seed. Shoal cannot see a job's own image before the
job starts, so a job in another image may start from outputs that do not fit
it. Shoal tells you of such a job, by its image's name, once for each pair of
names.

Shoal mounts the workspace, the repository's Git directory, its shared caches
and the job's `TMPDIR` into every container of the job, each at its host
path, so Git works in the workspace there. The steps
and the `env` context get the variables a `shoal` job's steps get, such as
`SHOAL_WORKSPACE_PATH`, `[env]` and `CARGO_INCREMENTAL=1` from the Cargo
preset, so `{cache.NAME}` and the presets' wrappers work unchanged. The
Cargo preset also gives them a [shared `CARGO_HOME`](setup.md#cargo), of
which a fork's PR gets its own copy. A
preset's `PATH` prefix stays out. The containers get no other mount, no scope
token and no runtime socket. A workspace or cache whose path holds a colon
cannot be mounted, and its job fails to start.

Only Linux runs such a job, and only with a rootless Docker or Podman, which
maps the container's root to you. An image that expects root works, and the
files the job writes are yours, so Shoal removes the workspace as any other.
A step that runs as another user of the image writes files that are not
yours.

The workflow holds what is Shoal's: the workspace as its working directory,
and no checkout step.

```yaml
jobs:
  rust:
    runs-on: [shoal, docker]
    container:
      image: rust:1
    defaults:
      run:
        working-directory: ${{ env.SHOAL_WORKSPACE_PATH }}
    steps:
      - run: cargo test --locked
```

Its containers carry the labels, count in the usage and go at the job's end
as [container jobs](#container-jobs) says.

### Cache

`actions/cache` and the setup actions' caching work on Forgejo's jobs, host
and container jobs alike. The daemon serves the cache: one server per
machine, which every job's runner reaches. A job restores what an earlier
job of the same repository saved on this machine. A job on another machine
misses, and saves its own copy there.

Entries are scoped by the ref of the job's run, as on GitHub:

- A job restores its own ref's entries, then the default branch's.
- It saves under its own ref alone. A PR's job saves under the PR's ref,
  so a fork's PR never saves what a branch's job restores.
- A run that names no ref saves nothing.

The entries live in the repository's
[shared cache](setup.md#shared-caches) `runner.actions`, so
`shoal cleanup caches` empties them with the others. No size limit applies:
[disk cleanup](load.md#disk-cleanup) deletes the least recently used
entries when it needs space. While the daemon restarts, a job's cache steps
miss and save nothing.

### Where a job shows

A waiting job has a space of its own, with a number, from the time the
runner queues it. `shoal queue` and the queue part of `shoal list` show that
number on the job's row, and `shoal queue start <n>` and
`shoal queue cancel <n>` take it, and `shoal log <n>` reads its space while
it waits and runs. `shoal status <n>` prints the waiting job's
[status line](workspaces.md#status-lines). The job runs in that same space,
so it keeps its number until it ends. A job that leaves the queue unclaimed,
as another runner took it, its run was cancelled or superseded, or it was
passed over, frees its number at once.

While the job waits, its space stays out of `shoal list`'s tree. `shoal
list` shows a running job's space, a workspace or the job's own space, below
the first workspace that links its run's PR, or that owns the branch the run
ran on. The row shows the job and what its processes use.

The `usage` section of every space that links the run's PR, and of the
workspace that owns its branch, lists the job. It lists each job still
waiting to start as a `waiting job`, with what holds it back, as
`shoal queue` shows it.

The job's space is a child of the [system
space](../design/spaces.md#the-system-space), not of any of them, and no
agent's scope there reaches it. `shoal list --hidden` lists the system space,
and shows the job's space below it instead.

### How a job ends

Once the job's execution ends, however it ended, Shoal removes the job's
[containers](#container-jobs) and stops what its steps left running in the
job's space. A `job_ended` event in the space's
[log](log.md) names them. The space then goes, whatever it holds, with its
permit and its temporary directory. A removal that fails is tried again until
it succeeds.

The runner can also outlive its job:

- When a runner is still running a minute after the forge reports the job's
  run finished, cancelled or timed out, Shoal ends it. This happens when a
  process a step left behind holds the runner's output open. Shoal stops every
  process of the job's space, including leftovers in other process groups
  or whose parent exited, then the runner, and records a `job_ended` event.
- Once a GitHub runner has waited a minute without a job, while no job waits
  for its labels, Shoal deletes it.
- When the forge no longer lists a `forgejo-runner`'s job as waiting, Shoal
  stops the runner at the read that sees it, if the job's log names another
  runner as the one that took it, or the job ended before any runner took it.

The space of such a runner goes as well.

A job that cannot start is passed over with a `runner_failed` alert, and its
space goes. So is a job whose checkout failed, or that a restart cut
short. After a daemon restart, a job whose runner is gone goes the same way,
and the forge times it out.

The daemon's log records each stop of a job's runner, with the job, its run,
what stopped it and whether the run or the job was cancelled.

### Stop a job

[Load protection](load.md#stopped-ci-jobs) may stop a running job. Disk protection never
does, and the workflow's `timeout-minutes` bounds the job.

`shoal stop` on the job's space, and `shoal ci cancel`, cancel the job's
run on the forge, which cancels each of its jobs. The forge's runner then stops
the job, and its space goes. `shoal stop` says which run it asked the
forge to cancel, in `cancelled_run` with `--json`.

`shoal rm` of a running job's space and `shoal daemon stop` cancel the run
before they stop the runner. A signal to the daemon, a
[restart](daemon.md#exits-that-keep-work-running) and the service manager's
stop of the service after the daemon exited leave the job running for the next
daemon.

### Cut off by sleep or shutdown

These cut a job off on every machine:

- the machine going to sleep;
- the stop before a system shutdown;
- a hangup or terminate signal to the job's wrapper, as a logout or a shutdown
  sends.

Shoal stops and retries the job as [load protection](load.md#stopped-ci-jobs)
does. Any runner can take the retry. A `jobs_rerun` alert names each job
Shoal retries after sleep or shutdown.

On a machine joined to a [hub](network.md), a sleep or shutdown hands the jobs it
cut off to the hub. The hub reruns them while the machine is away, through its
own machine or another connected one with your login for the run's forge. The
machine never reruns them itself once it is back.

On a signal to the job's wrapper, the daemon cancels the job before the
wrapper stops the runner. The runner may report its job first. When the daemon
does not answer within 15 seconds, the wrapper stops the runner without the
cancel and says why in the job's log.

A job on a machine that sleeps or drops without announcing it runs until the
forge times it out.
