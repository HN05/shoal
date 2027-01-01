# Space states

A space can be done, still have a running agent and be unsafe to remove.
Keep these decisions separate. Use the same derived state for listings,
action checks and cleanup so they agree on the facts.

## Regions

| Region | Question |
| --- | --- |
| Presence | Where does the space exist? Is its worktree ready, reserved, moving or going away? |
| Agent | Is its own agent queued, running, asleep or stopped, and why? |
| Work | Is the assignment blocked or done? At which HEAD? |
| Retention | Which claims could prevent unattended removal? |

Spaces without a worktree skip worktree operations. A
[task space](spaces.md#task-spaces) has only presence until a CI claim turns
it into a workspace. Giving up the claim can turn it back into a task space.

## The derived state

The machine running the space computes `Space.space_state`. The hub
shares that answer. When adding a fact that matters across consumers,
read it through the owning subsystem in the same transaction as the
other inputs to [`SpaceSnapshot`](../../crates/shoal-protocol/src/space_state/snapshot.rs).
Batch reads across listed spaces and their ancestors. Queue and hub
passes routinely need the whole list.

Derive [`SpaceState`](../../crates/shoal-protocol/src/space_state.rs)
without I/O or a clock. Keep the recorded [stop cause](agent-lifecycle.md#why-an-agent-stopped)
even where the model groups several causes together. For instance, a
cancelled restore can leave a stopped agent with a sleep cause.

Retention has no transitions of its own. Derive claims in cleanup order,
taking the nearest ancestor's agent into account for a space without one.
[Cleanup](cleanup.md) uses the first applicable claim. It must still
check live facts such as whether a completed ancestor is at its recorded
HEAD, whether a worktree has unpushed changes and which processes use it.
An empty list of claims alone never authorizes deletion.

## Checking an event

`shoal_protocol::target_checks::TargetCheck` maps an event and a space record
to a verdict. It reads the derived state and the facts that distinguish
spaces with the same state, such as whether a ready space has a worktree. Only
a read that accepts any space can select a task. A removal record has its own
restore check. A live space can still have a removal record during removal.

- An accepted event passes the recorded checks. A wait names the operation
  the handler waits out before reading again.
- A picker omits a space that lacks the target. A named request keeps its
  action's response, such as reporting that no agent ran.
- A refusal gives the reason and recovery advice. A request that needs an
  observation stays undecided until the daemon supplies it.
- Some actions need the handler to check for an effect. Repeating `done`
  can change the cleanup choice, clear blockers or close a new waiting
  thread. Even when none applies, the transaction can record a new HEAD
  and the handler can run a hook again.

A client can use its latest record to filter actions and explain refusals.
The daemon checks scope before exposing a reason. It maps requests
exhaustively, checks permission and repeats the state check in the
transaction that records the change. A wait invalidates the earlier read.
For a move the check includes each space the move carries. Absorption
checks the source and recipient. The daemon checks files, processes,
sessions, and which execution setup would interrupt at the operation that
needs them. No client verdict grants permission.

## Rules across regions

Model rules that span subsystems, such as
[a child's lifetime](spaces.md#a-childs-lifetime), as invariants or event
guards and effects. Tie each action to the Rust decision it models.
If the implementation and design disagree, model the implementation
and file an issue. State any simplification that prevents that comparison.

An unattended removal checks the space's own claims again at each stage, so a
claim that appears meanwhile retains the space. A parent's removal takes the
spaces below it whatever keeps them. Only the sweep under a completed ancestor
leaves a child that something keeps.

## The spec

[`spaces.qnt`](../../crates/shoal-daemon/specs/spaces.qnt) explores
orders of commands, reports, moves and restarts on a small tree across
two machines. Check `step` for possible transitions, `invariants` for
rules that must always hold and the named tests for specific outcomes.

The model omits files and forge data. It also omits proposals, pushes,
conversions and merge runs as reasons to keep a space, scoped callers of a
restore, and a launch that a move leaves queued at its source. It moves a
top-level space without children and assumes the hub settles imports.
During a move only the copy with the agent carries work and claims. Each
execution runs in the worktree its space works in. Task spaces of seed
builds are counted apart from the tree. For finer ordering questions use
the [move protocol](moves.md#the-spec) or the model for the operation
you are changing.

- For workspace transitions see [preparation](../../crates/shoal-spaces/specs/preparations.qnt),
  [conversion](../../crates/shoal-spaces/specs/conversions.qnt) and
  [lifecycle reservations](../../crates/shoal-spaces/specs/lifecycle.qnt).
- For agent interruptions see [sleep](../../crates/shoal-agents/specs/sleep.qnt)
  and [ACP requests](../../crates/shoal-workers/specs/agent_requests.qnt).
- For executions see [their model](../../crates/shoal-agents/specs/executions.qnt).
  It leaves out that a connection which fails before its wrapper reports the
  exit verifies the end too.
- For the agent queue see [launches](../../crates/shoal-agents/specs/queue.qnt),
  which counts every agent as heavy and leaves the order of the entries open, and
  [memory](../../crates/shoal-agents/specs/displacement.qnt), which omits
  protection, the stagger, slots, readings and the guard of young work. See
  [due times](../../crates/shoal-agents/specs/due_times.qnt) for how those of
  planned starts outlast a crash.
- For coordination see [assignment delivery](../../crates/shoal-links/specs/assignment.qnt),
  [review requests](../../crates/shoal-reviews/specs/requests.qnt) and
  [attestation](../../crates/shoal-reviews/specs/attestation.qnt).
- For a request's decisions see [approvals](../../crates/shoal-daemon/specs/approvals.qnt),
  which leaves out resource grants, issue and PR proposals, the `decide`
  permission, the hub's other routes and the gate's limit of denials. Of
  passing requests on after a reparent it models only the run that succeeds.
- For reads that machines share see [polls](../../crates/shoal-daemon/specs/polls.qnt),
  which assumes that the machines' clocks agree.
- For the daemon's restart onto an update see
  [updates](../../crates/shoal-daemon/specs/updates.qnt), which leaves out
  requests and background passes.
- For what a space hears of its [saved watches](watches.md) see
  [suspension and catch-up](../../crates/shoal-watches/specs/saved_watches.qnt).
- For operations that run as root see
  [the privileged service](../../crates/shoal-privileged/specs/operations.qnt).
- For concurrent installers see [Rex installation](../../crates/shoal-terminal/specs/rex_install.qnt).

Put each model in the owning crate's `specs/` directory. Use `shoal-daemon`
for decisions spanning subsystems. Keep shared modules with the Rust
types they model. [CI](../../scripts/check_spec_imports.py) permits imports
only from the same crate and its direct normal dependencies.

Give each race the design identifies a scenario test. Random simulation
can miss a long sequence, such as a new claim arriving between stages
of unattended removal. Change the relevant Quint action, guards and
invariants with the Rust change.

Run `python3 scripts/check_specs.py`. For models with a trace
corpus, regenerate it with `python3 scripts/spec_traces.py corpus <spec>`
and [replay](#replay) the traces against Rust.

## Comparing event guards

`space_guards.qnt` samples the guards in `spaces.qnt` at reachable states.
Each sample asks about all the mapped events, including events the next
step cannot take. The model supplies the expected answers. A Rust test
translates the inputs, compares both maps and requires both answers for
each event. A repeat needing a hook or a restart joining a pending one
does not start a new transition in the model.

The comparison leaves out live prerequisites and model bounds. For
example, it tests the move source independently of the model's restriction
to top-level spaces. Run `python3 scripts/space_guards.py` after changing a
guard. The spec job checks the generated probes.

## Specs and property tests

Use Quint when the failure depends on event order across processes,
machines or restarts. Keep one model so a Rust test cannot silently
redefine the permitted order.

Use property tests for rich inputs the model omits. For example, after
applying an idempotent decision, repeating it should leave the records
unchanged. Generate snapshots directly, shrink failures and commit
regression cases. Keep fixed seeds for reproducibility and examples for
specific results that the property alone cannot pin down.

## Replay

A committed corpus under `specs/traces/<spec>/` lets Rust tests run
without Quint. The model supplies the expected state after every action.
Keep the real records across steps, translate inputs and compare the
observable projection after each step. Exercise every action. A missing
handler or an action the corpus never reaches should fail the test.

Prefer calling the [pure decisions](daemon.md#functional-core) directly,
as the [execution model](../../crates/shoal-agents/specs/executions.qnt)
replay does. Supply the external effects the trace assumes. When the
result depends on service wiring or follow-ups, use a temporary daemon.

To keep a failure found with a fresh seed, regenerate with
`python3 scripts/spec_traces.py corpus <spec> --seed <seed>`.

### Replaying completion through the daemon

[`completion.qnt`](../../crates/shoal-daemon/specs/completion.qnt)
uses the guards and transitions of `spaces.qnt` for a space without a worktree
and its child workspace on one machine. The
[driver](../../crates/shoal-daemon/src/specs/completion.rs) runs the real
services for blockers, questions, completion and undo. It reads both spaces
and thread resolutions after each step. A thread closed by completion and one
answered by the coordinator can both stop blocking removal, so checking
retention alone would miss a wrong resolution.

The scenario excludes running agents, moves and automatic removal.
Cleanup has its own model event and the daemon's grace period keeps it
from racing the trace.
