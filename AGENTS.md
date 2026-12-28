# Working on Shoal

Read the [overview](docs/design/overview.md) and relevant designs. Update
the docs when behavior changes.

Never stop, restart or reinstall the user's daemon. Run development builds
only with a temporary `--state-dir`.

## Implementation

Make it hard to write incorrect code. Use Rust's type system to rule out
invalid states and make callers go through the checks an operation needs.
Before adding a rule here, see if a type, lint or test can enforce it instead.

Before stopping, deleting or discarding anything, build a plan without side
effects. Only an operation that takes that plan may act on it.

### Code

Give each module one responsibility. Split unrelated responsibilities
before extending a module.

Fold a special case into the one model as data, such as an optional property,
a permission or a relation between records. Don't add a kind that code
branches on. The user is space 0 with the `root` mode, and a space has an
optional repository and worktree.

Keep each function at one level of abstraction. Orchestration calls named
domain operations. Extract lower-level details into helpers before adding
behavior. Misplaced responsibilities block review even when tests pass.
Function length and helper count don't decide where the work belongs.

Keep decisions separate from I/O. In the daemon, follow the
[functional core](docs/design/daemon.md#functional-core). Read a consistent
snapshot, pass it to a pure function, apply the changes in the transaction
and run follow-ups after commit. Persist each step before an effect that
must survive a crash. Make retries safe.

Read the environment once at startup. Set child environments on `Command`.
Limit globals to startup values and caches with stable answers per key.
Use `rustix` for system calls. See [CI](docs/ci.md) for checks and exceptions.

### Storage

Use [record kinds](docs/design/daemon.md#record-kinds) and schema migrations.
Only the owner creates a kind's writer. Keep SQL in the crate that owns the
table or declares its schema.

### Crates

The daemon owns shared state, permissions and decisions. The CLI supplies
local input and presents the result. The CLI and daemon share logic through
`shoal-core`, which depends on neither. Keep daemon clients, including
`shoal-workers`, out of core and daemon dependencies, even in tests.
Record dependency changes in `scripts/crate_dependencies.toml`. CI selects
tests by package. Keep build and test inputs in the package or its dependencies.

Follow [daemon composition](docs/design/daemon.md#composition). Each
interface method offers one provider operation. Compose them in the consumer.

Use `Requester` on `&Caller` for access and account choice. Follow the
[refusal rules](docs/design/overview.md#when-shoal-refuses-a-request).
Read what a space has, such as a repository or worktree, never what kind it
is. A feature that needs a worktree refuses a space without one. Keep
production Git access in [shoal-git](docs/design/git.md).

### Command line

Keep space operations and shared verbs at the top level. Group other actions
by subject. Use [selectors](docs/design/cli.md#selectors) for items and kinds.
Shared verbs take the item directly, and `acquire` and `release` a lease's path.
Use short, unique names without aliases and `cli::ui` for prompts.

### Compatibility

Reject messages and packages from other versions. Keep one current format.
Migrate stored data from the minimum supported release. When that floor
rises, remove obsolete migrations and tests.
Keep older processes that survive an upgrade usable where practical. Accept
minor quirks and file a removal issue for temporary compatibility code.

## Documentation

Write for the reader. Keep information worth maintaining and state it once.
Use the README for getting started, `docs/reference/` for using commands and
`docs/design/` for decisions and their reasons. Distinguish proposals from
current behavior.

Comments drift as code changes. Make the code clear first. Keep a comment
only when a reader needs a fact the code cannot express. This applies to
doc comments too. State each crate's responsibility briefly at its root.

## Validation

Test every decision and rendering case at the lowest level that shows the
behavior. Assert observable results. A test that repeats the implementation
can repeat its mistakes.

Use integration tests for behavior that crosses boundaries. Isolate repositories,
state and environments. Never modify user installations, devices or workspaces
in tests.

Use [Quint](docs/design/states.md#the-spec) to check event ordering across
processes, machines and restarts. Update the model with each transition,
event or guard in the same commit. Run `python3 scripts/check_specs.py`.
For specs with a trace corpus, regenerate it with
`python3 scripts/spec_traces.py corpus <spec>` and replay it against the
Rust decisions. Keep one model in Quint.

Use [property tests](docs/design/states.md#specs-and-property-tests) to
check invariants over rich inputs. Commit regression cases.

Wait for evidence that the event under test has happened. Use signals or a
paused clock. Never depend on runner speed.

Prove a flaky-test fix with `scripts/repeat_tests.py`, which repeats tests
under CPU load, on few CPUs or through stalls. The test must fail under it
before the fix and pass under the same options after it. Otherwise say in the
PR why the failure cannot be reproduced.

Before review of Rust changes, and again before each push, commit and run
`shoal run rust`, and on Linux `shoal run musl-tests`, with nothing
uncommitted. They run CI's `rust` and `musl-tests` jobs. A pass
[attests](docs/ci.md#attested-checks) the head, and the PR's run skips that
job there. Push only once they finish.
Run `shoal run generate` for public API changes and commit the result.

## Issues

File issues for Shoal bugs and workflow improvements you discover.
Describe the problem, evidence and completion criteria. Use `shoal label ls`.
Give issues and PRs at least one `area/`, exactly one `type/` and one
`complexity/` label.

Use `plan/needed` for an unresolved approach and `approval/needed` for a
deliberate behavior change or significant architectural change. Decide each
independently. Record the owner's agreed plan under Plan with `plan/planned`
and approval with `approval/approved`. Mark actionable issues `ready` only
when neither decision is pending.

## Commits

Shoal reviews each commit individually.

Review the branch against its base before opening a PR and before each push.
Search `shoal issue ls <words>` for each fix. If main already fixes the issue,
verify it, cite the fix on the issue, close it and run `shoal done`.

### Review and delivery

After checks pass, run `shoal review request`. Verify each finding. Switch
to its thread, fix the introducing commit with a fixup and autosquash, then
resolve the thread. Settle disagreements with the reviewer. Request another
review whenever commits change, including after rebases.

If a finding reopens or findings keep pointing to the same code, discuss
the design with the reviewer before patching it again.

Push only when `shoal review ls` shows a finished review with every finding
resolved. Use the [PR template](.forgejo/pull_request_template.md), one
`Closes #n` line per fix and only classification labels at opening.

Watch reviews, conflicts and CI. Run `shoal ready` once CI and `shoal/review`
pass on the current head. Leave merging to the user, who queues the PR for the
[merge queue](docs/ci.md#the-merge-queue). Run `shoal done` once it merges.

### Terminal recordings

For terminal output changes, record an MP4 in the development sandbox with
`python3 scripts/record.py <tape>`. Watch the video at a typical terminal
width and attach it with `shoal send pr<N> --attach`.
For interactive changes, offer a sandboxed demo with
`shoal demo start shoal -- python3 scripts/demo.py`.

## CI

For an unrelated failure, rebase onto main. If it persists, compare
`shoal ci ls --branch main`. File an issue with a log excerpt if main passes.
Rerun after a fix or issue exists. Rerun cancelled checks once the run ends.

For a broken main, run `shoal acquire resources/main-broken --queue`.
Use the oldest open `main-broken` issue or file one with that label.
Release the lease and check for duplicates across machines.
For unrelated work, run
`shoal progress --add-blocker <issue> --reason "main is broken"`.
Rebase and rerun when the issue closes.

When your PR leaves the merge queue unmerged, its comment says why. Rebase
on a conflict, fix a failed check or treat an unrelated failure as above,
then run `shoal ready` again.

## Coordinating

Delegation and additional agent sessions require explicit user approval in
this conversation. Check `shoal list` before dividing work.

Audit workers, CI, automated reviews and background commands need no extra approval.

Use `agent-browser` for browser work. Read `agent-browser skills get core`
first.
