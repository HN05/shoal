"""Find and stop the processes a run left behind: those it started, which may
have detached from it, and only those. A process is named by its PID and the
kernel's record of its start together, checked again just before each signal,
so a PID another process took over is never signalled."""
import ctypes
import os
import signal
import subprocess
import sys
import struct
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

TERM_GRACE_SECONDS = 5
KILL_WAIT_SECONDS = 2
PR_SET_CHILD_SUBREAPER = 36
# proc_pidinfo(3) flavor reading `struct proc_bsdinfo`, its size, the offset
# of its status and of its start time, and the status of a zombie.
PROC_PIDTBSDINFO = 3
PROC_BSDINFO_SIZE = 136
PROC_BSDINFO_STATUS = 4
PROC_BSDINFO_START = 120
SZOMB = 5


@dataclass(frozen=True)
class Process:
    pid: int
    ppid: int
    # The kernel's record of when it started, which no later process with
    # the same PID shares.
    birth: tuple
    started: float
    cwd: Optional[Path]


# The PID of the process that adopted this process's orphans before it became
# a subreaper, once probed.
_adopter = None


def become_subreaper():
    """On Linux, keep orphaned descendants as this process's children, so
    they stay its descendants after their parent exits. macOS has no such
    option; detached processes there are found by their directory. Finds the
    subreaper above first, which has adopted an earlier run's leftovers, as
    orphans probed afterwards come to this process instead."""
    if sys.platform.startswith("linux"):
        orphan_adopter()
        libc = ctypes.CDLL(None, use_errno=True)
        if libc.prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0:
            raise OSError(ctypes.get_errno(), "prctl(PR_SET_CHILD_SUBREAPER)")


def run_start():
    """When a run starting now began, as process start times tell it. Linux
    derives them from a boot time in whole seconds, which can put a process
    up to a second before the clock said, so the run counts from the second
    before."""
    return float(int(time.time()) - 1)


def snapshot():
    listing = subprocess.Popen(["ps", "-axo", "pid=,ppid=,uid="], stdout=subprocess.PIPE,
                               text=True)
    output, _ = listing.communicate()
    user, excluded = os.getuid(), {os.getpid(), listing.pid}
    found = {}
    for line in output.splitlines():
        pid, ppid, uid = (int(field) for field in line.split())
        recorded = birth(pid) if uid == user and pid not in excluded else None
        if recorded is not None:
            found[pid] = (ppid, recorded)
    directories = working_directories(found)
    return {pid: Process(pid, ppid, recorded, start_time(recorded), directories.get(pid))
            for pid, (ppid, recorded) in found.items()}


def birth(pid):
    """The kernel's record of when `pid` started, or None once it has exited,
    including when it only waits to be reaped."""
    if sys.platform.startswith("linux"):
        return linux_birth(pid)
    return macos_birth(pid)


def linux_birth(pid):
    try:
        fields = linux_stat_fields(pid)
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
    except OSError:
        return None
    # State is the third field of stat(5) and the start time the 22nd.
    if fields[0] in ("Z", "X"):
        return None
    return (boot, int(fields[19]))


def linux_stat_fields(pid):
    """The fields of `/proc/<pid>/stat` after the parenthesized command name,
    which may hold spaces, starting with the third."""
    stat = Path(f"/proc/{pid}/stat").read_text()
    return stat[stat.rindex(")") + 2:].split()


def macos_birth(pid):
    libproc = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    info = ctypes.create_string_buffer(PROC_BSDINFO_SIZE)
    if libproc.proc_pidinfo(pid, PROC_PIDTBSDINFO, ctypes.c_uint64(0), info,
                            PROC_BSDINFO_SIZE) != PROC_BSDINFO_SIZE:
        return None
    (status,) = struct.unpack_from("I", info.raw, PROC_BSDINFO_STATUS)
    if status == SZOMB:
        return None
    return struct.unpack_from("QQ", info.raw, PROC_BSDINFO_START)


def start_time(recorded):
    if sys.platform.startswith("linux"):
        boot_time = next(int(line.split()[1])
                         for line in Path("/proc/stat").read_text().splitlines()
                         if line.startswith("btime "))
        return boot_time + recorded[1] / os.sysconf("SC_CLK_TCK")
    seconds, micros = recorded
    return seconds + micros / 1_000_000


