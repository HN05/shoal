# The privileged service

A few operations on Linux need root, such as deleting a Btrfs snapshot on a
mount that keeps users from it. `shoal-privileged` runs those and nothing
else. The daemon, agents, jobs and every decision about what to run or remove
stay under the user's account.

This is how its callers reach it. #4292 plans its operations and installation.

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

## The daemon's side

[`Client`](../../crates/shoal-privileged-protocol/src/client.rs) tells apart a
service that is absent, denies the user, has another version, is misconfigured
or busy, or gave no answer. None of these fails other work: the daemon uses
its unprivileged way or reports that there is none. After a lost answer the
run may have acted. Ask for the same run again until it ends as done or
rejected before choosing another way: an answer such as busy or denied says
nothing of the earlier attempt.

## Installation

[`installation`](../../crates/shoal-privileged-protocol/src/installation.rs)
names the paths and holds the systemd units for the installer. The service
takes no path as an argument, so nothing can point it at other files. Every
user may connect to the socket, since a refusal from the service says more than
one from the filesystem.
