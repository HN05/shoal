# Space states

This file covers the state of a space and its own agent taken as a whole: the
regions it is made of, the events that move it, the rules that hold across
them, the Quint spec that checks those rules, and the property tests that
check what the spec leaves out. Each subsystem's file says how its own records
change.

## Regions

A space's state is a statechart. Its presence is a lifecycle, and three
regions change independently inside it:

- Presence says whether the space exists on a machine and what its worktree
  does, such as preparing, ready, held by a lifecycle operation, being
  removed, removed or moving to another machine.
- Agent follows the space's own agent from its queue entry to its process and
  turn, through sleeps and stops.
- Work says whether the assignment is open or done at a HEAD, and whether
  blockers hold it.
- Retention says whether anything keeps the space from unattended removal.

A chat has the same regions. Its presence has no setup and no worktree
operation.

A [task space](spaces.md#task-spaces) has presence alone. It exists while
its task waits or runs, and goes at the task's end, or at the next start
unless a waiting CI job's entry names it. A CI job's claim moves its space
to a workspace's regions, and a claim that gives way moves it back.

Retention is derived from the other regions and the claims on the space, such
as holds and waiting threads. No event moves it.

## The derived state

Every `Space` record carries its state as `space_state`, a `SpaceState` with
one field per region. A pure function in `shoal-protocol` derives it from a
`SpaceSnapshot`: the plain values that one read of the store gives of the
space. It reads no clock, store or file, so its tests build snapshots
without a store. The reader in `shoal-spaces` fills the snapshot in the
caller's transaction, through each subsystem's records interface for what
that subsystem records, since a store-only reader could not reach the other
schemas' tables.

A listing derives the states of every space it lists in one read: each
record is queried once for all of them, and their ancestors, which their
snapshots read too. Background passes, such as
the hub report and the agent queue, list every space often, and a read per
space would make each pass's store work grow with the number of spaces.
Only items that few spaces hold at once read on their own: the runs of each
merge whose CI runs a space still looks for, and the space each forward in a
waiting thread passed the thread to.

The state covers what the store records. Presence follows the worktree's
state and the move that carries the space. The agent region has the spec's
top-level stages. A sleep and a stop carry the cause the store records of
the agent, as [agent stops](agent-lifecycle.md#why-an-agent-stopped)
describe it. Pure functions map that cause onto the spec's `SleepReason` and
`StopCause`, which name fewer causes than the code tells apart. A stopped
agent whose record keeps a cause Shoal restores from, such as a sleep's, a
signal or an OOM kill, had its restore cancelled. `StopCause` reads that as
work done once the space is done, and as a user's stop before. Retention
lists each claim in the order cleanup checks it. A space without an agent of
its own counts the agent of the nearest space above it here that has one.

Live checks stay outside the state: a dirty or unpushed worktree, processes
using its directory, a missing directory, idle settings, whether a completed
ancestor's completion stands at its HEAD, whether a saved agent's restore
waits only for an update, stopped commands, and threads that wait on other
machines. The agent queue tells such a restore from the restorer its
recovery record names, and the hub counts other machines' threads in
memory.

Cleanup takes the first claim of the state that keeps the space from its
rule. A claim that a live check qualifies, such as a saved agent or a
completed ancestor, keeps the space only once that check confirms it.
Cleanup runs the other live checks after the claims.

The machine that runs a space derives its state. The hub's directory carries
it on each space's summary, so other machines list the state its owner
derived.

Lists, status lines, the inbox, cleanup's reasons and Quay's thread status
build what they show from the state, so each shows a space the same way. Each
adds only what the record holds beside it, such as ready marks, a
`shoal sleep`, the prompt cache's expiry, the leases an asleep agent keeps
and the turn of the coordinator that does a space's work.

## Checking an event

`shoal_protocol::target_checks::TargetCheck` maps an event and a space record
to a verdict. It reads the derived state and the facts that distinguish
spaces with the same state, such as a chat and a ready workspace. Only a
read that accepts any space can select a task. A removal record has its own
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

The design files of the subsystems state rules that tie the regions together,
such as that [a child never outlives its parent](spaces.md#a-childs-lifetime)
and that [only the user's choice leaves an agent
stopped](agent-lifecycle.md#asleep-and-stopped). The spec states each such
rule once, as an invariant of the whole state or as a guard or effect of an
event, so a model checker tests every order of events against it.

The spec models what the code decides, and each action names the code it
follows. Where a [decision function](daemon.md#functional-core) makes the
decision, the action follows that function, as `done` follows `shoal done`'s
`decide::done`. Where the code and a design file disagree, the spec follows
the code and an issue records the disagreement. Where following the code
needs more than the model holds, such as two agents of one space, the spec
follows the design file and names that issue.

An unattended removal checks the space's own claims again at each stage, so a
claim that appears meanwhile retains the space. A parent's removal takes the
spaces below it whatever keeps them. Only the sweep under a completed ancestor
leaves a child that something keeps.

## The spec

[Sleep](../../crates/shoal-agents/specs/sleep.qnt) models a recipient
holding updates across turns and restarts. A wake selected before manual
sleep starts must still pass the delivery check. Undo cancels a pending
timer and retains a timer message that arrived first.

[Handed runs](../../crates/shoal-agents/specs/handed_runs.qnt) models a
`shoal run` command its agent handed to a runner, as
[the queue design](queue.md#who-owns-a-command) says: its clients, the
agent's turns and Shoal's stops of it, the runner's end and daemon restarts.
A stop keeps the run before it ends the agent's clients, a stopped agent
receives every result, and a runner that exits without reporting ends its
run. Its traces replay against the changes of the run's record.

`crates/shoal-daemon/specs/spaces.qnt` models the regions of a small tree
of spaces on two machines in [Quint](https://quint-lang.org). Its `step` is
every event the model knows, such as commands, agent reports, a daemon
restart and the stages of a move. Its `invariants` are the rules across
regions. Its runs whose names end in `Test` are scenarios that pin an
outcome, such as a user's resume reopening a done space's work.

The spec models a space as its regions and leaves out what does not move
them, such as a worktree's files, a PR or the forge. It moves only a
top-level space with nothing below it, between joined machines whose hub
settles each import. A space's claims, work and agent belong to the copy its
agent belongs to, so a second copy that a move leaves behind carries only its
presence. Its claims are holds, threads that wait and queued launches;
proposals, pushes, conversions and merge runs are left out.

`crates/shoal-spaces/specs/moves.qnt` models a move's three sides across the
machines, as [moves](moves.md#the-spec) says, and the spaces spec imports its
states and decisions.

`crates/shoal-spaces/specs/conversions.qnt` models a space's
[conversion](spaces.md#conversion) on one machine: the steps of each kind,
the agent's hand-over, the undo of a worktree that failed, and the stops,
setups, removals, moves and daemon restarts that arrive between them. It
reads the workspace's lifecycle as presence, and the space's
`OperationStep` claim, which a conversion's step and a move's worker take in
turn. Its invariants keep the space one kind or the other, its agent running
where the space now is, and a workspace without its worktree waiting for
repair. A workspace whose agent never ran becomes a chat at once, with no
step and no agent to carry on, which the spec leaves out.

`crates/shoal-spaces/specs/lifecycle.qnt` models a workspace's
[lifecycle](spaces.md#ending-a-lifecycle-operation) on one machine: the
transient states that the operations' reservations, its setup and a
repository's move hold it in, and the errors, early ends and daemon
restarts that arrive between their steps. It names a preparation's stages
and the state a removal replaced as presence does. Its invariants keep the
workspace held by at most one operation, in the state that operation
reserved, and each transient state but a waiting preparation with the
holder that leaves it, which a daemon restart leaves none of.

`crates/shoal-spaces/specs/worktree_removals.qnt` models what the removals
of the spaces with access to a worktree do to it, as [removing a worktree
with a space](spaces.md#removing-a-worktree-with-a-space) says: the decision
each space's step makes, the reservation of a worktree that goes, and the
grants, restores and daemon restarts between the steps. Its invariants keep
every worktree with a space that works there or holds it, every holder that
no removal takes with its worktree, and each worktree that went in exactly
one removal record. A worktree that Git deleted partway keeps its removal
record for the retry, after a failure or a daemon restart, which the spec
leaves out.

`crates/shoal-spaces/specs/preparations.qnt` models a workspace's
[preparation](spaces.md#recorded-steps): its steps, the worker's reports,
failures, cancels, daemon restarts, lost workers and their replacements,
reports of a replaced worker and a workspace that becomes a chat. Its
invariants keep a preparation to one queued agent,
queue nothing after a recorded cancel, never queue an agent it also leaves
waiting, and give a prepared workspace every step its request asked for.

`crates/shoal-spaces/specs/merges.qnt` models a [local
merge](git.md#recorded-merges): its merge and push steps, the worker's
reports, cancels, daemon restarts, lost workers and their replacements, and
reports of a replaced worker. Its invariants keep a worker from merging a
branch the default branch holds or pushing a commit the remote branch holds,
and end a merge as merged only once both hold it.

`crates/shoal-daemon/specs/machines.qnt` composes the operations that carry a
space between machines: moves, packages on the hub, hand-overs and takeovers.
It models one space on two machines and the hub, through link drops, daemon
restarts and restarts of the hub. Each operation's own spec checks its states
in detail. The composed spec imports their states and decisions, and models
each operation where it meets the others: the space's copies and agent, the
hub's directory, claims, package and record of dark machines, and the links.
Its invariants are these:

- Every claim the hub took names the machine its directory lists.
- At most one machine the hub serves runs the space's agent.
- A space that has not ended is on a machine, live or as a record
  `shoal restore` reopens, or in a package the hub keeps.
- A space that ended stays ended: no machine holds it again.
- The hub records no machine as gone dark while its link is open.
- The hub records no machine as gone dark while it counts as back through its
  proven refusals.

`crates/shoal-reviews/specs/requests.qnt` models the handoff of a
[review request](reviews.md#a-request-wakes-the-reviewer-it-has) to the
reviewer it wakes: requests that wait for the claim of their work, the
record, move and message of each, a failed move, cancels, submits and daemon
restarts between them. A request records one review of a whole change or one
of each commit of a [series](reviews.md#one-request-writes-a-review-of-each-commit).
Its invariants keep one request's reviews pending per reviewer, a request
recorded as told told, a told reviewer at its request's commit, a series'
reviews submitted in order, and each request delivered at most once.

`crates/shoal-reviews/specs/publications.qnt` models [publishing](reviews.md#a-review-is-posted-once)
a series of reviews to its PR: the plan from the records, the record of a
post under way, each outcome the forge may give, a lost answer, a failed
record of the outcome and daemon restarts between them. Its invariants keep
each review received by the forge at most once, a series received in order,
and each received review recorded as published or unconfirmed.

`crates/shoal-daemon-base/specs/worker_loss.qnt` models [worker replacement](daemon.md#replacing-a-lost-worker)
within one daemon run. It checks which attempt can advance a step, how
cancellation wakes recovery and when a terminal decision ends the operation.

`crates/shoal-store/specs/journal.qnt` models [journal expiry](daemon.md#journal-retention)
across cleanup batches, returns, new deletions and daemon restarts. A stale
batch must leave the next deletion's history alone.

`crates/shoal-usage/specs/positions.qnt` models the record usage keeps of
one agent session: the agents that start, report and end it, and the
readings that decide at their start and record at their commit, with daemon
restarts between them. Its invariants keep the session of a running agent
that reported it open, and an ended or finished session naming no running
agent. [Usage](usage.md#when-sessions-are-read) says what the record holds.

`crates/shoal-terminal/specs/rex_install.qnt` models two installers
publishing the [managed Rex binary](terminals.md#managed-rex-binary).
Each checks the archive and extracts a private copy. An interruption
discards that installer's progress. Only an atomic rename after executable
verification changes the shared path.

`crates/shoal-terminal/specs/reruns.qnt` models the handoff of a zmx session
from an agent that stops in its place to its restore's rerun, as
[terminals](terminals.md#the-spec) says.

`crates/shoal-reviews/specs/attestation.qnt` models what the [review
gates](reviews.md#review-gates) attest of a workspace's commits: requests that
wake or start a reviewer, findings, submits and cancels, the holder's resolves
and undos, the reviewer's reopens and agreement, influences recorded before
their message reaches the reviewer, the user's vouches, pushes, rebases and
daemon restarts. Its ghost state tracks what each reviewer heard. Its
invariants keep an attested commit covered by a finished review whose findings
are resolved and whose reviewer heard nothing the user did not vouch for, a
disputed blocker settled only as its reviewer or the user agreed, and a
cancelled review without findings.

`crates/shoal-links/specs/assignment.qnt` models
[assignment delivery](links.md#assignment-delivery) across restarts. Each
eligible assignment has either one pending read or one queued delivery.

`crates/shoal-links/specs/cursor.qnt` models the order in which a watch's
cursor takes reads of an item, as [links](links.md#a-cursor-per-item) says.

`crates/shoal-links/specs/merge_queue.qnt` models the steps of a repository's
[merge queue](links.md#the-merge-queue) on two machines, as the forge holds
them. Its traces replay against the pure decision.

`crates/shoal-workers/specs/agent_requests.qnt` models the handoff of an
ACP agent's permission requests and elicitations from the execution wrapper
to the daemon, as [agents](agents.md#acp-agents) says: asks, the verdicts and
the approval requests and question threads the daemon opens, their
decisions, and interrupts of the turn at each step. Its invariants keep no
approval request or question open once its request is answered, a tool call
allowed only by its permission or an approval it used, and each approval
used once. A daemon restart that loses a reply is left out of the model;
such a restart leaves what the daemon opened to the user.

The liveness rules of these operations, such as every move ending, wait for
[#4116](https://git.henriknordvik.com/HN05/shoal/issues/4116).

Each spec sits in the `specs/` directory of the crate whose decisions it
models. A spec that spans subsystems lives in `shoal-daemon`, as a test
across subsystems does: the spaces spec spans agents, spaces and removal. A
module that several specs import, such as a space's presence, lives in the
crate whose Rust types it models, here `shoal-protocol`.

A spec imports only the specs of its own crate and of the crates its
crate's manifest depends on, so the specs follow the crate graph as the code
does. CI's `scripts/check_spec_imports.py` refuses any other import, and a
Quint file outside a crate's `specs/`.

CI's `spec (quint)` job typechecks each spec, runs its tests and simulates it
against its invariants. A violation prints the trace and the seed that
repeats it. Quint reads only the specs, so a PR checks the specs it changes
and those that import them. A change to the workflow, which pins Quint's
version, checks every spec.

The simulator samples random traces, so it finds a deep violation only with
some probability. A race the design names, such as a claim that appears
during an unattended removal, therefore gets a scenario test as well, which
fails on every run.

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
guard. The spec job checks the generated probes. The broader transition
replay in [#4115](https://git.henriknordvik.com/HN05/shoal/issues/4115)
will also take its expected results from Quint independently of Rust.

## Specs and property tests

Each kind of test checks where its kind of bug lies.

A state machine whose bugs come from the order of its steps, across
processes, machines or restarts, gets a Quint spec. Such a bug shows only in
some orders of the steps, which an example rarely names and the simulator
searches. The spec is the machine's one model. A second model in a Rust test
would drift from it, and its tests would then check the wrong rules.

A pure function over rich data, such as a decision, a derived state, a parser
or a round-trip, gets property tests. The spec leaves such data out, such as a
space's records and their text. Its bugs lie in corners of the input that
nobody writes an example for. A property states a rule that holds for every
input: a decision applied to the state it produced changes nothing, and a
decision for an event its state refuses returns the refusal. Proptest searches
the inputs and shrinks a failure to the smallest input that shows it. Examples
stay for the cases that pin an outcome, which a rule only bounds. The
completion decisions in `crates/shoal-spaces/src/spaces/done/decide.rs` are an
example.

A property test runs a fixed number of cases from a fixed seed, so a failure
repeats on every run and every machine. A failing case found with another seed
stays in a regression file beside the test, so it is never lost when the seed
changes back.

## Replay

A Rust test replays traces of a spec against the code its actions stand
for, so a change that makes the code disagree with its spec fails
`cargo nextest`. A replay takes one of two forms:

- A replay against decisions applies the pure functions that return each
  action's record changes, so the replay only translates values. The
  executions spec, `crates/shoal-agents/specs/executions.qnt`, replays
  against the decisions of an execution's lifecycle and its connection.
- A replay against a daemon sends each action through the services of a
  temporary daemon and reads the result back through the production
  readers. It covers what the services and their follow-ups do around the
  decisions, as the [completion replay](#replaying-completion-through-the-daemon)
  does.

A spec's corpus of traces sits beside it, in `specs/traces/<spec>/`. These
are `quint run --mbt` traces of fixed seeds, chosen so that together they
take every action after every other one it can follow, which
`scripts/spec_traces.py corpus` writes as generated files. The
`spec (quint)` job refuses a corpus the spec no longer writes, so a change to
the spec rewrites its corpus. The tests then replay the same traces on every
run, without Quint.

The replay sits in the `specs::<spec>` module of the spec's crate, on the
driver in `shoal-core`'s `test_support::replay`. Its `AwaitedReplay` drives
code whose steps are futures, such as a temporary daemon's services, on the
test's own runtime:

- It keeps the code's state across a trace: the records the decisions read
  and the connection they return, which the spec leaves out. Each action of
  the spec, by the name `--mbt` records, applies the decisions it stands for
  to that state.
- The replay plays what the spec models besides the code, such as the
  wrapper, and has each effect a decision starts succeed. Where the spec
  leaves a choice open, such as which stop pauses an agent, it picks one.
- After each step, the driver maps the code's state to the spec's and
  compares it with the trace's. A mismatch names the trace, the step and the
  action, and prints both states.
- An action without an entry fails the replay, so a new action needs its
  decisions, and so does a corpus that never takes an action.

On pushes to `main`, the `spec (fresh traces)` job replays traces of new
random seeds. It is not a required check. A failure names the trace's seed,
and its fix adds that trace to the corpus with
`scripts/spec_traces.py corpus <spec> --seed <seed>`.

### Replaying completion through the daemon

`crates/shoal-daemon/specs/completion.qnt` checks that a temporary daemon
produces the state `spaces.qnt` predicts for completion on one machine. It
starts from the model's ready lead chat with its workspace below, without
agents, and takes only these actions of `spaces.qnt`, with their own guards
and transitions: `hold`, `release`, `blockerAdded`, `blockersClear`,
`threadOpens`, `threadAnswered`, `done` with and without cleanup, and
`undoDone`. A driver can perform each step of its traces, so a replay never
skips a step or invents its effect.

The replay in `crates/shoal-daemon/src/specs/completion.rs` starts a daemon
in a temporary state directory for each trace. Its first step records the
chat and the workspace through the space service. Each later step goes
through the service its request uses:

- A hold is the user's hold, which they release.
- A blocker is a PR that the space's agent records with
  `shoal progress --add-blocker`. It clears when the blocker pass finds the
  PR merged.
- A thread is a question the space asks its coordinator. The space resolves
  it as answered.
- `done` and its undo go to the space service, as `shoal done` and
  `shoal done --undo` do.

After each step, the replay reads both spaces with `present_spaces`. It
compares their presence on the one machine and their agent stage, both by
tag. It also compares completion, its cleanup, `blocked`, and the `held`
and `waiting_thread` claims. It reads each thread's resolution to tell a
thread that completion closed from one the space answered.

The scenario cannot observe the second machine, an agent's home, moves,
removals and restores, the parent links, preparations, the agent's
restores and wrapper, the hub's pool, seed builds and runner jobs. Its
actions leave those fields as the model's initial state sets them, and the
replay does not read them. Cleanup is an event of its own in the model, so
the daemon's grace period outlasts the trace.
