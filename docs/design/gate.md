# The gate

This file covers `shoal-gate`: the gate agent, which decides the approval
requests a permission of `"gate"` governs.
[The gate](../reference/approvals.md#the-gate) says what it does; this file
gives the reasons.

## An agent decides routine requests

Most requests the user approves only check routine things. So a permission of
`"gate"`, between `"direct"` and `"propose"`, has an agent decide them first.
It is opt-in, since no built-in mode sets it.

The gate decides before a coordinator, since a coordinator's attention costs
as the user's does. A request the gate passes on takes the `"propose"` route.

## The gate saves attention

The gate is no reviewer. It checks conventions and mistakes, and what it saves
is the user's attention. So it decides even when it is unsure, and denies with
a reason that the agent can answer by asking again. It passes a request on only
for a case the user wrote down in `[gate] escalate`, and the daemon checks that
it quoted that case word for word.

## The gate adds no way to act

Allowing a request approves it through the path that a decision takes. So the
gate gives an agent nothing it could not do with the user's approval.

The gate reads its rules from the registered checkout, never from the
requesting worktree. So an agent cannot write the rules that judge it.

The gate may look further than its prompt with the `shoal` commands that only
read. It runs them under a scope of the requesting space that ends with the
run, and the daemon refuses that scope every change. That scope is
[cooperative](overview.md#scope-is-cooperative), as every scope is. The run's
sandbox opens Unix sockets, since neither tool can open only the daemon's on
Linux. So a run that sets its scope aside reaches only what the agent it judges
already reaches.

## The gate holds no slot

The gate's run holds no heavy slot, since agents wait on it.

## A session per space and subject

The gate keeps a session per space and subject. It thus keeps its
understanding and the prompt cache across retries, without mixing unrelated
requests. Every session opens with the same text, so a new one reuses that
cache.

A retry is a new request in its session. The third denial of one action stands
until the action changes, so an agent cannot wear the gate down.

## A failure denies

A failed run denies the request, since nothing is allowed without a verdict. It
notifies no one, since the agent can retry or ask. A gate that cannot be set
up, such as one without an agent to run, notifies the user too, since only the
config fixes it.

## The gate runs one-shot

The gate decides in one-shot agent runs. A run is an AI tool's command
started without a terminal, in a process group of its own. It may resume a
session that an earlier run reported. Shoal kills it on a timeout, a cancel or
a daemon stop, and finds it again by its marker after a crash.

## Protection stops a run first

Protection stops a one-shot run before any agent, since a run has no running
session to lose.

## The crate's boundary

The crate holds the gate and the one-shot runs it decides in. The `Gate`
service keeps the gate's sessions and runs. The approval requests stay
coordination's: the gate reads and changes them through the daemon, in the
transactions that record its verdicts.
