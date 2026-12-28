# Shared resources

Use `shoal catalog` to see what's available and `shoal leases` to see what
the workspace holds. Add a kind to narrow either listing. Use
`shoal leases --all` across workspaces or [select a machine](network.md#inspect-one-machine)
with `shoal leases --machine m2`.

## View leases

`shoal view s12/leases` lists what space 12 holds, one lease per line. Each
line starts with the lease's path, which you can copy to show it alone:

```sh
shoal view s12/ports               # The space's ports
shoal view s12/ports/web           # One port
shoal view s12/ports/web/number    # Its number alone
shoal view resources/devices       # This space's leases in the pool devices
shoal view resources/devices/tests # The lease named tests in that pool
shoal view m/ports                 # Each machine's ports, by space
```

The kinds are `ports`, `sims`, `containers`, `resources`, `repos` and
`secrets`. A path that starts with a kind is your current space's. Outside a
space, a terminal picks one.

| Kind | Values |
| --- | --- |
| `ports` | `number`, `env`, `reason` |
| `sims` | `device`, `runtime`, `udid`, `state`, `reason` |
| `resources` | `member`, `mode`, `reason` |
| `repos` | `path`, `reason` |
| `secrets` | `state`, `reason` |

A lease that waits for approval shows its request and status. `secrets` shows
the secrets the space asked for, never their values or where they are kept.
Both show only for the spaces you control, as in `shoal approvals`.
A machine lists the spaces you read, and the simulators no space leases when
you control every space.

## View what you can acquire

`shoal view s12/catalog` lists what space 12's configuration offers. Each line
starts with the path of the lease, such as `s12/ports/web`:

```sh
shoal view s12/catalog/ports             # Configured ports and the automatic range
shoal view s12/catalog/resources/devices # One pool, its members and what is available
shoal view catalog/sims                  # Profiles and installed runtimes
shoal view s12/history/sims              # Requests for clean simulators, newest first
shoal view m/history --after 42          # Of this machine, before request 42
```

`catalog` takes the kinds of `leases`. A name after the kind shows one port,
simulator profile, pool or secret.
`secrets` shows the tools that receive a secret and whether it needs approval,
never its value or where it is kept. Both `catalog` and `history` need control
of the space. `m/history` shows every space's requests when you control every
space, and otherwise only your own space's.

## Acquire

`shoal acquire` takes the path of the lease you want, as `view` shows it in
the [catalog](#view-what-you-can-acquire):

```sh
shoal acquire ports/web                                # A port of this space
shoal acquire s12/ports/web                            # The same port of space 12
shoal acquire resources/devices/tests                  # The lease tests in a pool
shoal acquire resources/devices --member beta --name tests
```

See [ports](#ports), [simulators](#simulators), [containers](#containers),
[resource pools](#resource-pools) and [repositories](#related-repositories)
for the options of each. A path without a space takes the space from
`--space`, `--pr` or `--issue`, else your current one.

Leases survive the acquiring command and daemon restarts. For simulators
and permits use different names to hold several. Repeating a name returns the
existing lease. A simulator or permit you leave unnamed is named `default`,
as in `sims/default`.

See also [secret approval](agents.md#secret-approval) and [holds](removal.md#holds).

## Who holds a lease

| Acquirer of a simulator, containers or permit | When the lease normally ends |
| --- | --- |
| User in an unscoped terminal | Explicit release or workspace removal |
| Agent or its command, even in a child workspace | Agent exit, manual stop, conversion, removal or cancelled restore |
| [Demo](demos.md) | Demo exit or stop |

A user who acquires an agent's lease takes it over. An agent cannot take
a user's lease this way. A failed automatic release transfers the lease
to the user. Check the `release_failed` alert for the retry command.

## Leases while asleep

Sleep, restart and automatic restore normally preserve agent leases.
Shoal can release simulators and containers under memory pressure or
after [keep_leases_minutes](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#sleep)
from harness stop. A queued wake does not reset that timer. Permits have
no sleep timeout.

### Leases taken back

A busy request can take a simulator or permit from a sleeping agent,
even without `--queue`. A writer needs all blocking readers to yield.
Lower-ranked sleepers yield first. Scoped requests can take from spaces
of equal or lower priority. The user's own request can take from any
sleeper. The agent's next turn includes the reason and reacquisition
command. Reacquisition waits like any new request.

## Queued requests

Busy simulator and permit requests exit 2. Add `--queue` to wait without
a timeout until granted or denied. Each pool has its own line and all
simulators share one. Only the first request can take new capacity, even
if another member is free. Renewals and approval requests can proceed.

Stopping the command gives up its place. Shoal drops an inactive request
after 30 seconds without a poll. Polling commands rejoin after a daemon
restart and may change order.

## Release

**Stop using a resource before releasing it.** `shoal release` takes the same
paths, which you can copy from `shoal view s12/leases`:

```sh
shoal release ports/web                 # One lease
shoal release s12/resources/devices     # Every lease of space 12 in a pool
shoal release sims                      # Every simulator lease
shoal release                           # Every lease and approval request
```

A path to one lease releases it at once. A pool, a kind and a bare
`shoal release` list what they release and ask. Without a terminal, pass
`--yes`. Shoal then releases exactly the listed leases: one acquired meanwhile
stays, and one released meanwhile is passed over. When one fails, Shoal still
releases the others and reports the failure. When containers fail to stop, it
keeps the space's ports, which they may still use.

A path that matches no lease and no request fails. A bare release never
releases a hold on a thread. Release that with `shoal release s3/t2`.

## Ports

```sh
shoal acquire ports/api --port 3001 --env API_PORT --reason "HTTP API"
shoal run -- sh -c 'echo "$API_PORT"'
shoal release ports/api
```

A TCP reservation survives `shoal stop`. Later commands receive
`SHOAL_PORT_<NAME>` or the variable you specify. Running processes keep
their old environment. Release before changing the port or variable.

Shoal checks IPv4, IPv6 and other reservations but leaves the socket free.
Another process can still bind it. A conflict can return exit 2 with
`reserved: false`. Retry with the suggested `--port` or use
`--on-conflict auto`. A suggestion reserves nothing.

## Simulators

On macOS run `shoal catalog sim` to find installed runtimes and configured
profiles. Use the returned UDID with `simctl`. The selector `booted` can
target another workspace's device.

```sh
shoal acquire sims/tests --queue
shoal leases sim
shoal release sims/tests
```

Use `--profile` or `--device` to override [preferences](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#simulator-preferences).
An unlisted device needs `allow_any` and a reason. Without a pinned runtime
Shoal chooses the latest compatible installed iOS runtime.

Only Shoal-managed devices can be leased or erased. Unmanaged devices still
count toward capacity. Release preserves apps and settings for reuse until
idle deletion or workspace removal.

### Clean devices

For a fresh or erased device use
`shoal acquire sims --clean --reason "Verify first launch"` before taking
a lease. Shoal cannot erase a leased device. Check `shoal history sim`
for outcomes and estimated app loss, including failed or busy requests.
The audit trail survives workspace removal.

## Containers

Configure a [Compose file](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#containers)
for one project per workspace. `shoal acquire containers` reserves named
ports first. Resolve any approval or port conflict before retrying.
Use a mapping such as `"${SHOAL_PORT_DB}:5432"` in Compose.
`shoal leases containers` shows services and published ports.

With `start = "setup"`, services start before the post-setup hook and
agent. Retry failed setup with `shoal setup`. The agent takes over the
project when it starts.

`shoal release containers` stops services and keeps volumes and reserved
ports. **Workspace removal deletes volumes.** Checkpoints contain no
volume data. A failed teardown keeps the workspace.

## Resource pools

For a configured pool named `devices`, request one permit and release
only that named lease.

```sh
shoal catalog resource
shoal acquire resources/devices/tests --queue
shoal leases resource
shoal release resources/devices/tests
```

Global [pools](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#resource-pools)
span repositories. Repository pools cover their workspaces. A semaphore
lease consumes pool and member capacity. Pin a member with `--member`.
Conflicting definitions prevent new grants while existing permits remain.

### Shared readers and exclusive writers

An `rwlock` defaults to exclusive `--mode write`. Use `--mode read` for
shared access. Readers share one pool permit until the last release.
Release before changing mode.

### Related repositories

A [resource of kind `repo`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#related-repositories),
in the global or the repository's config, names a registered repository by
its name, ID or remote URL. A URL matches the registration with the same
remote over any transport. Register it first with
`shoal repo add <url>`.

`shoal catalog repo` lists them. `shoal acquire repos/server` returns a read
lease, with `repository.id` and `repository.path` in its JSON. A scoped caller
acquires one without the `admin` permission. Only `read` leases exist, and
readers share the one permit.

Approvals and resource hooks apply as for other permits. An approval binds the
repository's ID and path.

The path is the registered checkout's live working tree, for cooperative
reading. Shoal sets no file permissions, fetches nothing, selects no ref and
creates no other checkout. Name the path in a project's repository override,
and read committed files at a chosen ref with Git.

A checkout that is missing, or a repository being removed, cannot be leased.
Acquiring the lease again keeps its recorded repository even when the config
changed.

While another repository's workspace holds a lease, the repository cannot be
removed. A release or the workspace's removal only drops the lease, and leaves
the checkout as it is.

### Resource hooks

[`hooks.post_resource_acquire` and `hooks.pre_resource_release`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#hooks)
run for resource permits, by the [hook path and environment rules](setup.md#hooks).
They run in the daemon without a terminal, for at most 60 seconds.
`SHOAL_RESOURCE_LEASE` holds the lease as JSON, with its `id`, `scope`,
`pool`, `resource`, `name`, `mode`, `reason` and `acquirer`.

Acquisition records the permit before it runs its hook, also when it returns a
permit already held. A busy request runs no hook. When the hook fails, the
command fails and the permit stays. Acquire again to retry, or release it.

Release runs its hook before it frees the permit. When the hook fails, the
permit stays.

A workspace's removal runs the release hooks after `hooks.pre_remove`, and
keeps every permit until the removal succeeds. Shoal skips the hooks when the
worktree is already gone.

A hook may run again for the same lease, and a reader's hook runs once per
lease, not once per member. Write hooks that tolerate both. A hook may read
Shoal's state. While it runs, other permit and lifecycle changes in its
workspace fail.
