# Setup and hooks

Readiness belongs to the worktree. The execution belongs to the space that
runs setup. Keeping these separate lets one space prepare several worktrees
without launching another agent or starting containers in each.

## Setup

Require write access and check ownership before running repository code.
Exclude other executions in the same worktree. Run setup through the
[execution wrapper](execution.md#the-execution-wrapper) with the space's
scope. Keep the wrapper alive during registration so waiting for Git cannot
look like a launch failure. If it exits before registration, discard the
registration.

The [ignored file copy](../reference/setup.md#copy-ignored-files) is part of
setup even without a script. A missing local setting can invalidate the
build just as a failed command can. Require a successful exit and
[proof that processes ended](daemon.md#proof-that-processes-ended)
before declaring the worktree ready.

### Failed setup

Keep the worktree, branch and leases for inspection. Leave the agent queued
without a slot. Persist the dependency on preparation until the post-setup
hook succeeds. This lets [a retry](../reference/setup.md#failed-setup)
reuse the original task and permissions. Resuming an agent cannot repair
setup.

A removal that begins during preparation decides whether the preparation
goes on. Its reservation can still be refused, and a failed removal keeps the
workspace. So a step's report, and the recovery of a lost worker, wait while
a removal reserves the workspace. A removal that deletes the workspace deletes
the preparation's record with it, and the preparation ends as removed. Nothing
is left to repair, and the space's number may soon name another space, so
the coordinator gets no alert and the waiting caller gets no recovery
commands. A removal that gives up leaves the report to the usual decision, so
a real failure keeps its alert and recovery steps.

## Hooks

Hooks run as the user outside tracked setup. Resolve an executable path
directly, without shell parsing or a PATH search. See the
[hook environment](../reference/setup.md#hook-environment).

| Hook | Ordering and failure |
| --- | --- |
| `pre_setup` | Run after ownership checks under a time limit. Exclude lifecycle and permit changes. Failure blocks readiness. |
| `post_setup` | Run after readiness and PR linking so the hook can influence launch. Failure leaves the worktree ready and the agent waiting. |
| `pre_remove` | Run on the [shared removal path](cleanup.md#the-removal-path) after commands stop. Failure keeps the workspace, so required teardown belongs here. |
| `post_remove` | Capture config and environment before deletion. Run the checkout's copy after releasing ownership. Failure warns because deletion cannot be undone. Never replay on restart. |

Skip removal hooks if the worktree is already gone.
