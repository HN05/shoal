# Space states

This file covers the state of a space and its own agent taken as a whole: the
regions it is made of, the events that move it, the rules that hold across
them, and the Quint spec that checks those rules. Each subsystem's file says
how its own records change.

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
its task waits or runs, and goes at the task's end or at the next start.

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

The state covers what the store records. Presence follows the worktree's
state and the move that carries the space. The agent region has the spec's
top-level stages, and a sleep keeps its cause as free text. Retention lists
each claim in the order cleanup checks it. A space without an agent of its
own counts the agent of the nearest space above it here that has one.

Live checks stay outside the state: a dirty or unpushed worktree, processes
using its directory, a missing directory, idle settings, whether a completed
ancestor's completion stands at its HEAD, whether a saved agent's restore
waits only for an update, stopped commands, which only the space's files
keep, and threads that wait on other machines. The agent queue tells such a
restore from its recovery record and the restores it holds in memory, and
the hub counts other machines' threads in memory.

Cleanup takes the first claim of the state that keeps the space from its
rule. A claim that a live check qualifies, such as a saved agent or a
completed ancestor, keeps the space only once that check confirms it.
Cleanup runs the other live checks after the claims.

The machine that runs a space derives its state. The hub's directory carries
it on each space's summary, so other machines list the state its owner
derived.

Lists, `shoal status`, the inbox, cleanup's reasons and Quay's thread status
build what they show from the state, so each shows a space the same way. Each
adds only what the record holds beside it, such as ready marks, a
`shoal sleep`, the prompt cache's expiry, the leases an asleep agent keeps
and the turn of the coordinator that does a space's work.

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

Each spec sits in the `specs/` directory of the crate whose decisions it
models. A spec that spans subsystems lives in `shoal-daemon`, as a test
across subsystems does: the spaces spec spans agents, spaces and removal. A
module that several specs import, such as a space's presence, lives in the
crate whose Rust types it models, here `shoal-protocol`.

A spec imports only the specs of its own crate and of the crates its
crate's manifest depends on. So a change can affect only the specs of the
packages it can affect, and CI checks only those. CI's `scripts/check_spec_imports.py` refuses any other import, and a
Quint file outside a crate's `specs/`.

CI's `spec (quint)` job typechecks each spec of the packages a change can
affect, runs its tests and simulates it against its invariants. A violation
prints the trace and the seed that repeats it.

The simulator samples random traces, so it finds a deep violation only with
some probability. A race the design names, such as a claim that appears
during an unattended removal, therefore gets a scenario test as well, which
fails on every run.

## Replay

Rust tests replay traces of a spec against the decisions its actions stand
for, so a change that makes the code disagree with its spec fails
`cargo nextest`.

A spec's corpus of traces sits beside it, in `specs/traces/<spec>/`. These
are `quint run --mbt` traces of fixed seeds, which
`scripts/spec_traces.py corpus` writes as generated files. The
`spec (quint)` job refuses a corpus the spec no longer writes, so a change to
a spec rewrites its corpus. The tests then replay the same traces on every
run, without Quint.

The replay test sits in the `specs::<spec>` module of the spec's crate, on
the driver in `shoal-core`'s `test_support::replay`:

- It maps every action of the spec, by the name `--mbt` records, to the
  decision it stands for, and the trace's state to the Rust values the
  decision reads. What the decision's operation reads besides, such as what
  its writers report, comes from the state before the step.
- The driver applies each step's decision to the state before it, maps the
  outcome back to the spec's state, and compares that with the trace's next
  state. A mismatch names the trace, the step and the action, and prints
  both states.
- An action without an entry fails the replay, so a new action needs its
  decision. An action whose decision is not a pure function yet is pending,
  and its step takes the trace's next state. The sub-issues of
  [#4201](https://git.henriknordvik.com/HN05/shoal/issues/4201) move the
  pending actions to their decisions.
- The replay fails when no trace of the corpus takes a decided action, which
  then needs a seed that does.

The spaces spec replays its completion actions against the decisions of
`shoal done` and its withdrawal.

On pushes to `main`, the `spec (fresh traces)` job replays traces of new
random seeds. It is not a required check. A failure prints the seed, and its
fix adds that trace to the corpus with
`scripts/spec_traces.py corpus <spec> --seed <seed>`.

## Proposals

These are not decided yet:

- Each writer derives the state inside its own transaction, so no command
  acts on a stale read, as
  [#3945](https://git.henriknordvik.com/HN05/shoal/issues/3945) requires for
  single columns.
- The daemon's dispatch checks each request's event against the derived state
  and refuses it with the reason the event's table gives. `TargetCheck` in
  `shoal-spaces` already says which workspace states each request accepts,
  and the table grows from it.
