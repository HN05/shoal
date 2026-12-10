# Progress

This file says what `shoal progress` does.

```sh
shoal progress "Reproduced; the cause is the 5-second query limit"  # Set the status line ("" clears it)
shoal progress                                                     # Show the status line and steps
shoal progress --space 4                                           # Another workspace or chat
shoal progress --steps < plan.md                                   # Replace the steps (empty input clears them)
shoal progress --add-blocker i1468 --reason "CI runner is down"    # Record what blocks the space
shoal progress --add-blocker <id> --step 3 --reason "Needs the API" # Record what blocks step 3
shoal progress --add-blocker pr12 --issue 42 --reason "Needs the API" # Hold back the assigned i42
shoal progress --remove-blocker 1468 [--step 3]                    # Remove one
```

[Progress](../design/progress.md) in the design says why Shoal keeps
progress and how blockers work.

## Status line and steps

Each workspace and chat keeps its agent's progress. Progress is a status line
in the agent's own words and the steps of its plan, each done or not.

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

A blocker records what blocks the space, and why. `--step` puts it on one
step instead, numbered as `shoal progress` shows the steps. `--reason` takes
one line.

`--add-blocker` takes one of these:

- an issue, by number or URL. A bare number is always an issue, never a
  space's number.
- a PR or a CI run, by URL.
- a space, a workspace or a chat, by its ID.

Adding a blocker again replaces its reason. `--remove-blocker` names a blocker
the same way. A coordinator removes a blocker of a space below with `--space`.

A step's blocker follows the step by the key its plan tool gave it, or by its
name when it has none. The blocker goes when the plan drops the step.

A space is blocked while it has a blocker of its own, or while every step that
is not done has one.

### Blockers on the forge

An issue or PR blocker of a space with an assigned issue also shows on the
forge, as a "blocked by" dependency of that issue. Shoal writes it as the
agent account, without approval, as it adds assignees. A space with several
assigned issues names the one the blocker holds back with `--issue`, and
`--add-blocker` without it is refused with the choices.

- A blocker that goes takes the dependency Shoal wrote for it along:
  `--remove-blocker`, `shoal done`, a step the plan drops, a blocker that
  clears, and removing the space. A dependency that existed before the
  blocker stays on the forge, and so does one another space's blocker still
  ties, or whose issue a space on another machine of the network works.
