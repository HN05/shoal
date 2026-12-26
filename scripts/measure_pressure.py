#!/usr/bin/env python3
"""Record what Linux reports while memory is short in different ways, in small
virtual machines with a kernel, control groups and swap of their own. Nothing
stalls on the machine it runs on, so the installed daemon sees no pressure.

Each scenario prints one JSON line a second: memory stall, reclaim, refaults
and swap of the machine and of the control groups `work` and `neighbour`, with
the progress of what runs in each. A scenario that times work prints that too.

It needs QEMU, KVM, a readable kernel and Python in /usr. The guests hold up
to --at-once GiB. Run it through shoal run:

  shoal run -- python3 scripts/measure_pressure.py --out DIR [SCENARIO...]"""
import argparse
import concurrent.futures
import ctypes
import json
import mmap
import os
import platform
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

MIB = 1 << 20
PAGE = mmap.PAGESIZE
GUEST_MIB = 1024
SWAP_MIB = 1024
FILE_MIB = 3072
SLICE_HIGH_MIB = 600
PREFIX = "LAB "
CGROUPS = Path("/sys/fs/cgroup")
STATS = ("workingset_refault_anon", "workingset_refault_file", "workingset_activate_anon",
         "workingset_activate_file", "workingset_restore_anon", "workingset_restore_file",
         "pgscan_direct", "pgsteal_direct", "pgscan_kswapd", "pgsteal_kswapd",
         "pgsteal_anon", "pgsteal_file", "pswpin", "pswpout",
         "allocstall_normal", "allocstall_movable", "compact_stall", "compact_migrate_scanned",
         "pgmajfault")


# What runs in the guest.

class Progress:
    """Counts what each load did, in memory its processes share."""

    def __init__(self):
        self.shared = mmap.mmap(-1, PAGE)

    def add(self, slot, count):
        at = slot * 8
        self.shared[at:at + 8] = struct.pack("Q", self.read(slot) + count)

    def read(self, slot):
        return struct.unpack("Q", self.shared[slot * 8:slot * 8 + 8])[0]


def filled(mib):
    """Anonymous pages the kernel cannot drop as zeroes."""
    held = mmap.mmap(-1, mib * MIB, flags=mmap.MAP_PRIVATE | mmap.MAP_ANONYMOUS)
    for at in range(0, len(held), PAGE):
        held[at] = at // PAGE % 255 + 1
    return held


def touch(held, size=None):
    for at in range(0, size or len(held), PAGE):
        held[at] ^= 0x80


def anon(count, mib):
    """Use all of `mib` over and over."""
    held = filled(mib)
    while True:
        touch(held)
        count(mib)


def cache(count, mib):
    """Read a file larger than memory once after the other, as a backup does."""
    with open("/dev/vdc", "rb", buffering=0) as file:
        while True:
            file.seek(0)
            for _ in range(mib):
                file.read(MIB)
                count(1)


def trickle(count, mib, rate):
    """Fill the page cache from a file, then read on at `rate` MiB/s."""
    with open("/dev/vdc", "rb", buffering=0) as file:
        for at in range(FILE_MIB):
            file.read(MIB)
            count(1)
            if at >= mib:
                time.sleep(1 / rate)


def code(mib):
    """A mapped file in the page cache, where faults alone would take minutes to
    bring it."""
    with open("/dev/vdc", "rb", buffering=0) as file:
        for _ in range(mib):
            file.read(MIB)
        held = mmap.mmap(file.fileno(), mib * MIB, prot=mmap.PROT_READ)
    held.madvise(mmap.MADV_RANDOM)
    return held


def mapped(count, mib):
    """Use all of a mapped file over and over, as programs use their code."""
    held = code(mib)
    while True:
        sum(held[at] for at in range(0, len(held), PAGE))
        count(mib)


def huge(count, mib):
    """Take and give back huge pages, which the kernel has to compact for."""
    while True:
        held = mmap.mmap(-1, mib * MIB, flags=mmap.MAP_PRIVATE | mmap.MAP_ANONYMOUS)
        held.madvise(mmap.MADV_HUGEPAGE)
        touch(held)
        held.close()
        count(mib)