def working_directories(pids):
    if sys.platform.startswith("linux"):
        directories = {}
        for pid in pids:
            try:
                directories[pid] = Path(os.readlink(f"/proc/{pid}/cwd"))
            except OSError:
                pass
        return directories
    output = subprocess.run(["lsof", "-n", "-P", "-a", "-u", str(os.getuid()), "-d", "cwd",
                             "-Fpn"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            text=True).stdout
    directories, pid = {}, None
    for line in output.splitlines():
        if line.startswith("p"):
            pid = int(line[1:])
        elif line.startswith("n") and pid in pids:
            directories[pid] = Path(line[1:])
    return directories


def descendants(processes, ancestor):
    def descends(process):
        seen = set()
        while process.ppid not in seen:
            if process.ppid == ancestor:
                return True
            seen.add(process.ppid)
            process = processes.get(process.ppid)
            if process is None:
                return False
        return False
    return [process for process in processes.values() if descends(process)]


def inside(process, directories):
    return process.cwd is not None and any(process.cwd.is_relative_to(directory)
                                           for directory in directories)


def ancestors(processes):
    found, pid = set(), os.getppid()
    while pid not in found and pid in processes:
        found.add(pid)
        pid = processes[pid].ppid
    return found


def with_descendants(processes, roots):
    found = {process.pid: process for process in roots}
    for root in roots:
        found.update((process.pid, process) for process in descendants(processes, root.pid))
    return list(found.values())


def started_by_run(directories, since):
    """What a run that started at `since` in `directories` left running: this
    process's descendants, and the processes started since then that work in
    one of `directories`, which a detached one does even after its parent
    exited, with their own descendants wherever they work."""
    directories = [directory.resolve() for directory in directories]
    processes = snapshot()
    detached = [process for process in processes.values()
                if process.started >= since and inside(process, directories)]
    return with_descendants(processes, descendants(processes, os.getpid()) + detached)


def orphan_adopter():
    """The PID of the process that adopts this process's orphans: on Linux its
    nearest ancestor that set PR_SET_CHILD_SUBREAPER, such as `systemd --user`,
    or else init; launchd on macOS. /proc shows no such flag, so this orphans
    a process and reads its new parent, once, before `become_subreaper`."""
    global _adopter
    if not sys.platform.startswith("linux"):
        return 1
    if _adopter is None:
        _adopter = probe_adopter()
    return _adopter


def probe_adopter():
    # The kernel hands the shell's children to their adopter before the
    # shell's exit reaches this process.
    orphan = int(subprocess.run(["sh", "-c", "sleep 60 >/dev/null 2>&1 & echo $!"],
                                cwd="/", stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                text=True, check=True).stdout)
    try:
        # The parent is the fourth field of stat(5).
        return int(linux_stat_fields(orphan)[1])
    finally:
        try:
            os.kill(orphan, signal.SIGKILL)
        except ProcessLookupError:
            pass


def detached_in(directories):
    """Orphaned processes that work in one of `directories`, adopted by init,
    launchd or the subreaper that adopts this process's orphans, with their
    descendants: what an interrupted run left there, which no live process
    outside it keeps. This process's own ancestors, such as a terminal
    multiplexer's server started there, stay."""
    directories = [directory.resolve() for directory in directories]
    adopters = {1, orphan_adopter()}
    processes = snapshot()
    own = ancestors(processes)
    return with_descendants(processes, [process for process in processes.values()
                                        if process.ppid in adopters
                                        and process.pid not in own
                                        and inside(process, directories)])


def running_tree(pid):
    """The PIDs of the running processes in the tree of `pid` or in the process
    group it leads, `pid` first, without those already stopped."""
    listing = subprocess.run(["ps", "-axo", "pid=,ppid=,pgid=,stat="], stdout=subprocess.PIPE,
                             text=True, check=True).stdout
    rows = [line.split() for line in listing.splitlines()]
    return running_in_tree([(int(row[0]), int(row[1]), int(row[2]), row[3]) for row in rows], pid)


def running_in_tree(rows, root):
    """What `running_tree` finds in `rows`, each a process's PID, parent, group
    and `ps` state."""
    children = {}
    for pid, parent, _, _ in rows:
        children.setdefault(parent, []).append(pid)
    # A dictionary, as it keeps the order in which the tree is walked.
    tree = dict.fromkeys([root] + [pid for pid, _, group, _ in rows if group == root])
    unvisited = list(tree)
    while unvisited:
        for child in children.get(unvisited.pop(), []):
            if child not in tree:
                tree[child] = None
                unvisited.append(child)
    states = {pid: state for pid, _, _, state in rows}
    return [pid for pid in tree if states.get(pid, "Z")[0] not in "TZ"]


def alive(process):
    return birth(process.pid) == process.birth


def signal_if_alive(process, number):
    """Send `number` to `process` if its PID still names it, checked just
    before the signal."""
    if alive(process):
        try:
            os.kill(process.pid, number)
        except ProcessLookupError:
            pass


def stop(processes):
    for number, wait in ((signal.SIGTERM, TERM_GRACE_SECONDS),
                         (signal.SIGKILL, KILL_WAIT_SECONDS)):
        for process in processes:
            signal_if_alive(process, number)
        live = [process for process in processes if alive(process)]
        deadline = time.monotonic() + wait
        while live and time.monotonic() < deadline:
            time.sleep(0.1)
            live = [process for process in live if alive(process)]
        if not live:
            return []
    return [process for process in processes if alive(process)]
