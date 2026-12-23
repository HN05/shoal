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