- Removing the dependency on the forge, whoever wrote it, clears its blocker
  within a check, as [When a blocker clears](#when-a-blocker-clears) says.
- A dependency added by hand on the forge never becomes a blocker.
- A blocker no dependency can record goes in the issue's body instead, as
  [Blockers in the issue's body](#blockers-in-the-issues-body) says.
- Every blocker of a space without an assigned issue stays in Shoal only.
- A blocker that is the assigned issue it would hold back stays in Shoal
  only, since an issue cannot depend on itself.
- A write or removal the forge fails is tried again with each check.
- [`shoal issue edit --add-blocker`](issues.md#blockers-of-an-issue) on a
  dependency Shoal wrote for a blocker hands it to the issue: it stays on the
  forge when the blocker goes. `--remove-blocker` removes it, and clears its
  blocker at once.

[`[issue] record_blockers = false`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#issues)
keeps every blocker in Shoal only.

`shoal log` shows each added and removed blocker as a `blocker_added` or
`blocker_removed` event. When a space becomes blocked, Shoal sends its
coordinator a `space_blocked` alert. The alert names the
space and what blocks it, and goes the way `shoal done`'s notice goes. A space
alerts again only after it clears and becomes blocked again. Nothing else about
blockers notifies.

### Blockers in the issue's body

A space or CI run blocker, and an issue or PR blocker the forge cannot
record, such as a PR on GitHub, shows as a line of the "Blocked by" section
Shoal keeps at the end of the assigned issue's body. A space blocker names
the space by number and name. `--issue` picks the issue as it does for a
dependency.

```markdown
<!-- shoal:blocked-by -->
**Blocked by**, as Shoal records it. Deleting a line lifts its blocker.

- https://github.com/acme/app/pull/5: Needs the API
- Space 12 (Login fix): Needs its migration <!-- shoal:space 7caabcdc-… -->
<!-- /shoal:blocked-by -->
```

- Deleting a line on the forge clears its blocker within a check, as
  [When a blocker clears](#when-a-blocker-clears) says. Deleting the
  section deletes every line.
- An issue or PR the section lists, of the assigned issue's repository,
  shows a "Blocks" section at the end of its own body that names the
  assigned issue. Editing it changes nothing.
- Shoal removes a line when its blocker goes, and a section once it is
  empty, unless the issue lists the item itself, as
  [`shoal issue edit --add-blocker`](issues.md#blockers-of-an-issue) does.
  Such a line names only the item. The rest of the body stays as it was,
  byte for byte.
- `shoal issue edit --remove-blocker` removes a line, and clears its
  blocker at once.
- Shoal edits an issue or PR at most once a minute, as the agent account,
  and always writes the latest sections in the end. Watches leave its edits
  out. A failed edit is tried again a minute later.

### When a blocker clears

Shoal checks blockers every 30 seconds. A blocker clears once:

- an issue closes, or a workspace of the space's repository that links it is
  done.
- a PR merges or closes.
- a space is done at its current HEAD, or removed.
- a CI run passes, as after a rerun. It also clears once the newest finished
  run of its workflow on the default branch passes and started after it,
  whatever branch the blocking run was on.
- its dependency on the forge is removed. Each check reads the dependencies
  of each assigned issue that has one Shoal tied to a blocker, once per
  issue.
- its line is deleted from the "Blocked by" section of its assigned issue.
  Each check reads the body of each assigned issue whose section Shoal
  wrote, once per issue.

Shoal removes each cleared blocker as a `blocker_cleared` event that names what
cleared it. It tells the space's agent what cleared and what still blocks the
space. A failed lookup keeps the blocker and shows why as its `lookup_failed`
until a lookup succeeds.

### A blocked agent

Once a blocked space's agent ends a turn, with no work of its own still
running, Shoal stops it as an [idle stop](sleep.md#idle-sleep) does. Shoal
does not wait for you first. It keeps the agent's session and queues its
restore.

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

A chat's agent stops the same way. Shoal restores the chat in a background
place once nothing blocks it or an alert wakes it, as `shoal restart` does.
That needs a session that can be resumed, and no work the chat started still
running outside its agent's process group. A restored chat with alerts
waiting starts its first turn with the prompt that delivers them, as a
workspace agent's wrapper does.
`shoal done` on a blocked chat records its completion and keeps it stopped for
`shoal resume`.

## Show progress

`shoal progress` and `shoal status` list the status line, the numbered steps
with the current one marked, and each blocker with its cause and reason. A
blocker also says where it is recorded: a dependency of `#N`, a line in the
body of `#N`, or Shoal only with the reason. The space's blockers follow the status line, and a
step's blockers follow the step. `status` shows them in a `Progress` section.

`shoal list` shows how many steps are done and the current step, such as
`3/5 Fix the timeout`. The status line follows, in place of the issue title,
where the width allows.

`shoal progress --json`, `status --json` and `list --json` give `progress`,
which a space without progress lacks:

- `status`, the status line.
- `steps`, each with `name`, `done` and `blockers`.
- `current`, the current step's number, counted from 1 like `--step`, or null
  once every step is done.
- `blockers`, the space's own.
- `updated_at`, in Unix seconds.

Each blocker has its `kind` (`space`, `issue`, `pr` or `ci_run`), its
`target` (the space's ID or the item's URL), `name` and `reason`. After a
failed lookup it also has `lookup_failed`. An issue, PR, space or CI run
blocker has `recorded`, which is one of these:

- `dependency`, with the assigned `issue`'s URL and its `state`: `writing`
  until the forge answers, `written` once Shoal wrote it, or `existing` when
  it was there already.
- `section`, with the assigned `issue`'s URL and its `state`: `listing`
  until its line is written, then `listed`.
- `shoal_only`, with its `reason`: `setting` or `unassigned`.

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

A scoped caller sets only its own space's progress. It reads its own progress
and that of the spaces below it.
