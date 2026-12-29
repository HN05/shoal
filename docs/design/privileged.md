# The privileged service

A few operations on Linux need root, such as deleting a Btrfs snapshot on a
mount that keeps users from it. `shoal-privileged` runs those and nothing
else. The daemon, agents, jobs and every decision about what to run or remove
stay under the user's account.

It offers no operation yet, and nothing installs it. #4292 plans both.

## Trust boundary

Shoal's [scopes and permissions](overview.md#scope-is-cooperative) are
cooperative: any process of the user can speak for the daemon. So the service
treats each caller as compromised, and believes only two sources.

- **The kernel** names the user who connected (`SO_PEERCRED`). A process ID,
  a process's name or environment, an agent's identity and anything in the
  message prove nothing.
- **Files only root can write** hold the [policy](#policy) and the
  [ledgers](#evidence). The service opens them without following links and
  refuses one that another user owns or can write to, or whose directory is so.

The service never reads the daemon's store, the user's files or its own
command line for a decision. A compromised caller can thus cause only the
effects root granted its user, on things the service made or verified for that
user. It can also use up that user's own places, runs and records. No request
changes the policy.

The protocol has no request for a shell, a path, a process or a container.
[`shoal-privileged`](../../crates/shoal-privileged/src/lib.rs) and
[`shoal-privileged-protocol`](../../crates/shoal-privileged-protocol/src/lib.rs)
depend on no other crate of Shoal, which keeps the code that runs as root small.

## Policy

Root's `/etc/shoal/privileged.toml` names each user the service serves and
what they may use of each operation. A user it leaves out is denied.

```toml
[[users]]
uid = 1000
operations = {}
```

The service reads the policy for each connection and again as a run starts, so
a change needs no restart. An unknown field, a repeated user or an unreadable
file refuses everyone, since a misspelt restriction must not widen a grant.
The service still answers that it is misconfigured. Exiting instead would make
systemd start it over and over for a caller that never learns why.

The policy cannot name root, or user 65534, as which the kernel reports users
of other user namespaces.

## Protocol

A connection carries one request and its answer. A caller therefore reconnects
by asking again, and a restarted service holds no session. Each message is one
frame of at most 8 KiB: its length in 4 bytes, big-endian, then its JSON.

```json
{"version": "1.2.3", "ask": "status"}
{"version": "1.2.3", "answer": {"status": {"operations": []}}}
```

These never change between releases:

- the frame, and the `version` beside every `ask` and `answer`;
- the status request and its answer;
- the refusals `denied`, `incompatible`, `misconfigured` and `busy`.

Two releases can thus always tell each other their versions, which the updater
needs while they differ. Everything else may change with a release, so the
service refuses it from another version as `incompatible` before it reads the
request.

A service that has the same version reads the request as one of a closed set
of operations and refuses unknown fields. Each user has a few places, so silent
connections of one user leave room for others, and a caller has five seconds
to send its request. The kernel's name for the caller decides before the
service reads anything, so an unknown user takes no place.

## Operations

An operation implements
[`Operations`](../../crates/shoal-privileged/src/operations.rs). It supplies
its grants in the policy, its requests, its checks and the identity it
recognizes its targets by. The service supplies the rest: the caller, turns,
records and recovery. Add the capabilities and paths an operation needs to the
[service unit](../../crates/shoal-privileged-protocol/units/shoal-privileged.service)
with the operation. Without one, the unit grants no capability.

### Evidence

Each user has a ledger under `/var/lib/shoal-privileged`, which only root can
read. When an operation makes or verifies something, the ledger records its
identity, such as a filesystem and an inode, under the ID of that run. A later
request names that record and never a path, and the service looks only in the
caller's own ledger. Something without a record, such as a snapshot from before
the service was installed, cannot be named at all.

### Runs

A caller gives each run an ID and sends the same one to retry.

1. The service plans the effect without causing any, from the policy, the
   ledger and what it observes.
2. It writes the plan to the ledger and waits for the disk.
3. The operation checks the grants and the target's identity again, and acts on
   the very thing it checked. A name looked up again could lead to another.
4. The ledger records how the run ended, and what it made or retired.

The ledger answers a run that ended, so a lost reply causes no second effect.
A run without an end may have acted. Its next attempt starts from the recorded
plan, so `perform` must recognize its own earlier effect. As it starts, the
service makes one such attempt by itself, beside its callers. A run that this
doesn't settle waits for its caller to ask again, so one that crashes the
service cannot keep it from everyone else. The runs of a user the policy no
longer names wait until it does.

What a run makes must stay out of its user's reach until its record exists.
Otherwise a later attempt could record something the user put there.

One user's runs take turns, and other users' runs go on beside them. The
ledger remembers a bounded number of ended runs, so an ID is good for retries
and not forever. An ID that still names a record is refused.

A full ledger refuses a run that would add a record and still takes one that
retires a record, so its user can make room.

A ledger that cannot be read stops that user's runs and stays as it is. A run
the ledger cannot record, such as on a full disk, never acts.

Every ledger is on disk for now, since evidence of something like a snapshot
must survive a reboot. An effect that ends with a reboot, such as a freeze,
could have a second ledger on tmpfs, which a full disk leaves writable (#6758).
The ledger's form and the model's transitions hold for each ledger, provided
the two share no run ID, record or turn. The operation would choose the ledger
by the request, and the model would add a reboot that loses the second ledger
with its effects.

## Lifecycle

systemd holds the socket and starts the service for the first caller. The
service exits after a minute without callers. A caller that connects as it
exits waits in the socket and starts the next process.

A record can stand for a protection that lasts only while the service runs.
While a ledger holds one, or cannot be read, the service stays. A crash makes
systemd restart it even without a caller, however often it crashed before, and
it finds the obligation in the ledger. A panic ends the whole process for the
same reason.

Only a record counts. A run that took effect but never settled leaves none, so
the service can exit while that effect stands. The first operation that
protects something has to settle this (#6758).

The [model](../../crates/shoal-privileged/specs/operations.qnt) checks crashes,
retries, replaced targets, policy changes and idle exits in any order. Its
traces are replayed against the ledger and the test operation.

## The daemon's side

[`Client`](../../crates/shoal-privileged-protocol/src/client.rs) tells apart a
service that is absent, denies the user, has another version, is misconfigured
or busy, or gave no answer. None of these fails other work: the daemon uses
its unprivileged way or reports that there is none. After a lost answer the
run may have acted. Ask for the same run again until it ends as done or
rejected before choosing another way: an answer such as busy or denied says
nothing of the earlier attempt.

The daemon probes once as it starts and
[logs the finding](../reference/daemon.md#the-privileged-service). It doesn't
poll, which would keep the service running for nothing. A development build
never contacts the machine's service.

## Installation

[`installation`](../../crates/shoal-privileged-protocol/src/installation.rs)
names the paths and holds the systemd units for the installer. The service
takes no path as an argument, so nothing can point it at other files. Every
user may connect to the socket, since a refusal from the service says more than
one from the filesystem.
