# Profiling

This file covers the contributor tools that measure where Shoal and its tests
spend time, alone and under load, and where the daemon's memory goes. The user
documentation leaves the tools out.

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

A daemon writes its `profile` lines to stderr itself, beside its
[log](design/daemon.md#log)'s events, so `[machine.log]` levels never drop
them.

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

## Memory

`python3 scripts/profile_memory.py` shows where a running daemon's resident
memory sits, and stops nothing. It splits that memory into mimalloc's arenas,
which hold the heap, 64 KiB slabs outside them, thread stacks, files and the
rest. `--holders` counts the JSON objects in each region by the key path that
opens them, which names the records that fill it. A freed block keeps its
bytes until it is reused, so freed copies count too. `--help` shows its
options.

The script needs only Python's standard library, so
`ssh <host> python3 -I - --pid <pid> < scripts/profile_memory.py` profiles
another machine's daemon. Run it at the daemon's start, after an hour and
after a day: a region that keeps rising is growth, and one that levels off is
a plateau.

### Sparse allocations

On x86_64 Linux, run the allocator test in isolation with
`shoal run -- cargo-zigbuild test --locked --target x86_64-unknown-linux-musl -p shoal --bin shoal sparse_large_allocations`.
Use `aarch64-unknown-linux-musl` on arm64. To compare with shared pages,
set the corresponding target's `CFLAGS` in `.cargo/config.toml` to
`-DMI_ENABLE_LARGE_PAGES=1` and repeat.

The test touches 256 blocks of 112 KiB and keeps every sixteenth block
alive. All frees happen on the allocating thread. A forced collection
purges empty pages before the test compares anonymous memory plus swap
with the starting value. The 16 live blocks account for 1.75 MiB. No
store runs, so changes in record count cannot affect this measurement.

For a daemon comparison, hold the records and worker count fixed. Repeat
the same reads in bursts and sample after each burst and again after idle.
Use the matching mimalloc sources to interpret the arena's active page
bitmap and page metadata. Count resident OS pages with Linux
`/proc/PID/pagemap` before reading block contents. For each allocator page:

- Subtract the length of the cross-thread free list from `used` to estimate
  live blocks. Local frees already reduce `used`.
- Bound occupied resident bytes by the smaller of page residency and
  `used * block_size`. Repeat with the live count to see the effect of
  deferred frees.
- Sum excess residency separately for pages with used blocks and pages
  with none. Count resident slices outside active pages separately,
  excluding the arena metadata.

These bounds include block rounding. Concurrent updates can skew a sample.
Compare several samples with the store's record counts and JSON sizes.

### Baseline

Shoal 0.26.1, whose C code still allocated through Zig's libc `malloc`:

| Daemon | Up | Resident | Arenas | Slabs | Other |
|---|---|---|---|---|---|
| The hub, on 8 GB | 3 h | 947 MiB | 64 MiB | 849 MiB | 34 MiB |
| A workstation | 25 min | 241 MiB | 109 MiB | 70 MiB | 62 MiB |

The slabs held SQLite's freed page buffers, which that `malloc` kept, as
[the Linux allocator](design/distribution.md#the-linux-allocator) says. In
the arenas, no kind of record took more than a few MiB. The most frequent
objects there were the run estimates' command lines and spaces' permissions.

### Target for records in memory

Records the store holds in memory may add to the arenas at most three times
the bytes their JSON takes in `state.db`. A change that moves tables into
memory reports both figures. The first is the arenas of a sandbox daemon of
its build and of its base, each started over a copy of the same store. The
second is the total length of the moved tables' records.

## Tests

`python3 scripts/profile_tests.py suite` runs each test binary whole, one after
another, and prints its wall, user and system time.

`python3 scripts/profile_tests.py tests --binary NAME` runs every test of a
binary alone, as nextest does, and lists the costliest.

Both count a test's daemons and commands, but not processes that outlive it.
`--git` counts their Git processes, keeping production code's apart from the
fixtures'.
