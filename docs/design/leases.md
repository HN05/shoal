# Leases

`shoal-leases` allocates and releases resources. The daemon supplies space
state, permissions and approvals. [Resource commands](../reference/resources.md)
cover selection and recovery. Allocation is cooperative. For example, Shoal
probes and records a port but leaves the socket free for the server to bind.

## Ownership

Allocate atomically by workspace and lease name so a retry finds its earlier
claim. Record the acquirer separately. An agent may acquire for a child,
and its own execution ID changes across restores. Wait until no execution,
queued restore or restart remains before releasing its simulators, containers
and permits. Recheck ownership so cleanup cannot release a user's takeover.

A simulator demo takes ownership when its wrapper registers. Refuse the start
if the lease disappeared first. The demo may outlive its agent.

Use each kind's normal release path. The cleanup sweep retries deferred
work after a busy workspace or daemon restart. Hand a failed automatic
release to the user so a failing hook cannot run on every sweep.

## Queued requests

Keep arrival order per pool and one order for simulators. Letting a later
request use spare capacity can starve a writer or a request for a specific
member. Only the head can take new capacity. Polling rebuilds the order
after a restart. Persist the grants independently of this in-memory queue.

### Taking a lease from an asleep agent

Sleep preserves expensive setup, but a sleeper could hold capacity for
hours. A busy claim identifies sets of leases whose release would satisfy
it. For example, a writer needs every reader to yield. Discard sets with
any ineligible holder, then choose the set whose highest-ranked holder
ranks lowest. Apply the [priority and ownership rules](../reference/resources.md#leases-while-asleep)
to every holder.

Release normally and rerun allocation. Keep the simulator gate throughout
so another request cannot take the released device first. Release each
lease only while its agent still sleeps since the moment the choice read,
checked where no acquire of that lease runs alongside: under the gate of a
simulator or Compose project, under a permit's exclusive claim when a release
hook runs, and otherwise in the write that frees the permit, since an acquire
shares its claim. An agent that woke and acquired again keeps its lease.

## Simulators

Plan from recorded devices and live inventory without side effects. Before
acting, recheck ownership and capacity under the gate. Count even unmanaged
devices against capacity, but change only devices Shoal created. Only
confirmed shutdown frees running capacity.

Reuse preserves apps and data. Before erasing, record the clean request
and claim the idle device, in that order. Make each transition conditional
on the state read. An interrupted operation must leave enough state to retry
without erasing another workspace's device. The [simulator model](../../crates/shoal-leases/specs/simulators.qnt)
checks failures and restarts between steps.

## Resource permits

Charge pool and member together. Conflicting definitions block new grants
while existing permits keep their original bindings. A related repository
lease pins the registered checkout, which can still change under a reader.

Run the acquisition hook after recording the permit and the release hook
before freeing it. A failed hook may have changed the resource, so retain
the permit. Refuse changes if config recovery skipped the hook or its
configuration. A CI task space has no worktree and runs no hooks.
See [hook retries](../reference/resources.md#resource-hooks).

## Containers

Record the Compose project and runtime before calling Compose. Record a
stop in progress before stopping and confirm it only on success. A failed
start or interrupted stop may leave services running, so keep the workspace
from automatic cleanup and start again on acquisition.

Use the worktree's Compose file and reserved ports when available. Retry
stop or removal by project name if the file fails. Release preserves
volumes, while [removal](cleanup.md#the-removal-path) takes the project down.
The [container model](../../crates/shoal-leases/specs/containers.qnt)
checks that no running project loses its record.

## Secrets

Bind a [tool grant](../reference/agents.md#secret-approval) to the tools and
secret definition, using a digest for a literal value. Changing either
requires fresh approval. Keep values out of grant records and launcher
files. A private launcher supplies a tool-only value at invocation.

For [remote settings](../reference/network.md#settings-from-another-machine)
only machine daemons can request values by setting name. The serving
machine chooses the command from its own config. The hub records which
settings travelled where so revocation can identify credentials to rotate.
Keep fallback values only in memory and discard them on exit, departure,
revocation or rejection by the forge.