def squeezed(count, mib, grows):
    """Use a mapped file that fits in memory, then grow until it does not."""
    held = code(mib)
    for _ in range(5):
        sum(held[at] for at in range(0, len(held), PAGE))
    grown = filled(grows)
    while True:
        for start in range(0, len(held), MIB):
            sum(held[at] for at in range(start, start + MIB, PAGE))
            count(1)
        touch(grown, MIB)


def idle(count, mib):
    """Hold `mib` without using it, as an idle agent does."""
    held = filled(mib)
    count(mib)
    signal.pause()
    held.close()


def build(count, peak, hot, work_seconds):
    """Reach `peak`, then take `work_seconds` of CPU time and use `hot` of it."""
    held = filled(peak)
    count(1)
    until = time.process_time() + work_seconds
    while time.process_time() < until:
        touch(held, hot * MIB)
        count(1)


def fork(load, group, slot, progress, *args):
    pid = os.fork()
    if pid == 0:
        try:
            (CGROUPS / group / "cgroup.procs").write_text(str(os.getpid()))
            load(lambda count: progress.add(slot, count), *args)
        except BaseException as error:  # noqa: BLE001 - a guest child reports, then ends
            print(f"{PREFIX}{json.dumps({'error': repr(error)})}", flush=True)
            os._exit(1)
        os._exit(0)
    return pid


def pressure(path):
    try:
        lines = path.read_text().splitlines()
    except FileNotFoundError:
        return None
    kinds = {}
    for line in lines:
        kind, *fields = line.split()
        kinds[kind] = {name: float(value) for name, value in
                       (field.split("=") for field in fields)}
    return kinds


def counters(text, names=None):
    pairs = (line.split()[:2] for line in text.splitlines())
    return {name: int(value) for name, value in pairs if names is None or name in names}


def group(name):
    path = CGROUPS / name
    return {"stall": pressure(path / "memory.pressure"),
            "current_mib": int((path / "memory.current").read_text()) // MIB,
            "swap_mib": int((path / "memory.swap.current").read_text()) // MIB,
            "events": counters((path / "memory.events.local").read_text()),
            "stat": counters((path / "memory.stat").read_text(), STATS)}


def machine():
    meminfo = {line.split(":")[0]: int(line.split()[1]) // 1024
               for line in Path("/proc/meminfo").read_text().splitlines()}
    return {"stall": pressure(Path("/proc/pressure/memory")),
            "total_mib": meminfo["MemTotal"], "available_mib": meminfo["MemAvailable"],
            "swap_free_mib": meminfo["SwapFree"],
            "stat": counters(Path("/proc/vmstat").read_text(), STATS)}


def emit(**fields):
    print(PREFIX + json.dumps(fields), flush=True)


def follow(progress, seconds, started):
    ends = time.monotonic() + seconds
    while time.monotonic() < ends:
        emit(at=round(time.monotonic() - started, 2), machine=machine(), work=group("work"),
             neighbour=group("neighbour"), progress=[progress.read(slot) for slot in range(4)])
        time.sleep(1)


