# Profiling

This file covers the contributor tools that measure where Shoal and its tests
spend time, alone and under load. The user documentation leaves the tools
out.

## Commands

`python3 scripts/profile_shoal.py [--setup ARGS]... -- <shoal args>` times a
command against a foreground daemon in a temporary home and lists where the
time went. `--help` shows its options. It builds the `profiling` Cargo
profile: release code with symbols, for samplers such as samply.

`--across-machines` times a command on a machine joined to a dev hub, for a
space that another joined machine owns. The hub and both machines run in homes
and state directories of their own. The report lists each machine's timing
lines apart.

`SHOAL_PROFILE=1` makes a Shoal process print a `profile` line to stderr for
each daemon call, daemon request, daemon startup step and subprocess run. A
daemon also prints one for each call it makes on its hub link (`link`) and
each it answers there (`answer`), so the caller, the hub and the owning
machine each time their part of a forwarded request. A call that forwards a
request names the call, then the request, such as `serve space_log`.

A line for work a daemon does as part of a request or an answer names that
line's kind and subject after `within`, such as `directory within request
list_spaces`. The daemon's own work, such as its reports, names none.

## Under load

`python3 scripts/profile_load.py` measures latency under load, which one timed
run cannot show. It builds the `profiling` profile and starts a foreground
daemon in a temporary home, as `profile_shoal.py` does, so it never touches
your own daemon. `--help` shows its options.

It loads the machine with processes of its own: `--cpu N` busy loops, `--io N`
writers that write and fsync in the sandbox, and `--memory SIZE` held. It loads
the daemon too: `--agents N` workspaces, each with a simulated agent that sends
the hook calls of a Claude Code tool call `--rate` times a second, and
`--subscribers N` live subscriptions. Every process it starts sits in one
process group, which it stops as it ends, and `--duration` bounds the run.

Meanwhile it times the commands `--command` names, `list` and `status` by
default, and each hook call. It reports the p50, p95, p99 and max of each.
It then reads the daemon's slow record and sums where the slow units' time
went per kind.

`--compare REF` measures REF too, to show a slowdown or a speedup. It builds
REF in a worktree under `target/profile-load`, with a target directory of its
own that later comparisons reuse. A daemon of each build runs with the same
Shoal load, under the same machine load, and the timed runs alternate between
them. The report shows each percentile of each build, with the difference.

CI does not run the tool.

## The slow record

Every daemon keeps its last slow units of work in memory, whether or not
`SHOAL_PROFILE` is set, and logs each. `shoal daemon slow` lists them with
where their time went, which shows what made a slow moment in real use slow.
[The slow record](design/daemon.md#slow-record) says what a unit is and what
it tallies.

## Tests

`python3 scripts/profile_tests.py suite` runs each test binary whole, one after
another, and prints its wall, user and system time.

`python3 scripts/profile_tests.py tests --binary NAME` runs every test of a
binary alone, as nextest does, and lists the costliest.

Both count a test's daemons and commands, but not processes that outlive it.
`--git` counts their Git processes, keeping production code's apart from the
fixtures'.
