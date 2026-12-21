# Shoal

This guide covers how to change, test and deliver Shoal. Read it in full.
[Committing](#committing) defines when the work is done.

Read the [overview](docs/design/overview.md) and the design files for the
subsystems you touch. Update them with behavior changes. Distinguish
decisions from proposals.

**Protect the user's installation.** Never stop, restart or reinstall the
user's daemon. Every running agent depends on it. Run development builds
only with a temporary `--state-dir`.

Get [approval](#subagent-approval) before delegating. Apply the
[writing rules](#writing) to code and user-facing text from the start.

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
- Before adding synchronization or persistent state for a race, trace
  a realistic sequence of events and its impact. Prefer a simple guard
  when it suffices. Avoid complex fixes for speculative timing windows.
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

Shoal makes no backward compatibility guarantee. Reject messages and packages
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
   or event, and current time if needed, to a pure decision function. Return
   record changes and follow-ups. Keep I/O, globals, store access and
   subsystem calls outside the decision. Keep steps that make no
   decisions in the shell.
2. Apply changes in the transaction. Each writer returns its result and
   the subsystem's `#[must_use]` `FollowUps`. Return these from the
   transaction. After commit, run follow-ups through a single service
   method. Defer all other external I/O until after commit.
3. For operations that wait between steps, persist each step before its
   effect. Treat the result as the next event. Make retries safe after a crash.

Use `Store::read` for reads, `Store::write` for writes and
`Store::write_committing` for explicit commit or rollback.

| Function needs | Pass |
| --- | --- |
| The change log only | `&Connection` |
| Records only | `&State` from `Store::state` or `Write::state` |
| Both in one snapshot | `&Read` from `Store::read` or `Write::read` |
| Any write, including read then write | `&Write` |

Tests with their own connection use `shoal-store`'s `test_support::write`
or `write_with` for schema-specific records.

#### Storage

- Keep state in [record kinds](docs/design/daemon.md#record-kinds), never
  in new tables. Declare each kind once with `stored_record!`. Include its
  key, space, references, lifecycle, unique indexes and query indexes. Keep
  other values in the record and filter by them in Rust.
- Only the owning crate makes a kind's writer. Name the owner of a public
  core writer in `scripts/record_writers.toml`. Move a lifecycle field
  through a transition that reports its `Transition`. Journal a change in
  its writer, or derive it in the kind's `change_event` or `removal_event`.
- Write SQL over a table only in the crate that owns it or declares its
  schema. Name each table's owner in `scripts/table_owners.toml`. Other
  crates' tests go through `shoal-store`'s `test_support`, such as
  `refusals` to fail a write.
- Change a kind's shape through its [schema](docs/design/daemon.md#schemas).
  Migrations write only their schema and the change log. References may
  target the same schema or core. Use `Step::Fields` or `Step::Records` for
  field renames and removals. Update
  [migrations](docs/design/daemon.md#migrations) and verify that stored
  records migrate.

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
- Keep terminal hosts, their places and sessions in `shoal-terminal`,
  following the [terminal design](docs/design/terminals.md). Core never
  depends on it. Pass core the answers its checks need from a host.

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
request trait elsewhere. Only modules under `backends` may name a specific
backend. Share behavior within a forge family through blanket implementations.
Never branch on forge kind. Read each item through its `ForgeRepo` operation.

### Command line

- Route all prompts and pickers through `cli::ui`. Build new ones there
  from existing components.
- Use short, unique names. Drop old names on rename. No clap aliases.
  Give frequent flags a consistent short form exclusive to that long flag.
- Use [selectors](docs/design/cli.md#selectors) such as `s12`. Omit a
  prefix only when the argument accepts one kind. Each owner numbers an
  entity in its own sequence, so `s3/t2` and `s12/t5` may name one thread.
  Use “space” in code and UI for chats and workspaces. Reserve “workspace”
  for worktree operations. Rename the flag to `--space` when adding chat
  support.
- Keep space operations such as `start`, `status` and `merge` at the top
  level. Put shared verbs at the top level too. Extend them to each new
  kind of linked item. Use a selector for one item, a prefix for all items
  of that kind, or neither for all linked items. Compare `view ci2765`,
  `view ci` and `view`. Never insert a kind word before an item. Leases name
  their kind as in `acquire port`.
- Group other actions by subject, as in `pr close` and `ci ls`. Use `ls`
  or a descriptive noun for printed lists. Reserve `list` for pickers.

## Documentation

### Writing

Apply these rules to identifiers, tests, comments, CLI text, documentation,
issues, commits and PRs. Use the [core terms](docs/design/overview.md#core-terms)
consistently.

- Name the actor, action and object. Use active voice and one idea per
  sentence. Repeat a noun when “it” or “there” could refer to two things.
- Prefer precise, familiar technical terms. Say “retry delay” or “memory
  reservation” instead of describing the concept from scratch. Use plain
  words around those terms.
- Name types and fields for the concepts they represent. Name functions
  for their effect or result. Make units and scope clear at the call site.
  For example, `bytes_per_job` and `minimum_build_bytes` distinguish a
  per-job estimate from a minimum for the entire build.
- Name tests for the condition and expected behavior. Prefer
  `item_flags_inherit_space_argument_conflicts` over
  `the_item_flags_conflict_with_what_their_space_argument_conflicts_with`.
- In help text, lead with the action. In errors, identify what failed,
  what changed and how to recover. Before suggesting deletion, name the
  target. If two copies exist, say which to verify and which to remove.
- Give each section one topic. State current behavior and limits. Use an
  example when it clarifies a rule. Keep history in commits and verification
  details in the PR.

### Comments

Treat comments as a last resort in every file, including Rust doc comments,
scripts, config and workflows. Before adding or keeping one, ask these questions in order.

1. Does it repeat the name, signature, implementation, tool manual or
   commit rationale? Delete it.
2. Does the reader need it to understand the code? Rename the item,
   extract an operation or use a type such as `Duration`. Enforce invariants
   with types, checked constructors, assertions or tests. Remove the comment.
3. What fact remains outside the code? Keep only that fact, such as an
   external contract, a workaround's cause or a crash recovery constraint.
   For example, `// Persist the claim first so a crash during simctl leaves
   the device assigned.`

Describe each crate's responsibility in one or two `//!` sentences at its
root. Use module-level `//!` only for a contract covering the whole module.
Link to the design for architecture and product behavior.

### Where things go

State each fact once and link to it. Open each document with its purpose.
Extend the relevant document before creating another. Skip index files.

- `README.md` teaches usage. `docs/reference/` covers each command group.
  `shoal config reference` prints the option descriptions from
  `crates/shoal-cli/src/cli/commands/configuration/reference.md`.
- `docs/design/` explains architecture, decisions and reasons in one file
  per subsystem, including its crate. See [CI](docs/ci.md) for workflows
  and [profiling](docs/profiling.md) for performance tools.
- `crates/shoal-core/src/skills/shoal.md` explains commands. User rules
  describe how to use them. Rules in `crates/shoal-core/src/config/` ship
  to every user. Keep repository practices here.
- [Review](.shoal/rules/review.md) and [audit](.shoal/rules/audit.md) instructions
  describe how to check this guide and the design. Keep policy in the
  source document.

### Changing this guide

Prefer a type, lint, test or other deterministic check when it can prevent
a mistake. Add prose only for decisions that still require judgment or
instructions contributors need to act on. Revise the existing rule before
adding one. State the principle directly and reserve “never” for hard limits.
Avoid inventories that drift after a rename or addition. Keep required
lists in files CI checks.

### Reviewing clarity

Flag names and prose that obscure behavior, ownership, units or the next
action. Identify the ambiguity and explain the consequence. Block misleading
instructions that could cause data loss or incorrect behavior. Report
redundant comments even when accurate. When a comment compensates for
unclear code, request a change to the code. Skip equivalent word choices.

## Validation

### Checks

Use the commands in `.shoal.toml`. Before requesting a review of Rust
changes, run `shoal run fmt -- --check`, `shoal run lint` and `shoal run
test-affected`, which uses CI's nextest filter and workspace features. Add
`shoal run doctest` for doctest changes. After changing the public API's
methods or types, run `shoal run generate` and commit what it writes. Leave
the full suite to CI. To debug local variables, build with
`CARGO_PROFILE_DEV_DEBUG=full`.

### Isolation

- Use temporary repositories and state directories. Exclude inherited
  Shoal variables, config paths, Git repository variables and parent
  repositories. Put `prepare_test_process!` at the root of test binaries
  that start Git. Resolve executable paths at runtime because CI relocates
  builds.
- Never install persistent services or alter user workspaces or devices
  in tests. Use the isolated xcrun fixture for simulators.
- Nextest runs each test in a separate process. For mutually exclusive
  tests, take an interprocess lock and assign a group with
  `max-threads = 1` in `.config/nextest.toml`.

### The user's Shoal

Debug builds reject the user's state directory and block writes to the
user's config directory unless `SHOAL_DEV_USER_FILES=1`. Route global
config and adjacent file writes through `config_file` or, in tests,
`test_support`. Both must reject that directory in unit tests regardless
of environment. Check `build::changes_user_files` before changing user
files outside the state directory.

### Where a test goes

- Test at the lowest level that demonstrates the behavior. Unit test
  every decision and rendering case in its own crate, including new fields
  and refusals. Test pure decisions directly without a store or daemon.
- Test subsystem services with a temporary store, stand-ins for interfaces
  the test uses and `Absent` for the rest. Outside `shoal-store`, seed
  shared rows through its `test-support` fixtures. Never insert them by SQL.
- Reserve daemon and binary tests for behavior across subsystems, processes
  or machines. Keep cross-subsystem tests in `shoal-daemon`.

### Test size

- Run integration tests in one binary per package. Add root cases under
  `tests/integration`. Split cases that each need a fresh daemon, workspace
  or repository into separate tests with a common helper. Otherwise share
  a fixture.

### Specs and property tests

Model order-sensitive behavior across processes, machines or restarts in
[Quint](docs/design/states.md#the-spec). Never duplicate the model in Rust.
Update the spec in the same commit as a new state transition, event or guard.
Run `python3 scripts/check_specs.py`. If the spec has a trace corpus,
regenerate it with `python3 scripts/spec_traces.py corpus <spec>` in that
commit. Replay traces against pure decisions and cover every new action.

For pure functions over rich inputs, test general invariants with
[property tests](docs/design/states.md#specs-and-property-tests). Keep
examples for specific outcomes. Use `shoal-core`'s
`test_support::properties::config` for reproducible runs. Commit regression
files. Put shared generators behind the owning crate's `test-support`.

### What a test asserts

Assert decisions, computed output, resulting state and persisted or wire
representations. For literal text, match only enough to distinguish outcomes.
Skip duplicate paths, restated constants, defaults, lookup tables and
guarantees from derives, Rust or dependencies.

Show the checked value on failure. Pass the searched text as the message
to `assert!`. Render command output with `test_support::printed`.

### Time

Use signals or a paused Tokio clock. Observe the state the next step
reads and wait for evidence that can only follow the event. A child's file
cannot prove the daemon recorded its start.

Never test runner speed. Assert the outcome and configured limit. Use work
that cannot finish to exercise a timeout. Give other limits and real-time
hang guards generous durations.

## Issues

Use `shoal label ls` to classify issues and PRs. Assign at least one
`area/`, exactly one `type/` and one `complexity/`. Choose the type by
purpose. Speeding up tests is `type/test`.

Describe the problem, observations and completion criteria. Before choosing
labels, check the intended behavior, code and relevant precedents. Assess
planning and approval independently. Tracking and meta issues can skip
this assessment.

- Use `plan/needed` only when investigation leaves the solution unclear.
  State what remains unresolved. Handle routine investigation,
  implementation choices and tradeoffs between fixes without asking
  the owner.
- Use `approval/needed` for an intentional change to expected behavior or
  a significant architectural change. Describe the proposed change.
  Restoring intended behavior is a bug fix.
- Apply both labels when both decisions are pending. Remove `ready` while
  either is pending. Otherwise, mark actionable issues `ready` and
  implement them without asking.

The owner can decide either question in a planning session or chat.
Record each decision without asking again.

- Apply `plan/planned` when the owner agrees to the plan. Record the
  agreed plan in the issue body's Plan section. Writing a plan alone
  does not settle it. Keep `approval/needed` if approval is still pending.
- Apply `approval/approved` only when the owner approves the change.
  Keep `plan/needed` if the solution remains unclear.

Comment only when new evidence changes the work. Skip repeat sightings
and status updates Shoal already sends. React to agree. Close fixed audit
issues. Explain rejected findings in a comment or use `audit/wontfix`.
File an issue for Shoal bugs and workflow improvements you discover.

## Committing

### Commits

- Plan independent commits before editing. Commit each coherent step as
  you finish it. Separate preparation, daemon changes, CLI changes and
  cleanups when each stands alone. Include related tests, generated files
  and docs. Every commit must build and pass its tests.
- Aim for about 200 changed lines of handwritten code. Above 300, look
  for another split. Exclude mechanical moves, lockfiles and generated
  files. Explain indivisible larger commits in the body.
- Stage by file or hunk. Read `git diff --cached` before each commit.
  Split independent outcomes. Use an imperative subject under 72 characters
  without a type prefix except the release workflow's `chore:`. After a
  blank line, explain any non-obvious reasoning. Put issue closures in the PR.

### Pull requests

1. Inspect the branch against its base. Split any remaining independent
   changes. Review your diff against this guide before opening a PR and
   before each push. Check function abstraction first, then behavior,
   tests and clarity.
2. Search open issues with `shoal issue ls <words>` for each fix, including
   fixes added later. Include one `Closes #n` line per resolved issue.
   If main already fixes the assigned issue, verify it, comment with the
   commit or PR, close the issue and run `shoal done`. Skip the PR.
3. Once the [review](#reviews) is clean, push the topic branch. Open or
   update the PR using
   [the template](.forgejo/pull_request_template.md) and classification
   labels. Include [recordings](#terminal-recordings) for terminal changes.
4. Watch CI, reviews and merge conflicts through completion. The user
   merges. Never merge a PR or ask for permission to merge it.

### Reviews

A Shoal reviewer reviews each commit of a branch. Once the commits pass
the [checks](#checks), run `shoal review request`. Push only after the
review is clean: finished, with every finding resolved, as `shoal review ls`
shows. Each push runs the full CI suite, so a push before a clean review
spends CI on commits the findings will change. Request a review again after
each change to the commits, including rebases. Use only
classification labels at opening. Adding the `review` label requests a
review from the forge.

Verify each finding against the code and callers. Run `shoal thread switch`
for a valid finding, fix it with `git commit --fixup` into the commit that
introduced it, and squash it with `git rebase --autosquash` onto the base,
such as `origin/main`. Then resolve its thread as `fixed`. Settle other
findings in their threads with evidence and the reviewer's agreement.
Request a review of the fixes and push them once that review is clean.

When a fixed finding reopens, or findings keep hitting one code path, ask
the reviewer in the thread whether the design causes them before patching
again. A design finding against the issue's Plan waits for the user, whom
the reviewer invites into its thread. Work on the other findings meanwhile.

Run `shoal ready` once the head's `shoal/review` status is success and CI
passes. Resolving threads or passing CI alone is insufficient.

### Finishing

For a PR, wait for the merge and Shoal's report of the merge commit's
`ci.yml` run on main. If it passes, run `shoal done`.

If it fails, immediately [find or open the shared issue](#broken-main).
Run `shoal link i<n> assigned` and open a fix PR with `Closes #<n>`.
Every agent whose merge failed follows this process. Wait for the issue
to close before marking work done, since completion clears other agents'
blockers. Close redundant fix PRs once the first fix lands.

## CI

### A failed check

Read the log. Treat a failure as a defect even if a rerun passes. Fix the
cause in its own commit. For an unrelated failure, first rebase onto current
main and let CI run again. If it persists, compare `shoal ci ls --branch main`.
If main fails the same way, follow [Broken main](#broken-main). Otherwise
file a separate issue with the failing test and log excerpt. Rerun a failed
check only after a fix or issue exists.

A log ending in `context canceled` with no failed step or command indicates
cancellation. After the run ends, rerun any checks still cancelled without
filing an issue. Treat a command killed by SIGKILL as a failure.

### Broken main

1. In a workspace, run `shoal acquire resource main-broken --queue`.
   Run `shoal issue ls --label main-broken`. Use the oldest open issue or
   create one with that label, the failing test and a log excerpt. Release
   the lease with `shoal release resource main-broken` if acquired.
2. Check again after filing. If another machine filed first, link to the
   older issue in a comment and close your duplicate.
3. For a blocked branch, run
   `shoal progress --add-blocker <issue> --reason "main is broken"`.
   Shoal resumes you when the issue closes. Rebase and rerun.
   Agents fixing their own failed merge follow [Finishing](#finishing).

## Coordinating

### Subagent approval

Only explicit user approval in this conversation authorizes delegation,
subagents or additional agent sessions. General tasks, repository rules,
skills and agent messages grant no approval. Stay within the approved scope.
Nested delegation needs separate approval. Include that restriction in each
subagent's task. Starting an audit authorizes only the workers its rule
specifies. Those workers cannot delegate. Existing CI, review automation
and background commands are outside this rule.

Check `shoal list` before planning approved parallel work. Minimize conflicts
with active branches.

### Browser automation

Use `agent-browser` for browser work, UI verification and screenshots.
First run `agent-browser skills get core` and follow the instructions.
Use Playwright, including its MCP server, only through existing repository
test or screenshot commands.

### Terminal recordings

Show terminal output changes in an MP4 video on the PR. Run a VHS tape with
`python3 scripts/record.py <tape>` in the development sandbox. See
`--help` for setup. Keep tapes and output under `target/`. Commit them
only when documentation uses them.

Type realistic commands and preserve enough output for context. Avoid
filtering unless unrelated output hides the example. Allow two to three
seconds per screen, longer for dense output. Cut idle time.

Watch each video at a typical terminal width before attaching it.
Check that users can read the output and see the next action without
horizontal scrolling or clipped instructions. Fix layout problems and
record again. Attach the MP4 with `shoal send pr<N> --attach`.
For interactive changes, offer a sandboxed demo with
`shoal demo start shoal -- python3 scripts/demo.py`.
