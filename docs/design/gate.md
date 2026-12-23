# The gate

A permission set to `gate` sends a request to an agent before it reaches
a coordinator. This opt-in check saves both the coordinator and the user
from routine decisions. The [gate instructions](../../crates/shoal-gate/src/instructions.md)
ask about conventions and mistakes such as pushing to the wrong ref.
Code quality belongs to [review](reviews.md).

## Authority

Read the rules from the registered checkout. The requesting agent could
change rules in its own worktree. Give the gate a read-only scope for
the requesting space and revoke it when the run ends. The sandbox allows
Unix sockets because the tools on Linux cannot allow just the daemon's
socket. The same [cooperative trust boundary](overview.md#scope-is-cooperative)
applies here as elsewhere.

`shoal-gate` owns the runs and sessions. Coordination owns the approval
requests. The daemon records the verdict and changes the request in the
same transaction. An allow verdict uses the ordinary approval path so
the gate cannot authorize a different operation.

## Decisions and retries

- Deny uncertainty with a reason the requester can address. Escalation
  follows the ordinary proposal route only when the verdict quotes a
  configured `[gate] escalate` case exactly. The daemon checks the quote.
- Reuse a session per space and subject so the gate can see what changed
  after a denial. After three denials the action itself must change.
- If attempts including fallback fail, deny without counting a policy
  denial. A setup error also alerts the user
  because another attempt with the same configuration cannot fix it.

See [the gate reference](../reference/approvals.md#the-gate) for settings
and how to respond.

## Run lifetime

Agents can wait for a gate decision while occupying every heavy slot.
Requiring another slot for the gate would deadlock them. Run each decision
as a one-shot command without a terminal, in its own process group.
Protection stops these runs before interactive agents because they have
no live session to preserve.

Terminate the group on timeout, cancellation or daemon shutdown. Keep
the marker that lets the daemon find a leftover run after a crash.
