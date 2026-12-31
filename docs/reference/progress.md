# Progress

Run `shoal progress` to see the current plan and what blocks it.
Report a milestone with a status line. Add a blocker when work must
wait for something Shoal can track.

```sh
shoal progress "Reproduced the timeout on large queries"
printf '%s\n' '- [x] Reproduce' '- [ ] Fix the timeout' | shoal progress --steps
shoal progress --add-blocker i1468 --step 2 --reason "Waiting for the query fix"
shoal progress
shoal progress --remove-blocker i1468 --step 2
```

An empty status (`shoal progress ""`) clears the line. Empty input to
`--steps` clears the plan. Check [step blockers](#blockers) before
replacing a plan.

## Status line and steps

Each space keeps its agent's progress. Progress is a status line in the
agent's own words and the steps of its plan, each done or not.

- The status line and each step name are one line of at most 512 bytes,
  without control characters, as an alert's text.
- A plan keeps its first 50 steps.
- The current step is the one the agent's plan tool marks in progress. Without
  one, it is the first step that is not done.

Progress lasts until it is replaced or the space is removed. It survives
daemon restarts and agent exits, so a completed space still shows where its
work ended. [`shoal done --summary`](completion.md#assignment-completion)
sets the status line.

## Steps from plan tools

Claude Code's and Codex's plan tools set the steps through `PostToolUse` hooks.
Shoal registers these hooks with the [alert hooks](alerts.md#delivery-hooks). They run
`shoal internal plan --integration <name>` with the hook event on stdin.

- `TodoWrite` and `update_plan` replace the steps.
- `TaskCreate` and `TaskUpdate` add or change one task by its ID. Creating an
  ID the plan already has starts a new plan.

A subagent's plan tool changes nothing. Happy sessions register no hooks.

Other agents set the steps with `--steps`. It reads a markdown task list, one
`- [ ] name` or `- [x] name` per line.

## Blockers

Use `--add-blocker` with a one-line `--reason`. Repeating the addition
updates the reason. Use the same target with `--remove-blocker`.

| Target | Example | Also accepts |
| --- | --- | --- |
| Issue | `i42` | Issue URL or bare number |
| Pull request | `pr42` | PR URL |
| CI run | `ci42` | Run URL |
| Space | `s42` | Permanent space ID |

A space-wide blocker stops work on the whole plan. Use `--step N` on
both commands to limit the wait to one numbered step. If all remaining
steps have blockers, the space is blocked too.

Step blockers follow the tool's task ID or, without an ID, the step
name. Shoal recognizes a rename in place if the plan length stays the
same, the old name disappears and the new name is unique to the new
plan. Dropping a step drops its blocker. Check the undo command in the
agent's notice when a blocker moves or disappears. A dropped blocker
starts a turn so the agent can restore the wait.

Check `shoal log` for `blocker_added` and `blocker_removed`. The
coordinator receives `space_blocked` once when work becomes blocked
and again only if it clears and becomes blocked again.

### Edit space blockers

Use `shoal set [SPACE]` for a space you control. Repeat `--add-blocker` and
`--remove-blocker` to change several waits at once. An optional one-line
`--reason` applies to all additions. For example,

```sh
shoal set s119 --remove-blocker i4626 --add-blocker i4630
shoal set s90 --add-blocker s91 --reason "Wait for the new prerequisite"
shoal progress --space s90
```

Use [the same targets as start](queue.md#blockers). Numbers refer to the
target space's repository. Its `blocker` section and `shoal progress --space`
show the blockers, including waits from the launch. Use a blocker's `target` in
JSON to remove it. Removing an inherited issue dependency tells only this
space to ignore it. The edit leaves plan steps and their blockers alone.

A swap never releases work between changes. A blocked space waits before
preparing or launching. Preparation already running continues. A running
agent hears about an external edit and finishes its turn. The usual
[blocked sleep rules](#a-blocked-agent) apply. Editing a stopped space leaves
it stopped.

You can also edit a start in the [hub's pool](network.md#the-pool).
The hub saves the whole change before a machine can claim the start.
Machines check the new blockers before bidding. Removing the last blocker
lets an unstopped start compete for a slot. Once a machine claims the
start, Shoal sends edits to that machine. If the machine is offline or
still recording the start, retry the edit when the machine is ready.

### Blockers stay in Shoal

Local waits appear in progress and optionally in the
[draft PR](#progress-in-draft-prs). They leave issue dependencies alone.
Use [`shoal issue edit --add-blocker`](issues.md#blockers-of-an-issue)
to make the dependency apply to everyone implementing an issue.

### When a blocker clears

Shoal checks blockers every 30 seconds. A blocker clears once:

- an issue closes, or a workspace of the space's repository that links it is
  done.
- a PR merges or closes.
- a workspace is done at its current HEAD, or a space without a worktree is
  done, even if Shoal removes the space before the next check.
- a CI run passes, as after a rerun. It also clears once the newest finished
  run of its workflow on the default branch passes and started after it,
  whatever branch the blocking run was on.

Removing unfinished work keeps its dependents blocked. Use the permanent
ID shown by `shoal progress --space s123`. To replace the removed space
with s130 without letting s123 start between edits, run

```sh
shoal set s123 --remove-blocker 4b08d9d4-cbd0-4390-a651-4acf63da0028 --add-blocker s130
```

Omit `--add-blocker s130` to release the wait. Restoring the original
space lets Shoal follow its completion again.

Shoal removes each cleared blocker as a `blocker_cleared` event that names what
cleared it. It tells the space's agent what cleared and what still blocks the
space. A failed lookup keeps the blocker and shows why as its `lookup_failed`
until a lookup succeeds.

### A blocked agent

In a mode with `implements = true`, Shoal also blocks work when the space
has assigned issues and each has an open blocker. Shoal groups these dependencies by assigned issue. Edit the issue to
change them for everyone or [edit space blockers](#edit-space-blockers)
to ignore one locally. When an assignment can proceed, independent
local waits still apply.

Once a blocked space's agent ends a turn, with no work of its own still
running, Shoal stops it as an [idle stop](sleep.md#idle-sleep) does. It keeps
the agent's session and queues its restore.

Shoal waits for you first only while you are
[engaged](sleep.md#engagement) with the agent, such as after you wake it on
its sleep screen or attach to it. It then waits as long as an idle agent you
are engaged with does. Otherwise it stops the agent at once.

- The restore waits until nothing blocks the space, or until an alert that
  wakes the agent arrives: a thread post, a message from you or its
  coordinator, its `shoal sleep` timer, or a ready mark, completion or
  blocked notice of a space below. `shoal queue` lists it with what blocks
  it.
- Activity on the agent's own issues and PRs, and the reminder that it has
  stayed idle, wait with the restore and reach it with the next one.
- Once nothing blocks the space, the restored agent's first message names
  what cleared.
- An agent an alert restores is told that it is still blocked, on what, and
  to drop a blocker that no longer applies with
  `shoal progress --remove-blocker`. Once that turn ends with the space still
  blocked, Shoal stops it again.
- The waiting restore keeps the space from cleanup, as other automatic
  restores do.

`shoal resume` restores the agent at once and tells it what still blocks the
space. `shoal stop` cancels the waiting restore, as it cancels other queued
restores, and keeps the blockers. `shoal done` removes the space's blockers and
cancels the restore.

An agent without a worktree stops the same way. Shoal restores its space in a
background place once nothing blocks it or an alert wakes it, as `shoal restart`
does. That needs a session that can be resumed, and no work the space started
still running outside its agent's process group. A restored space without a
worktree with alerts waiting starts its first turn with the prompt that delivers
them, as a workspace agent's wrapper does. `shoal done` on a blocked space
without a worktree records its completion and keeps it stopped for
`shoal resume`.

## Show progress

`shoal progress` and the space's `progress` section list the status line, the
numbered steps with the current one marked, and each blocker with its cause
and reason. The space's blockers follow the status line, and a step's
blockers follow the step.

`shoal list` shows how many steps are done and the current step, such as
`3/5 Fix the timeout`. The status line follows, in place of the issue title,
where the width allows.

`shoal progress --json` returns the progress record directly.
Look for `progress` in space listings. A record can contain the
following fields.

- `status`, the status line.
- `steps`, each with `name`, `done` and `blockers`.
- `current`, the current step's number, counted from 1 like `--step`, or null
  once every step is done.
- `blockers`, the space's own.
- `updated_at`, in Unix seconds.

Each blocker has its `kind` (`space`, `issue`, `pr` or `ci_run`), its
`target` (the space's ID or the item's URL), `name` and `reason`. After a
failed lookup it also has `lookup_failed`.

Each change is a `progress_changed` [event](log.md#space-events), which
`shoal log --all` shows. Setting the same value again is no change. Progress
never notifies: coordinating agents read their children's progress on demand.

## Progress in draft PRs

With [`[pr] progress = true`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#prs),
Shoal writes a space's progress into its open draft PRs: those it opened or
was assigned. Shoal writes the status line and the steps, as the agent
account, into a section at the end of the PR's body:

```markdown
<!-- shoal:progress -->
**Status:** Reproduced; the cause is the 5-second query limit

- [x] Reproduce
- [ ] Fix the timeout
<!-- /shoal:progress -->
```

Each update replaces what lies between the markers and leaves the rest of the
body as it is.

- Shoal edits a PR at most once a minute. The latest progress is always
  written in the end, including what changed while the daemon was down.
- A PR opened later shows the progress with the next change.
- A failed edit is logged and retried with the next change. It sends no alert.
- A PR that leaves draft loses the section with the next update, whether
  through [`shoal ready`](completion.md#ready-for-review),
  `shoal pr edit --no-draft` or the forge. A PR that returns to draft shows it
  again.
- Shoal never edits a merged or closed PR. `shoal done` keeps the section.

Turning `[pr] progress` off stops the updates and leaves existing sections as
they are.

## Scope

An agent sets status, replaces steps and adds progress blockers in
its own space. It can inspect progress and remove blockers with
`--space` in spaces it controls. Use [`shoal set`](#edit-space-blockers)
to change another space's launch or space-wide waits.
