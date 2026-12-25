"""Write the corpus of traces a spec's replay test reads, `quint run --mbt`
traces of fixed seeds beside the spec in `specs/traces/<spec>/`, or replay
traces of random seeds, as CI's fresh-trace job does.
docs/design/states.md#replay says how a replay ties a spec to the code."""
import argparse
import json
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path, PurePosixPath

from affected_packages import Workspace, cargo_metadata
from cargo_test_binaries import built_binaries, cargo_env
from spec_report import report
import quint_traces

# The most steps a trace takes, as many as the spec job's simulation.
STEPS = 80
UNSTABLE_META = ("description", "timestamp")
# The ignored test, in the `specs::<spec>` module of the spec's package,
# that replays the traces in the directory REPLAY_TRACES names.
FRESH_TEST = "tests::fresh_traces_replay"
REPLAY_TRACES = "SHOAL_REPLAY_TRACES"
# The traces a test process replays, one after another.
SHARD = 8


def corpus(spec):
    spec = Path(spec)
    return spec.parent / "traces" / spec.stem


def spec_of(path):
    path = PurePosixPath(path)
    if len(path.parts) < 4 or path.parts[-4:-2] != ("specs", "traces"):
        return None
    return str(path.parent.parent.parent / f"{path.parent.name}.qnt")


def trace_name(seed):
    return f"seed-{seed}.itf.json"


def seeds(directory):
    return sorted(int(path.name.removeprefix("seed-").removesuffix(".itf.json"))
                  for path in Path(directory).glob(trace_name("*")))


def normalized(text):
    """*text*, a trace Quint wrote, without what changes from run to run,
    with one state per line, so that a diff shows the step where a change
    of the spec starts."""
    trace = json.loads(text)
    for key in UNSTABLE_META:
        trace["#meta"].pop(key, None)
    states = trace.pop("states")
    head = json.dumps(trace, separators=(",", ":"), sort_keys=True)
    lines = ",\n".join(json.dumps(state, separators=(",", ":"), sort_keys=True)
                       for state in states)
    return f'{head[:-1]},"states":[\n{lines}\n]}}\n'


def write_all(spec, chosen, directory):
    Path(directory).mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as raw:
        for seed, path in zip(chosen, quint_traces.write(spec, chosen, STEPS, raw)):
            (Path(directory) / trace_name(seed)).write_text(normalized(path.read_text()))


def stale(spec):
    """The traces of *spec*'s corpus that its seeds no longer write, by
    name, or [] when its corpus is current or it has none."""
    committed = corpus(spec)
    chosen = seeds(committed)
    if not chosen:
        return []
    with tempfile.TemporaryDirectory() as fresh:
        write_all(spec, chosen, fresh)
        return [trace_name(seed) for seed in chosen
                if (Path(fresh) / trace_name(seed)).read_text()
                != (committed / trace_name(seed)).read_text()]


def replayed_specs():
    return sorted(str(directory.parent.parent / f"{directory.name}.qnt")
                  for directory in Path("crates").glob("*/specs/traces/*") if directory.is_dir())


def test_binaries(packages):
    """The library test binary of each of *packages*, by the package's
    directory. One build of them all compiles their shared dependencies once,
    where a build per package compiles them anew for each set of features."""
    command = ["cargo", "test", "--locked", "--lib", "--no-run",
               "--message-format", "json-render-diagnostics",
               *(argument for package in packages for argument in ("-p", package))]
    built = subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True)
    return {directory: executable
            for _, executable, directory in built_binaries(built.stdout.splitlines())}


def shards(chosen):
    return [chosen[start:start + SHARD] for start in range(0, len(chosen), SHARD)]


def write_shards(spec, count, directory):
    """Write *count* traces of random seeds of *spec* and return the directory
    of each shard."""
    chosen = random.sample(range(1, 2**31), count)
    written = Path(directory) / "all"
    write_all(spec, chosen, written)
    directories = []
    for index, shard in enumerate(shards(chosen)):
        target = Path(directory) / str(index)
        target.mkdir()
        for seed in shard:
            (written / trace_name(seed)).rename(target / trace_name(seed))
        directories.append(target)
    return directories


def replay(spec, binary, traces):
    """(passed, output) of the fresh-trace test of *spec* in *binary* on the
    directory *traces*."""
    package = Path(spec).resolve().parent.parent
    ran = subprocess.run(
        [binary, "--ignored", "--exact", f"specs::{Path(spec).stem}::{FRESH_TEST}"], cwd=package,
        env={**cargo_env(), "CARGO_MANIFEST_DIR": str(package), REPLAY_TRACES: str(traces)},
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    # A filter that matches no test passes.
    return ran.returncode == 0 and "1 passed" in ran.stdout, ran.stdout


def replay_fresh(specs, owner, count):
    """Replay *count* traces of random seeds of each of *specs* with the
    fresh-trace test of its package, and return {spec: (passed, output)}."""
    results = {}
    with tempfile.TemporaryDirectory() as directory, ThreadPoolExecutor(quint_traces.workers()) as pool:
        written = {spec: pool.submit(write_shards, spec, count, make(directory, index))
                   for index, spec in enumerate(specs)}
        built = test_binaries(sorted({owner(spec) for spec in specs}))
        replays = {spec: [pool.submit(replay, spec, binary_of(spec, built), traces)
                          for traces in shard.result()]
                   for spec, shard in written.items()}
        for spec, shard in replays.items():
            failures = [output for passed, output in (ran.result() for ran in shard) if not passed]
            summary = f"{spec}: {count} traces, {len(failures)} of {len(shard)} shards fail"
            results[spec] = (not failures, "\n".join([summary, *failures]))
    return results


def make(directory, index):
    made = Path(directory) / str(index)
    made.mkdir()
    return made


def binary_of(spec, built):
    return built[str(Path(spec).resolve().parent.parent)]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    corpus_command = commands.add_parser(
        "corpus", help="write the traces of the corpus' seeds anew, and of each --seed")
    corpus_command.add_argument("spec", help="the spec's path, such as "
                                "crates/shoal-agents/specs/executions.qnt")
    corpus_command.add_argument("--seed", type=int, action="append", default=[],
                                help="a seed to add to the corpus")
    fresh_command = commands.add_parser(
        "fresh", help="replay traces of random seeds of each spec with a corpus")
    fresh_command.add_argument("--count", type=int, default=64, help="traces per spec")
    arguments = parser.parse_args()
    if arguments.command == "corpus":
        directory = corpus(arguments.spec)
        chosen = sorted(set(seeds(directory)) | set(arguments.seed))
        if not chosen:
            sys.exit("the corpus has no seeds yet; name them with --seed")
        write_all(arguments.spec, chosen, directory)
        return
    workspace = Workspace.from_metadata(cargo_metadata())
    results = replay_fresh(replayed_specs(), workspace.owner, arguments.count)
    print(report(results), flush=True)
    failed = [spec for spec, (passed, _) in results.items() if not passed]
    for spec in failed:
        print(f"::error file={spec}::a fresh trace of {spec} does not replay; the failure "
              f"names its seed, and `python3 scripts/spec_traces.py corpus {spec} --seed "
              "<seed>` adds it to the corpus", file=sys.stderr)
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
