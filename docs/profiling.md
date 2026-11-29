# Profiling

This file covers the contributor tools that measure where Shoal and its tests
spend time. The user documentation leaves them out.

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

## Tests

`python3 scripts/profile_tests.py suite` runs each test binary whole, one after
another, and prints its wall, user and system time.

`python3 scripts/profile_tests.py tests --binary NAME` runs every test of a
binary alone, as nextest does, and lists the costliest.

Both count a test's daemons and commands, but not processes that outlive it.
`--git` counts their Git processes, keeping production code's apart from the
fixtures'.