# Each load as (load, group, its arguments), and what caps each group in MiB.
LOADS = {
    "calm": ([(anon, "work", 200)], {}),
    "backup-in-work": ([(cache, "work", FILE_MIB), (anon, "work", 100)], {"work": SLICE_HIGH_MIB}),
    "backup-outside": ([(cache, "neighbour", FILE_MIB), (anon, "work", 200)],
                       {"work": SLICE_HIGH_MIB}),
    "compaction": ([(cache, "neighbour", FILE_MIB), (huge, "work", 200), (huge, "work", 200)],
                   {"work": SLICE_HIGH_MIB}),
    "capped-neighbour": ([(anon, "neighbour", 200), (idle, "work", 100)],
                         {"work": SLICE_HIGH_MIB, "neighbour": 120}),
    "capped-neighbour-cache": ([(mapped, "neighbour", 200), (idle, "work", 100)],
                               {"work": SLICE_HIGH_MIB, "neighbour": 120}),
    "work-thrashes": ([(anon, "work", 400), (anon, "work", 400)], {"work": SLICE_HIGH_MIB}),
    "work-thrashes-uncapped": ([(anon, "work", 600), (anon, "work", 600)], {}),
    "outside-thrashes": ([(anon, "neighbour", 600), (anon, "neighbour", 600),
                          (idle, "work", 100)], {"work": SLICE_HIGH_MIB}),
    "outside-short-work-idle": ([(idle, "work", 450), (anon, "neighbour", 700)],
                                {"work": SLICE_HIGH_MIB}),
    "code-thrashes": ([(mapped, "work", 700), (anon, "work", 500)], {}),
    "code-past-limit": ([(mapped, "work", 700)], {"work": SLICE_HIGH_MIB}),
    "code-squeezed": ([(squeezed, "work", 500, 550)], {}),
    "capped-neighbour-beside-reader": ([(anon, "neighbour", 200), (trickle, "work", 700, 10),
                                        (idle, "work", 100)], {"neighbour": 120}),
    "capped-neighbour-beside-backup": ([(anon, "neighbour", 200), (cache, "work", FILE_MIB),
                                        (idle, "work", 100)], {"neighbour": 120}),
}


def load_scenario(name, progress, started):
    loads, caps = LOADS[name]
    for capped, mib in caps.items():
        (CGROUPS / capped / "memory.high").write_text(str(mib * MIB))
    follow(progress, 2, started)
    pids = [fork(load, where, slot, progress, *args)
            for slot, (load, where, *args) in enumerate(loads)]
    follow(progress, 18, started)
    if any(os.waitpid(pid, os.WNOHANG)[0] for pid in pids):
        raise RuntimeError("a load ended before its recording did")


def finished(pid, options=0):
    """Whether `pid` ended. One that failed or was killed fails the recording."""
    ended, status = os.waitpid(pid, options)
    if ended and status != 0:
        raise RuntimeError(f"a load ended with status {status}")
    return ended != 0


