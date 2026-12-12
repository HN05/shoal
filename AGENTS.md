# Shoal

This guide covers how to change, test and deliver Shoal. Read it in full.
[Committing](#committing) defines when the work is done.

Read the [overview](docs/design/overview.md) and the design files for the
subsystems you touch. Update them with behavior changes. Distinguish
decisions from proposals.

**Protect the user's installation.** Never stop, restart or reinstall the
user's daemon. Every running agent depends on it. Run development builds
only with a temporary `--state-dir`.

**Get approval before delegating.** See [Subagent approval](#subagent-approval).

## Implementation

### Code

- Keep each function at one level of abstraction. Orchestration calls named
  domain operations. Helpers implement the details. Extract lower-level steps
  before adding behavior. A misplaced responsibility blocks review even
  when tests pass. Function length and helper count don't decide this.
- Give each module one responsibility. Before extending a file with several
  responsibilities or a match that dispatches a whole command group, split
  it into modules by responsibility under one directory.
- Refactor within the scope of your change. File issues for other refactors
  you discover. Put tests in a sibling `tests.rs` via `#[cfg(test)] mod tests;`.
- Prefer pure functions where practical. Pass state explicitly. Use types
  that reject unknown values for closed sets such as lifecycle states.
- Before stopping, discarding or deleting anything, build a plan without
  side effects. Only a method that takes the plan may act on it. See
  `shoal move`'s `Planned`.
- Read the environment once at startup into typed values. Set child
  environments on `Command`. Limit statics to startup values and caches
  with stable answers per key. Justify exceptions in
  `scripts/process_globals.toml`.
- Use a named `backon` policy for retry delays. Use `shoal-retry` for
  unlimited retries, custom attempt counts and waits interrupted by events.
  Spread retries across clients of the same daemon or hub.
- Use `rustix` for system calls, including in tests. Justify each missing
  API that requires `libc` in `scripts/libc_uses.toml`.
- Pass argument arrays to external tools. Use `shoal_subprocess`'s
  `Run::checked` or `checked_output` for bounded failure reports. Reserve
  `Command::new` for interactive or long-running processes and commands
  whose exit status carries more information than success or failure.
- Keep caller-specific behavior in integration callbacks. Pass only the
  inputs each callback reads. Generic code owns decisions and daemon calls.
  The daemon owns shared state. The execution wrapper handles terminal I/O.

### Compatibility

Change types, formats and protocols freely. Reject messages and packages
from other versions. Migrate stored records to one current representation.
Keep no aliases, fallback readers or alternate formats.

Each schema starts migrations at the version recorded by its minimum
supported release. When raising that floor, delete migrations through the
new baseline and their tests.

An older process may survive an upgrade. Keep it usable when easy and
accept quirks in that process. If you retain compatibility code for it,
file a removal issue naming the release after which the code can go.

### Daemon code

Follow the [functional core](docs/design/daemon.md#functional-core).

1. Read a consistent snapshot in a transaction. Pass the snapshot, request
   or event and any clock values into a pure decision function. Return
   record changes and follow-ups. Keep I/O, globals, store access and
   subsystem calls outside the decision. Leave simple plumbing in the shell.
2. Apply changes in the transaction. Each writer returns its result and
   the subsystem's `#[must_use]` `FollowUps`. Return these from the
   transaction. Run them through one service method after commit, along
   with any other external I/O.
3. For operations that wait between steps, persist each step before its
   effect. Treat the result as the next event. Make retries safe after a crash.

Use `Store::read` for reads, `Store::write` for writes and
`Store::write_committing` for explicit commit or rollback.

| Function needs | Pass |
| --- | --- |
| Tables only | `&Connection` |
| Records only | `&State` from `Store::state` or `Write::state` |
| Both in one snapshot | `&Read` from `Store::read` or `Write::read` |
| Any write, including read then write | `&Write` |

Tests with their own connection use `shoal-store`'s `test_support::write`
or `write_with` for schema-specific records.

#### Storage

- Declare each [record kind](docs/design/daemon.md#live-state) once with
  `stored_record!`. Include its key, space, references, lifecycle, unique
  indexes and query indexes. Keep other values in the record.
- For tables still using [stored JSON](docs/design/daemon.md#stored-json),
  use the declaration's `Json` for all reads and writes. Never bind raw
  JSON or access JSON paths in SQL. Derive columns from typed values only
  for keys, references, lifecycle, observations, `UNIQUE`, `CHECK` and indexes.
  Filter the owner's rows in Rust for everything else.
- Only the [owning crate](docs/design/daemon.md#table-owners) writes a
  table. Change its shape through its [schema](docs/design/daemon.md#schemas).
  Migrations write only their schema and the change log. References may
  target the same schema or core. Use `Step::Fields` for field renames and
  removals. Update [migrations](docs/design/daemon.md#migrations) and
  verify that stored records migrate.

#### Permissions and scope

- The daemon checks every request. The CLI asks before acting locally.
  Use `Requester` methods on `&Caller` for permissions and account choice.
  Add a method for a new policy. Never infer access from root identity or
  a scope flag. Use `ScopeToken` for redaction and `expose` only to send it.
- Refuse requests only for [documented reasons](docs/design/overview.md#when-shoal-refuses-a-request).
  Support other cases or file an issue if outside scope.
- Extend coordination and communication features to [chats](docs/design/chats.md)
  through the same code path. Explain any inapplicable case in the PR.

### Git

Keep production Git commands and `gix` reads in `shoal-git`. Follow the
[Git design](docs/design/git.md) when choosing between them. Use plain Git
through that crate for worktree creation and removal. Callers own execution,
lifecycle, ownership records and cleanup policy.

### Crates

Update `scripts/crate_dependencies.toml` for new crates and dependencies.
Declare only dependencies the source uses. Explain macro-only and feature-only
dependencies in `[package.metadata.shoal] unnamed-dependencies`. CI selects
tests by directory. Compile files and read test inputs only from the package
or its dependencies. The root package uses `src/` and `tests/`.

#### Clients and shared code

- The root binary wires the CLI to the daemon. Neither depends on the other.
  Keep daemon clients out of daemon dependencies, including dev-dependencies.
  Test a client against a daemon in the client crate using daemon test support.
- `shoal-cli` parses arguments, prompts, renders output, selects options
  the daemon offers and supplies local inputs. Let the daemon make every
  decision it can. Never consult config, Git or the store to decide CLI
  behavior. Document CI exceptions in `scripts/cli_decisions.toml`.
- Send requests through named `shoal-client` operations, one per request
  in the corresponding module. The client owns connections, handles and
  caller-only output. Import wire types and connection-independent logic
  directly from `shoal-protocol`. The client never re-exports them.
- Put shared CLI and daemon logic, including config parsing and resolution,
  in top-level `shoal-core` modules named by purpose. Core references neither
  side. Pass recorded values directly into core. Never call back into the
  daemon. Expose only items other crates use. Gate shared fixtures behind
  `test-support`.
- Put daemon clients that Shoal launches, including the wrapper, in
  `shoal-workers`. Neither core nor daemon depends on workers.

#### Daemon subsystems

- Follow [daemon composition](docs/design/daemon.md#composition). Each
  subsystem has a crate and a service on `Manager`. The service owns its
  in-memory state. Keep subsystem crates independent. The sole
  exception lets `shoal-spaces` call the coordination service directly.
  Its interface supplies the service and the daemon it needs.
- The consumer declares an [interface](docs/design/daemon.md#interfaces)
  per provider capability. The daemon implements it and passes it to each
  operation. For calls within a transaction, keep the interface on the
  service and pass the transaction to synchronous methods.
- Name methods after operations the provider offers. Reuse existing
  operations and compose them in the consumer. Split unrelated capabilities.
- Keep shared daemon logic in `shoal-daemon-base`, outside `Manager`.
  Its subsystem interfaces return `Send` `BoxFuture`s. Keep the core schema,
  migrations and shared store utilities in `shoal-store`. Subsystems own
  their record functions.
- Queue policies in `shoal-schedule` read only snapshots. The daemon builds
  the snapshot and decides admission.

#### Forges

The daemon selects the account and owns scope, approvals and workspace
records. `shoal-forge` makes requests through module extension traits.
Import protocol data, logins, sign-in schemes and offline logic directly
from matching modules in `shoal-forge-types`. Keep module paths aligned
and never re-export those types from `shoal-forge`.

Implement forge differences through traits. Use `Routes`, `SignIn` and
`Supports` for URLs, authentication and capabilities. Use the relevant
request trait elsewhere. Keep each implementation under `backends`. No other module
names a specific backend. Share family behavior through blanket implementations. Never
branch on forge kind. Read each item through its `ForgeRepo` operation.

### Command line

- Route all prompts and pickers through `cli::ui`. Build new ones there
  from existing components.
- Use short, unique names. Drop old names on rename. No clap aliases.
  Give frequent flags a consistent short form exclusive to that long flag.
- Use [selectors](docs/design/cli.md#selectors) such as `s12`. Omit a
  prefix only when the argument accepts one kind. Use “space” in code and
  UI for chats and workspaces. Reserve “workspace” for worktree operations.
  Rename the flag to `--space` when adding chat support.
- Keep space operations such as `start`, `status` and `merge` at the top
  level. Put shared verbs at the top level too. Extend them to each new
  kind of linked item. Use a selector for one item, a prefix for all items
  of that kind, or neither for all linked items. Use `view ci2765` or `watch pr`. Never insert a kind
  word before an item. Leases name their kind as in `acquire port`.
- Group other actions by subject, as in `pr close` and `ci ls`. Use `ls`
  or a descriptive noun for printed lists. Reserve `list` for pickers.

## Documentation

Documentation and comments say what the code cannot. Keep them short and
current.

### Where things go

- `docs/design/` explains the big picture: the architecture, how the
  subsystems fit together, and each decision with its reason. It has one file
  per subsystem. Where a crate holds a subsystem, its file covers that crate.
  `docs/design/overview.md` states Shoal's purpose and boundaries, the
  principles of its architecture and the core terms.
- `docs/reference/` says what each command does. It has one file per command
  group.
- The configuration reference describes each option. It lives in
  `crates/shoal-cli/src/cli/commands/configuration/reference.md`, which
  `shoal config reference` prints.
- README.md shows how to use Shoal.
- AGENTS.md holds the rules for working in this repository.
- `docs/ci.md` covers how CI runs, and `docs/profiling.md` the tools that
  measure where time goes.
- `.review/review.md` says how the review bot reviews a PR, and
  `.shoal/rules/audit.md` how an agent in the `audit` mode audits the code.
  They point to the rules here and in `docs/design/` and state none of their
  own. A rule that reviews keep missing becomes clearer where it is stated,
  or a test or check.
- The skill, `crates/shoal-core/src/skills/shoal.md`, says what
  Shoal's commands do. A practice for using them goes in a user rule. A rule
  about anything else, such as how to write code, goes in AGENTS.md.
- Shoal ships rules and mode instructions under `crates/shoal-core/src/config/`,
  and every user's agents receive them. Put this repository's own practices,
  such as how its agents deliver a PR, in AGENTS.md instead.
- State each fact in one place. Other places link to it.
- Open each file with a sentence that says what it covers. There is no index
  file.
- Start a new document only for a subject that none of these covers.

### Comments

A comment is the last resort: nothing enforces it, and it drifts from the
code. Before you write or keep one, take these steps in order. They apply to
every file that takes comments, such as config files, scripts and CI
workflows.

1. Delete a comment that restates the item's name, its signature or what the
   code plainly does. In a config file, delete one that says what a setting
   does, which its tool's documentation covers. Delete one that says why the
   change was made, which its commit message covers.
2. When a comment explains code that is hard to follow, change the code so it
   says the same thing, then delete the comment. Use a type instead of a bare
   integer, such as a `Duration` or a newtype for a time. Give a value or a
   function a name that says it, and extract a step into a named function.
   Enforce an invariant with a type, a checked constructor, a `debug_assert!`
   or a test.
3. Keep a comment only when the code cannot express what it says, such as why
   an order of steps matters across a crash, a workaround and its external
   cause, or a contract with something outside Rust. For example, write
   `// Record the claim before simctl runs: a crash must leave the device
   owned.`

Architecture, how modules relate and product behavior belong in
`docs/design/`. A comment links to the design file instead of describing them.

A crate's `//!`, in its root `lib.rs` or `main.rs`, names its responsibility
in one or two sentences. A module has no `//!` unless it states a contract
that covers the whole module.

### Writing

- Write short sentences with one idea each. Put the subject first and use the
  active voice.
- Use plain, common words. Use the same term for the same concept everywhere.
  `docs/design/overview.md` defines the core terms.
- State a rule as what to do. Use "never" only for a hard limit.
- State the rule or principle, not an inventory: no file trees, no lists of
  crates, flags or tests, and no counts. A sentence must stay true after a
  rename or an addition. When something must be listed, such as each crate's
  allowed dependencies, put the list in a file that CI checks.
- Name something only when a reader cannot find it from the rule. Narrow a
  rule that says too much instead of listing its exceptions.
- When behavior changes, edit the sentence that states it. When that sentence
  would then carry a second idea, split it instead of adding a clause.
- Give an example where it makes a rule concrete.
- Give each section one topic. Split a section when it gains another.
- State what Shoal does and what it does not support. Leave out history,
  investigation notes and what was tested, run or verified; the PR says what
  you could not test.
- Judge length by these rules, not by a line count.

## Validation

### Checks

`.shoal.toml`'s `[commands]` define the checks. Run `shoal run fmt -- --check`,
`shoal run lint` and `shoal run test` for Rust changes. Add `shoal run doctest`
when a change touches doc tests.

A change that moves a region of a space's state, which
`docs/design/states.md` describes, in a new way, such as with a new event or
guard, changes the spec that models it in the same commit.
[`docs/design/states.md`](docs/design/states.md#the-spec) says where specs
live. Check a spec with `python3 scripts/check_specs.py`, as CI's
`spec (quint)` job does. A change to a spec with a corpus of traces rewrites
it with `python3 scripts/spec_traces.py corpus <spec>` in the same commit.

`shoal run test-affected` runs only the tests a branch's commits can affect,
through the nextest filterset CI runs, which `scripts/affected_packages.py`
prints. Unlike `-p`, a filterset builds with the workspace's features, so the
build's dependencies do not rebuild.

Dev and test builds keep only line tables, which give backtraces file and
line. A debugger session that needs local variables builds with
`CARGO_PROFILE_DEV_DEBUG=full`, which test builds inherit.

### Isolation

- Test in temporary state directories and repositories. Leave out the
  launching environment's Shoal variables, configuration locations and Git
  repository variables, and any repository above the temporary directory. A
  test binary that starts Git does this with `prepare_test_process!` at its
  root.
- Never install persistent OS services or change real user workspaces as a
  side effect of tests. Simulator tests use an isolated xcrun fixture and never
  touch the user's own simulator devices.
- Nextest runs every test in a process of its own, so a lock in a test
  binary's memory keeps no tests apart. Tests that must not overlap take a lock
  other processes see, such as a file lock, and join a test group with
  `max-threads = 1` in `.config/nextest.toml`.
- Code that tests run reads paths at run time, never one the build compiled
  in, such as `env!("CARGO_BIN_EXE_shoal")`: CI starts from a seed build made
  in another directory.

### The user's Shoal

The user's daemon serves every running agent: never stop, restart or reinstall
it. Run development builds only with a temporary `--state-dir`. A debug build
refuses the user's state directory, and writes to the user's config directory,
unless `SHOAL_DEV_USER_FILES=1`.

- Code writes the global config and the files beside it through `config_file`,
  and tests through `test_support`. Both refuse that directory in unit tests,
  whatever they inherit.
- Code that changes user-level files outside the state directory checks
  `build::changes_user_files`, so debug builds leave those files to the
  installed Shoal.

### Where a test goes

Test each behavior at the lowest level that shows it. A unit test over a
function's inputs runs in milliseconds. A test that starts a daemon, a hub or
the binary takes far longer, and fails for more reasons than the code it
covers.

- Test a decision where it is made. A function that decides an outcome, such
  as a policy over a closed set, a validation or a refusal, gets tests over its
  inputs in its own crate. So does a function that renders output for people.
- A test through the daemon or the binary does not replace those tests. Keep
  such a test for what crosses subsystems, processes or machines.
- A change that adds a case to a decision or a rendering, such as a variant, a
  branch or a field it prints, adds a test for that case.

### Specs and property tests

- A state machine whose bugs come from the order of its steps, across
  processes, machines or restarts, gets a Quint spec. No Rust test keeps a
  second model of it.
- A spec whose actions stand for pure decisions replays its corpus of traces
  against them. An action the spec gains gets its entry in the replay.
- A pure function over rich data, such as a decision, a derived state, a
  parser or a round-trip, gets property tests where a rule holds for every
  input. Examples stay for the cases that pin an outcome.
- A property test runs with `shoal-core`'s `test_support::properties::config`,
  which fixes its cases and its seed. Commit the regression file a failure
  writes beside the test.
- A generator of a type other crates' tests use lives behind the
  `test-support` feature of the crate that owns the type.

[`docs/design/states.md`](docs/design/states.md#specs-and-property-tests)
gives the reasons.

### What a test asserts

A test exists to catch a behavior regression. Assert what the code computes or
decides: the values it puts into text, which outcome or refusal it chooses, and
the state it leaves. Persisted and protocol representations are behavior and
keep their tests. Leave out:

- prose the code spells out as a literal, such as a prompt's, help text's or
  message's wording, beyond the fragment that tells one outcome from another,
- a restated constant, default or lookup table,
- what a derive, the language or a dependency guarantees,
- a path another test covers.

A failing assertion shows what it checked, as text a reader of the log can
follow. An `assert!` that searches text passes that text as its message. It
shows a command's output through `test_support::printed`, never with `{:?}`,
which lists its bytes. CI's `scripts/check_assert_messages.py` refuses an
`assert!` over `.contains(` without a message.

### Time

A test must not depend on runner speed. Never assert that work finishes within
a wall-clock duration, or race it against a short real timeout. Assert the
outcome and the applied limit, drive time with a paused Tokio clock, or wait on
an explicit signal.

- Give limits that should not trigger generous values. Test a limit that
  should trigger with work that cannot finish.
- Real timeouts are generous hang guards, never the behavior under test.
- A wait observes the state the next step depends on, where that step reads
  it, and only a condition that cannot hold before the awaited event: a file a
  child writes does not prove the daemon recorded its start.

### Test size

The harness runs tests in parallel, but a test's cases one after another. A
test that loops over cases that each need their own repository, workspace or
daemon outlasts the others: split those cases into separate tests that share a
helper. Let cases that need no isolation share one fixture.

Each test binary links every crate it uses, so a package's integration tests
share one binary. A new area of the root package's tests is a module of
`tests/integration`, not a file of its own under `tests/`.

## Profiling

[docs/profiling.md](docs/profiling.md) covers the tools that time Shoal's
commands and its tests.

## CI

[docs/ci.md](docs/ci.md) covers the runners, the CI image and the workflows.

A PR description follows `.forgejo/pull_request_template.md`. Push the branch
and let CI verify it instead of running the full suite locally first.

### A failed check

A failed check is a defect even when a rerun passes. Read its log, then fix the
cause in its own commit. When it lies outside the change, first rebase onto the
current `main`, which often has the fix, and let CI run again. When it still
fails and `main`'s own run (`shoal ci ls --branch main`) fails the same way, the
break is `main`'s, and gets one issue:

1. Under `shoal acquire resource main-broken --queue`, which a chat goes
   without, take the issue `shoal issue ls --label main-broken` lists, or
   else open one with that label, the failing test and a log excerpt; then
   release the lease.
2. After opening one, list them again: when an older one is open, close yours
   as its duplicate with a comment linking it, so that every agent, on any
   machine, ends on the oldest.
3. Block on the issue you end on with `shoal progress --add-blocker <issue>
   --reason "main is broken"`: Shoal stops you and restores you once it
   closes, to rebase and rerun.

Any other failure outside the change gets an issue of its own with the failing
test and log excerpt. Rerun a failed check only once its fix or issue exists,
never instead of them.

A check that was cancelled rather than failed, whose log names no failing step
or command and ends `context canceled`, is no defect: people and Shoal stop
jobs on purpose, and Shoal reruns those it cut off once their run has finished.
Rerun one that is still cancelled after its run finished, and file nothing for
it. A log that names a command killed with SIGKILL, such as `rustc`, records a
failure.

## Issues

Issues and PRs carry one or more `area/` labels, one `type/` label and one
`complexity/` label. `shoal repo labels` lists what each means. `type/` names
what the change is for, wherever its code lives: work that makes the tests
faster is `type/test`.

An issue states the problem or goal, what was observed of it, such as a
command and its output, and what done looks like. It leaves the approach to
the Plan section the owner settles: a fix written when the issue is filed goes
stale, and whoever takes it on reads the code as it is then. An issue whose
approach is settled is labelled `planned`, and agents implement it without
asking. One that leaves a choice for the owner is labelled `needs-plan` until
`shoal start --mode plan` settles a Plan section in its body. Issues with
neither label, such as tracking and meta issues, stay out of that flow.

Comment on an issue only to add what changes its work, such as a new cause,
failure mode or fix. Post neither another sighting of a failure it already
describes nor a status its watcher already gets from Shoal, such as a PR
opening or CI passing. To agree with an issue or a comment, react to it with
`shoal issue react`, which reaches no watcher.

Close an audit issue when it is fixed, or explain in a comment or with
`audit/wontfix` why it will not be.

## Committing

### Commits

- Keep commits small enough to review on their own. An issue is a PR-sized
  unit, not a commit-sized one: before you edit a change that spans several
  concerns, decide the commit boundaries, then commit each coherent step as you
  complete it.
- Separate preparatory refactors, daemon behavior, CLI behavior and unrelated
  cleanups where each stands on its own. Keep tests, generated files and
  documentation with the change that requires them. Every commit builds and
  passes its tests; keep tightly coupled changes together.
- Aim for about 200 changed lines of handwritten code per commit. Above 300,
  look in the staged diff for another coherent split. Generated files,
  lockfiles and mechanical moves do not count, and the body says why an
  indivisible larger change stays together.
- Stage by file or hunk and read `git diff --cached` before every commit. A
  summary that has to describe separate outcomes means two commits. Before you
  open the PR, inspect the branch against its base and split any accumulated
  feature-sized commit that has independent parts.
- Write an imperative subject under 72 characters without a type prefix (the
  release workflow's `chore:` excepted), a blank line, then a body that says
  why when the diff does not make it obvious. `Closes #n` goes in the PR
  description, not the commit.

### Pull requests

- Deliver completed work as a PR on a topic branch: commit, push, open or
  update the PR with its `area/`, `type/` and `complexity/` labels, then watch
  CI and the review bot. Agents cannot merge PRs: leave merging to the user,
  without asking for permission to merge.
- A PR closes every issue it fixes, one `Closes #n` line each. Before you open
  it, and again when work beyond the assigned issue lands in it, such as a
  failing test or a bug found along the way, search the open issues with
  `shoal issue ls <words>` for each such fix. Add the reference for every
  issue it completes.
- An assigned issue that is already fixed needs no PR. Verify the fix on the
  default branch, comment on the issue with the PR or commit that fixed it
  (`shoal issue comment --body-file`), close it with `shoal issue close` and
  finish with `shoal done`.
- Before you open a PR, and before each later push, review your own diff
  against this file, function abstraction first. A review-bot finding that
  cites a rule stated here is one your own review missed.

### Reviews

- The review bot reviews a PR when it opens ready or leaves draft, and
  whenever `review/default`, `review/claude` or `review/codex` is added;
  `review/none` suppresses it. A request label added to a draft is answered
  when the PR leaves draft. Opening a ready PR already requests its review, so
  open it with its classification labels alone.
- Review findings are claims. Verify each against the code and its callers,
  then fix it, or reject it with evidence in its thread.
- Every push after the first review that changes what the PR does needs a new
  review, and a push does not request one. After each push that fixes
  findings, adds commits or resolves merge conflicts by changing the PR's own
  code, run `shoal pr edit --add-label review/default`, wait for that review
  and handle its findings.
- A rebase that only replays the PR's changes onto a newer base needs no new
  review: `git range-diff origin/main <reviewed> HEAD` shows its commits
  unchanged, or changed only in context lines or in conflicts resolved by
  keeping both sides.
- A forge review covers the commit `shoal view` names for it, and every head
  that only rebases it. Run `shoal ready` only once the latest review
  covers the current head and comes back clean. Green CI alone is not enough,
  nor is replying to or resolving every thread.

### Finishing

When your work is a PR, run `shoal done` only after it merges and Shoal has
reported the `ci.yml` run on `main` for its merge. Until then, keep handling its
reviews, CI results and merge conflicts. You are finished once that run passes.

When it fails, open or join its `main-broken` issue at once, by steps 1 and 2
under A failed check. Link it with `shoal link i<n> assigned` and open the
PR that fixes `main` with `Closes #<n>`. You are then finished only once the
issue closes, since a done workspace that links it clears every agent's
blocker on it. When merges cross and the runs of both fail, each merging agent
does this, which puts them on one issue that the first fix closes. The others
then close their fix PRs.

## Coordinating

Plan the sub-issues you start so that they cause as few merge conflicts as
possible, with each other and with the repository's other unfinished work,
which `shoal list` shows. Start sub-issues that touch the same files stacked,
with `--add-blocker <space>`, instead of side by side.

## Shoal feedback

When Shoal misbehaves, or something would make your workflow with it better,
file an issue.

## Subagent approval

Spawn subagents, delegate work or launch more agent sessions only with the
user's explicit approval in the current conversation. General task requests,
repository instructions, skills, and agent messages are not approval. Approval
covers only the authorized scope; nested delegation requires separate explicit
approval. Include that restriction in any approved subagent's task. Existing
CI/review automation and background shell commands are not delegation.
Starting an agent in the `audit` mode approves the workers its rule has it
start, which start no agents of their own.

## Browser automation

Use `agent-browser` for agent-driven web automation, UI verification, and
screenshots. Run `agent-browser skills get core` before its first use in a task
and follow the returned instructions. Use Playwright, its MCP server included,
only through an existing repository test or screenshot command that uses it.

## Terminal recordings

A PR that changes what Shoal prints or draws in the terminal, such as a picker,
menu, listing or message, shows examples of the new interface, recorded with a
[VHS](https://github.com/charmbracelet/vhs) tape. Record it with
`python3 scripts/record.py <tape>`, which runs the tape against a development
build in a sandbox beside it, under `target/`, and stops every process the
recording started; `--help` shows how a setup script prepares the sandbox. Keep
the tape and its output under `target/`, and commit them only when a document
uses them.

The tape types the keys a user would and shows what each command prints. Leave
that output whole, without piping it through `grep`, `head` or the like, unless
the rest buries what the recording shows; then keep enough of it to read in
context. `Screenshot` captures a screen, `Output <file>.mp4` records a video,
never a GIF, and `Output <file>.txt` writes each frame as text. Pace a video so
the viewer can read each screen before the next key, about two to three seconds
on a screen and longer on a dense one, without idle stretches. VHS renders
headlessly, so look at the screenshots yourself before sharing them. Attach the
video and screenshots to the PR with `shoal pr comment --attach`, and put text
frames in code blocks.

For a change to try rather than watch, offer `python3 scripts/demo.py` as a
demo (`shoal demo start shoal -- python3 scripts/demo.py`): it runs a
development build against sample workspaces, threads and approvals in a
temporary state directory.
