# CI

Use `ci run` to start a new workflow and `ci rerun` to repair failed
checks. On Forgejo a dispatch cannot clear an existing PR failure.

```sh
shoal ci ls --pr 12
shoal view ci2765
shoal view ci2765 --job rust
shoal ci rerun 2765 --failed
shoal ci rerun --pr 12 --check rust
shoal ci cancel --pr 12
shoal ci run deps.yml --branch main
```

## Where the commands act

Select a space with `--space`. Otherwise Shoal uses the current space or
registered checkout, then offers a picker.

| Context | Default for run | Default for ls | Rerun, cancel or approve |
| --- | --- | --- | --- |
| Workspace | Workspace branch | Workspace branch | Linked PR |
| Space without a worktree | Default branch | Sole linked PR's head or default branch | Linked PR |
| Registered checkout outside a space | Default branch | Default branch | Supply a run or `--pr` |

### What an agent acts on

An agent can read any run in its repository. It can start, rerun or cancel
on the default branch and workspace branches in scope across the hub.
Rerun and cancel also reach runs of a PR with such a head branch, subject
to the [commit checks](#rerun-or-cancel). [Approvals](#runs-that-wait-for-approval)
have their own permission.

### Another repository

Use a run URL or `--repo` to read another repository without a checkout
or registration. `ci ls` defaults to its default branch. Cross-repository
writes, including [linking](links.md#ci-runs), require your own login.

## Start a run

Pass `--branch` to override the branch and repeat `--input NAME=VALUE` for
workflow inputs. Shoal normally uses the [agent account](agents.md#agent-accounts).

- GitHub, Forgejo and Gitea need `workflow_dispatch`. Supply the file name
  or, on GitHub, a workflow ID.
- GitLab takes no workflow name. It runs the branch pipeline with
  `spec:inputs`.
- Bitbucket takes an optional custom pipeline name and passes variables.

GitHub and Forgejo also accept workflow page URLs
(`…/actions/workflows/<file>` or `…/actions?workflow=<file>`) and workflow
file URLs (`…/blob/<branch>/.github/workflows/<file>` or
`…/src/branch/<branch>/.forgejo/workflows/<file>`). File URLs select their
branch unless overridden.

Check `linked` in JSON before relying on completion alerts. A space
[links](links.md#ci-runs) a readable run when dispatch returns its URL. GitHub
and Gitea omit the URL. Bitbucket lacks run reads.

## Rerun or cancel

**Cancellation can end other jobs in the same run.** Check
`shoal forge capabilities` before relying on a forge-specific operation.

### One run

Pass a run URL or its number. Cancel stops an active run. Rerun starts
a finished run again. Use `--failed` to narrow it.

- GitLab always retries failed and cancelled jobs only.
- Forgejo 17+ with `--failed` retries failed and cancelled jobs individually
  with their dependents. Wait for all jobs to finish. If the PR head
  moved, run checks on the new head instead.
- GitHub supports full and failed-only retries. Older Forgejo and Gitea
  can cancel only. Bitbucket supports neither operation.

### A PR's checks

Omit the run to select the linked PR or use `--pr`. Rerun targets failed
CI checks and cancel targets running or waiting ones. Repeat
[`--check`](#check-names) to narrow the selection. A stale run can be
cancelled but cannot validate a newer head. A failed request stops the
remaining requests.

| Forge | Rerun | Cancel |
| --- | --- | --- |
| GitHub | Wait for completion. Selecting multiple jobs in a run retries all its failures. | Entire run |
| Forgejo 17+ | One job includes dependents. Multiple jobs rerun the whole run once idle. | Entire run |
| GitLab | Selected jobs | Selected jobs |

After an individual Forgejo retry, Shoal reports an error if the same
attempt remains failed or cancelled despite an accepted request.

### Check names

`--check` takes the name `shoal view` shows. Forgejo names a check
`<workflow> / <job> (<event>)`, such as `ci / rust (pull_request)`, and also
takes that name without the workflow, without the event, or without both, such
as `rust`. A name that is a check's full name selects that check. A shorter
name must select only one check: Shoal refuses one that selects several and
lists them. When no check has the name, the error lists the head's checks.

## Cancelled runs

Two [CI settings](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci)
can cancel waiting and running work as the user.

- `cancel_on_conflict` applies when the owning workspace reports a PR
  conflict. Only PR runs at that head qualify. Push and tag runs remain.
  Look for `CI cancelled on conflict` in the space log.
- `cancel_superseded` applies at default branch sync. A workflow must
  already have a run on the new tip before Shoal cancels older runs.
  Unfetched commits stay because they may be newer. See [merge runs](links.md#merge-runs).

Unsupported cancellations are logged. Conflicting heads still rank
[last](queue.md#tiers) with cancellation disabled.

## View a run

Use `shoal view ci2765` or a run URL. A bare number selects another kind
of item. The view shows branch, workflow, run and job states, final results
and [failed log tails](links.md#failed-job-logs). Pass `--job` with the
name or listed ID for any job's log. Use IDs for duplicate names. Logs
over 8 MiB show the end with a truncation notice. JSON separates logs
from read errors.

## List runs

`shoal ci ls` shows ten recent runs. Set `--limit` up to 100 and choose
a branch with `--branch` or a PR head with `--pr`. Filter by file with
`--workflow` except on GitLab.

## Runs that wait for approval

If a fork or first-time contributor's PR shows no checks, look for
`waiting_runs` in `shoal view`. Review the code before allowing it to run.

- On GitHub, use `shoal ci approve` with a waiting run, or `--pr 12` for
  all waiting runs on that head. With neither, it uses the linked PR.
- On Forgejo and Gitea, approve in the web interface.
- GitLab and Bitbucket report no held runs here.

Approval uses your login. Agents use the agent account under
[`ci_approve`](modes.md#permitted-actions). A proposal covers the named
runs only. New runs require fresh approval.

## Attested checks

Map a [full local command](run.md#attest-a-ci-check) to a check in
[`[ci.attest]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#ci).
Run the action first and guard **every** remaining step. It waits up to
45 seconds by default for `shoal/attest/<check>`. Without that status the
job runs normally. The required job keeps its name.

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

### Turn the runner on

**Host jobs execute as your user, including code from forks.** Enable
only for trusted repositories. Shoal permissions cannot isolate files
readable by your operating system account.

Your [forge login](issues.md#logins) needs Actions administration rights.
Put `forgejo-runner` for Forgejo 15+ or the `bin` directory of GitHub's
[actions/runner](https://github.com/actions/runner) on the daemon's PATH.
Keep GitHub's installation current to avoid per-job updates.

```sh
shoal config set --repo r12 runner.enabled true
```

This overrides [runner settings](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#runner)
on this machine. Set false to disable or use
`shoal config unset --repo r12 runner.enabled` to inherit again.

Forgejo registers one runner per repository. Disabling it or removing
the repository unregisters it. If unreachable, follow the `runner_failed`
alert to delete it manually. GitHub registers per job. On registration
failure check the alert. Shoal retries after five minutes or a config change.

### Labels

By default, the runner registers these `runs-on` labels, which
[`runner.labels`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#runner)
changes:

- `shoal`: the job runs in a Shoal workspace, started from the
  [warmed caches](setup.md#warmed-caches), with `SHOAL_WORKSPACE_PATH` set;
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

The forge may cancel a job that waits too long for a runner. Forgejo does so
after `ABANDONED_JOB_TIMEOUT` in the `[actions]` section of its `app.ini`,
24 hours by default, and its check then reads `Has been cancelled`. Check or
raise that setting on the server if jobs wait that long. Shoal does not rerun
such a job: use [`shoal ci rerun`](#rerun-or-cancel). A PR in the merge queue
whose own check this cancels [keeps its place](issues.md#through-the-merge-queue)
meanwhile.

Until the queue admits a job, any other runner may take it. `shoal queue
start` admits a job regardless of the limits. `shoal queue cancel` passes it
over and leaves it to other runners.

An admitted job that cannot start, or is not ready to run within ten minutes,
gives its memory back. Shoal passes it over and sends a `runner_failed` alert.

### Jobs in a hub

[Hub placement](network.md#placement) lists pooled jobs after machine
queues. Machines with matching labels bid once the job fits beside their
running work. The winner keeps the job's number and reserved capacity. Local
placement takes the first bid. Otherwise the hub favors intermittent machines.
[Pool bids](queue.md#pool-bids) shows what a bid reserves.
If the hub takes over three seconds to answer, the machine queues locally
and reconciles on reconnect.

A machine that becomes unavailable or loses a permit before starting
returns the job. Use `shoal queue start` to claim a pooled job here.
`shoal queue cancel` suppresses it in the pool for an hour.

Regardless of placement, the runner passes over stale PR jobs and asks
the forge to cancel their runs as you. Check `runner_failed` alerts if
outdated runs linger.

### Job admission

Use `shoal queue` to see what blocks a job, its memory estimate and the
runs behind it. Check these limits before forcing a start.

- [`machine.max_jobs`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#machine)
  caps concurrent jobs. With `dynamic`, additional jobs wait for a full
  CPU sample below the sustained warning threshold, including niced time.
  The first job skips this CPU check.
- Low disk can block even the first job. A configured `runner.permit`
  also requires a free pool permit.
- [Memory admission](queue.md#memory-admission) reserves estimated usage
  beyond what the job already holds. Estimates use recent peak memory by
  repository, workflow, job and `runs-on` labels plus a margin for
  prediction errors.
  Cutting a job short above its estimate raises the next prediction.
  See [expected memory](../design/queue.md#expected-memory).
- Without other jobs, commands or seed builds, a job can start with less
  margin if memory is healthy. External memory use must still leave room
  for its central prediction. Unknown jobs use the starting agent budget
  and wait behind higher-ranked builds.

### Jobs at once

With memory readings and a known estimate, workspace builds can start
with one token and gain or return tokens like a [command](run.md#jobs-at-once).
Cargo and rustc use the [jobserver](../design/runner.md#a-jobs-steps-reach-its-jobserver)
through `CARGO_MAKEFLAGS`. Make and Ninja choose their own concurrency.

### Run a job

Host steps in a `shoal` workspace start at the job commit with the
[warmed caches](setup.md#warmed-caches) and skip setup. They inherit workspace
settings, preset variables, TMPDIR and a scope token with
[all permissions denied](modes.md#the-system-mode). Shoal supplies no
agent secrets or forge credentials beyond the forge's job token.

GitHub may assign a different matching job. Shoal moves the workspace
to the actual commit before steps start or fails the job.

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

Plain Docker jobs need their own checkout. They receive no workspace,
Shoal variables or runtime socket. Steps cannot start sibling containers
or build images through the host runtime. Shoal counts container usage
toward admission and [cleans up](#how-a-job-ends) through the original
runtime even if you switch contexts.

### Workspace container jobs

A job with `runs-on: [shoal, docker]` runs in a Shoal workspace, as a
`shoal` job does, with its steps in its `container:` image, else in
`runner.default_image`. The image needs only its toolchain and `/bin/sh`.
The workspace starts from the [caches warmed](setup.md#warm-in-an-image) in
`setup.image`, while that image's ID is the one they warmed in, and
otherwise without them. Shoal cannot see a job's own image before the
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

Find the space number in `shoal queue`. Use it with `shoal log`,
`shoal queue start` or `shoal queue cancel`. A running job keeps its
number. `shoal list` groups it with a linked workspace when possible.
Use `--hidden` to see its actual parent, the system space.

A job's steps can't notify anyone. Shoal refuses `shoal send`, `thread open`,
`done`, `ready`, `progress --add-blocker` and assigning an issue from them. A
port or resource they find taken is reported to the step alone. Shoal reports
a job's failures itself.

### How a job ends

Shoal stops leftover processes and removes containers, volumes, networks,
temporary files and the disposable space. Save artifacts before the job
ends. Failed cleanup retries. Check `job_ended` in the [log](log.md) for
leftovers and `runner_failed` alerts for startup or checkout failures.

Shoal stops runners still alive a minute after the forge reports the run
finished. If the runner disappears during a daemon outage the forge may
have to time out the job.

A job whose end Shoal cannot settle, such as one whose processes a dead
mount keeps from stopping, keeps its place on the machine until a later
pass gets through, and a `runner_failed` alert names it, its space and the
error once. The place frees once that error clears and a pass ends the job.
The machine's other jobs end, start and are polled as usual.

### Stop a job

[Load protection](load.md#stopped-ci-jobs) and critically low disk space
can interrupt a job for retry. Set `timeout-minutes` in the workflow to
bound runtime.

`shoal stop` on the job's space, and `shoal ci cancel`, cancel the job's
run on the forge, which cancels each of its jobs. The forge's runner then stops
the job, and its space goes. `shoal stop` says which run it asked the
forge to cancel, in `cancelled_run` with `--json`. On Forgejo, `shoal ci
cancel` then reads the run's jobs and fails, naming each job the forge left
running or waiting. The jobs it cancelled leave the queue and the pool at the
next poll.

`shoal rm` of a running job's space and `shoal daemon stop` cancel the run
before they stop the runner. A signal to the daemon, a
[restart](daemon.md#exits-that-keep-work-running) and the service manager's
stop of the service after the daemon exited leave the job running for the next
daemon.

### Cut off by sleep or shutdown

Announced sleep, shutdown and a hangup or termination signal to the
wrapper trigger [job retries](load.md#stopped-ci-jobs). Any runner can take
a retry. Before sleep or shutdown a joined
machine hands retries to its hub and retains any the hub cannot accept.

Shoal reports each step to those it concerns:

- You and the agents on the machine get a `job_cut_off` alert, which names the
  job, the machine and the cause.
- Once the job runs again, each space that follows its run or PR, or owns its
  branch, gets a `job_rerun` update, on any connected machine.
- You get one `jobs_rerun` alert for the jobs that ran again together.

If the daemon fails to answer a signalled wrapper within 15 seconds, the
wrapper stops the runner without cancellation and logs why. An unannounced
disconnect can leave the job waiting for the forge timeout.
