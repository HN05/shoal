# Profiling

Start with `shoal daemon slow` for an incident on a running machine.
The [slow record](design/daemon.md#slow-record) works without profiling.
For repeatable measurements use the scripts below. The command and load
scripts build optimized code with symbols and run foreground daemons in
temporary homes.

## Commands

```sh
shoal run -- python3 scripts/profile_shoal.py -- list
shoal run -- python3 scripts/profile_shoal.py --across-machines -- log {space}
```

Use repeated `--setup` arguments to prepare state. Across machines,
compare the caller, hub and owner reports before attributing network
latency to one daemon.

`SHOAL_PROFILE=1` prints timing lines directly to stderr regardless of log
level. Follow `within` to group subprocesses and other work by request.
Pair outgoing `link` calls with incoming `answer` lines on the next machine.

## Under load

```sh
shoal run -- python3 scripts/profile_load.py --compare origin/main --agents 2 --duration 30
```

The script alternates builds under the same load. Compare median, tail
percentiles and maximum latency, then use the slow record breakdown to
locate regressions. The comparison reuses build outputs under
`target/profile-load`.

Vary one source of load at a time. Use `--rate` for simulated agent calls,
`--subscribers` for live subscriptions and `--command` to replace the default
list and status probes. Size `--cpu`, `--io` and `--memory` carefully.
The processes use real host resources until the run ends.

To measure what the daemon does on its own, pass `--no-commands` and give
it the state of a machine in use:

- `--places` opens idle agents in terminals, each with its helper processes.
- `--queued` queues agents behind a blocker.
- `--forge-lists` polls issue lists of a fake Forgejo on localhost.
- `--repository-config` gives the fixture repository a config, such as this
  repository's own.

On Linux the report includes the CPU time and memory of each daemon's
processes [by role](#by-process). `--shoal` and `--compare-shoal` name
binaries built elsewhere. The sessions of `--places` end shortly after
their daemon stops.

## By process

`python3 scripts/profile_processes.py` shows what the Shoal processes of a
machine in use cost, by role, and the daemon's CPU time by thread name. It
only reads `/proc`. Start here to see which process is worth profiling.

- The CPU column is milliseconds per second, so 1000 is one core.
- Memory is anonymous memory, resident or swapped out. The binary's pages,
  which every process shares, count nowhere.
- A command that starts and ends between the samples is missing.

`--save FILE` and a later `--against FILE` compare two builds on real work.
The load differs between the two, so prefer `profile_load.py --compare` for
a claim about one change.

## By function

`python3 scripts/profile_cpu.py PID` shows which functions of a process of
yours use its CPU time, on a machine where perf is not installed and you
have no root access to install it. Samply needs root too where
`kernel.perf_event_paranoid` is 2. Where perf is installed, use
`perf record -e task-clock:u --call-graph fp -p PID` instead. The script
samples user-space time only and warns of what it missed. Point it at a
daemon of `profile_load.py`, whose build has symbols. `--under TEXT` counts
only the time below functions whose name holds TEXT. Its `total` column
needs frame pointers, which Rust keeps on aarch64.

## Slow work by kind

`shoal daemon slow --json | python3 scripts/profile_slow.py` sums the slow
record by kind of work, the costliest first, and the store's time by source
line. Its `unexplained` column is the time no step accounts for. That is
mostly the daemon's own computing or a request to a forge, so sample a pass
whose `unexplained` time is high.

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

### Unused memory on heap pages

On 64-bit Linux, `python3 scripts/profile_pages.py --pid PID` shows how much
of the arenas' resident memory no block uses. It only reads `/proc`, and
counts resident OS pages before it reads any block.

- `occupied` is the smaller of a page's resident bytes and its used blocks.
  It includes block rounding and `deferred_frees`, the blocks that another
  thread freed and the owner has not collected yet.
- `unused_on_partial` and `unused_on_empty` are the rest, on pages with and
  without used blocks.
- `unused_abandoned` is the part on pages whose thread has exited, which
  any thread can take over.
- `inconsistent_pages` counts the pages it skipped because they changed while
  it read them.
- `heaps` counts the threads that own pages. Many heaps with much unused
  memory point at idle threads.

The script reads the structures of the mimalloc version it names. Update it
with libmimalloc-sys. The daemon keeps running, so compare several samples.

### Memory after bursts

```sh
shoal run -- python3 scripts/profile_retention.py --shoal before=PATH --shoal after=PATH
```

The script drives a sandboxed daemon of each static musl build through
bursts of requests, light traffic and silence, and reports threads, heap
pages, latency and CPU time for each phase. Every run sends the same
requests to the same fixture, and writes replace values, so the live records
stay the same. Compare the end of the light phase, where idle threads show.
Pass `--rate 0` for a control without light traffic.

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

### Target for records in memory

Records the store holds in memory may add to the arenas at most three times
the bytes their JSON takes in `state.db`. A change that moves tables into
memory reports both figures. The first is the arenas of a sandbox daemon of
its build and of its base, each started over a copy of the same store. The
second is the total length of the moved tables' records.

## Tests

```sh
shoal run -- python3 scripts/profile_tests.py suite
shoal run -- python3 scripts/profile_tests.py tests --binary 'shoal (bin)'
```

Start with whole binaries, then isolate tests in a costly binary. Times
include child processes that finish with the test. Use `--git` to separate
production Git calls from fixture setup.