def overlap(progress, started, hot, work_seconds):
    """Time two builds one after the other, then together through swap."""
    peak = 550
    begun = time.monotonic()
    for slot in (0, 1):
        finished(fork(build, "work", slot, progress, peak, hot, work_seconds))
    apart = time.monotonic() - begun
    before, begun = machine(), time.monotonic()
    pids = [fork(build, "work", slot, progress, peak, hot, work_seconds) for slot in (2, 3)]
    limit = begun + 40
    while pids and time.monotonic() < limit:
        pids = [pid for pid in pids if not finished(pid, os.WNOHANG)]
        emit(at=round(time.monotonic() - started, 2), machine=machine(), work=group("work"),
             progress=[progress.read(slot) for slot in range(4)])
        time.sleep(0.5)
    together = time.monotonic() - begun
    after = machine()
    emit(timed={"hot_mib": hot, "peak_mib": peak, "apart_seconds": round(apart, 2),
                "together_seconds": round(together, 2), "finished": not pids,
                "swapped_in_mib": (after["stat"]["pswpin"] - before["stat"]["pswpin"]) * PAGE
                // MIB,
                "swapped_out_mib": (after["stat"]["pswpout"] - before["stat"]["pswpout"]) * PAGE
                // MIB})


def until(held, seconds=60):
    """The seconds until `held`, long enough to read 500 MiB back at 20 MiB/s."""
    begun = time.monotonic()
    while not held():
        if time.monotonic() - begun > seconds:
            raise TimeoutError(f"nothing to measure within {seconds} seconds")
        time.sleep(0.01)
    return round(time.monotonic() - begun, 2)


def response(progress, _started):
    """Time what a pause with a reclaim frees, its way back, and a stop."""
    size = 500
    work = CGROUPS / "work"
    resident = lambda: int((work / "memory.current").read_text()) // MIB
    pid = fork(anon, "work", 0, progress, size)
    until(lambda: progress.read(0) >= 2 * size)
    before = resident()
    (work / "cgroup.freeze").write_text("1")
    begun = time.monotonic()
    try:
        (work / "memory.reclaim").write_text(str(before * MIB))
    except OSError as error:
        emit(partial=error.errno)
    paused_in, left = time.monotonic() - begun, resident()
    passes, begun = progress.read(0), time.monotonic()
    (work / "cgroup.freeze").write_text("0")
    until(lambda: progress.read(0) >= passes + 2 * size)
    back_in = time.monotonic() - begun
    passes, begun = progress.read(0), time.monotonic()
    until(lambda: progress.read(0) >= passes + 2 * size)
    warm = time.monotonic() - begun
    held = resident()
    os.kill(pid, signal.SIGKILL)
    stopped_in = until(lambda: resident() < held // 10)
    emit(timed={"held_mib": before, "left_mib": left, "pause_seconds": round(paused_in, 2),
                "two_passes_after_seconds": round(back_in, 2),
                "two_passes_warm_seconds": round(warm, 2), "stop_seconds": stopped_in})


# The seconds a scenario takes, its swap device's MiB/s, and whether it swaps.
SCENARIOS = {name: {"swap_rate": 150} for name in LOADS}
SCENARIOS |= {
    "work-thrashes-slow-swap": {"load": "work-thrashes", "swap_rate": 20},
    "code-squeezed-no-swap": {"load": "code-squeezed", "swap_rate": None},
    "overlap-cold": {"hot": 50, "work_seconds": 10, "swap_rate": 150},
    "overlap-cold-short": {"hot": 50, "work_seconds": 1, "swap_rate": 150},
    "overlap-cold-slow-swap": {"hot": 50, "work_seconds": 10, "swap_rate": 20},
    "overlap-hot": {"hot": 500, "work_seconds": 10, "swap_rate": 150},
    "response": {"swap_rate": 150},
    "response-slow-swap": {"swap_rate": 20},
    "response-no-swap": {"swap_rate": None},
}


def guest(name):
    libc = ctypes.CDLL(None, use_errno=True)
    for kind, target in (("proc", "/proc"), ("sysfs", "/sys"), ("cgroup2", str(CGROUPS))):
        if libc.mount(b"none", target.encode(), kind.encode(), 0, None) != 0:
            raise OSError(ctypes.get_errno(), f"mount {target}")
    scenario = SCENARIOS[name]
    if scenario["swap_rate"] and libc.swapon(b"/dev/vdb", 0) != 0:
        raise OSError(ctypes.get_errno(), "swapon")
    # The recorder must not wait for its own pages.
    libc.mlockall(3)
    (CGROUPS / "cgroup.subtree_control").write_text("+memory +cpu")
    for made in ("work", "neighbour"):
        (CGROUPS / made).mkdir()
    progress, started = Progress(), time.monotonic()
    if name.startswith("overlap"):
        overlap(progress, started, scenario["hot"], scenario["work_seconds"])
    elif name.startswith("response"):
        response(progress, started)
    else:
        load_scenario(scenario.get("load", name), progress, started)


def init(name):
    try:
        guest(name)
        emit(done=True)
    except BaseException as error:  # noqa: BLE001 - PID 1 reports, then ends the guest
        emit(error=repr(error))
    finally:
        ctypes.CDLL(None).reboot(0x1234567)


# What runs on the host.

def root_image(directory):
    """An ext4 image of the system's Python and this script."""
    python = Path("/usr/bin/python3").resolve()
    stage = directory / "root"
    libraries = Path(subprocess.run(
        [python, "-I", "-c", "import os; print(os.path.dirname(os.__file__))"],
        capture_output=True, text=True, check=True).stdout.strip())
    skipped = shutil.ignore_patterns("test", "site-packages", "config-*", "*.opt-*", "idlelib",
                                     "ensurepip", "tkinter")
    shutil.copytree(libraries, stage / libraries.relative_to("/"), ignore=skipped, symlinks=True)
    linked = [python, *(libraries / "lib-dynload").glob("_ctypes.*")]
    listed = "".join(subprocess.run(["ldd", binary], capture_output=True, text=True,
                                    check=True).stdout for binary in linked)
    needed = {word for word in listed.split() if word.startswith("/")}
    for path in {str(python), *needed}:
        target = stage / path.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(path, target)
    for made in ("proc", "sys", "dev", "tmp"):
        (stage / made).mkdir()
    shutil.copy(__file__, stage / "lab.py")
    image = directory / "root.img"
    subprocess.run(["mkfs.ext4", "-q", "-d", stage, image, "256M"], check=True)
    return image, python


def sparse(path, mib):
    with path.open("wb") as file:
        file.truncate(mib * MIB)
    return path


def drive(path, rate=None, readonly=False):
    options = f"file={path},if=virtio,format=raw,cache=none"
    if readonly:
        options += ",readonly=on"
    if rate:
        options += f",throttling.bps-total={rate * MIB}"
    return ["-drive", options]


def console(command, seconds):
    """What `command` prints until it ends, or is killed after `seconds`."""
    try:
        printed = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                 stdin=subprocess.DEVNULL, timeout=seconds, check=False).stdout
    except subprocess.TimeoutExpired as late:
        printed = late.stdout or b""
    return printed.decode(errors="replace")


def completed(lines):
    """Whether a guest recorded its scenario to the end, with every load alive."""
    try:
        read = [json.loads(line) for line in lines]
    except json.JSONDecodeError:
        return False
    return bool(read) and read[-1] == {"done": True} and not any("error" in it for it in read)


def boot(name, root, python, kernel, directory, out):
    swap = sparse(directory / f"{name}.swap", SWAP_MIB)
    subprocess.run(["mkswap", "-q", swap], check=True)
    file = sparse(directory / f"{name}.file", FILE_MIB)
    append = (f"console=ttyS0 quiet loglevel=1 root=/dev/vda ro panic=-1 "
              f"init={python} -- -I /lab.py --guest {name}")
    command = ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-smp", "2",
               "-m", str(GUEST_MIB), "-nographic", "-no-reboot", "-nic", "none",
               "-kernel", str(kernel), "-append", append, *drive(root, readonly=True),
               *drive(swap, SCENARIOS[name]["swap_rate"]), *drive(file, 300, readonly=True)]
    printed = console(command, seconds=150)
    lines = [line[line.index(PREFIX) + len(PREFIX):] for line in printed.splitlines()
             if PREFIX in line]
    (out / f"{name}.jsonl").write_text("".join(f"{line}\n" for line in lines))
    if not completed(lines):
        (out / f"{name}.console").write_text(printed)
        return f"{name}: did not finish, see {out / f'{name}.console'}"
    return f"{name}: {len(lines) - 1} readings"


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--guest", help=argparse.SUPPRESS)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--at-once", type=int, default=4)
    parser.add_argument("--kernel", type=Path,
                        default=Path(f"/lib/modules/{platform.release()}/vmlinuz"))
    parser.add_argument("scenario", nargs="*")
    args = parser.parse_args()
    if args.guest:
        return init(args.guest)
    if args.out is None:
        parser.error("--out names the directory for the readings")
    names = args.scenario or list(SCENARIOS)
    if unknown := set(names) - set(SCENARIOS):
        parser.error(f"unknown scenarios: {', '.join(sorted(unknown))}")
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="pressure-", dir=args.out) as made:
        directory = Path(made)
        root, python = root_image(directory)
        with concurrent.futures.ThreadPoolExecutor(args.at_once) as pool:
            runs = [pool.submit(boot, name, root, python, args.kernel, directory, args.out)
                    for name in names]
            results = [run.result() for run in runs]
    print("\n".join(results))
    return any("did not finish" in result for result in results)


if __name__ == "__main__":
    sys.exit(main())
