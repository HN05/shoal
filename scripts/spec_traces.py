"""Write the traces a spec's replay test reads, `quint run --mbt` traces of
fixed seeds beside the spec in `specs/traces/<spec>/`, or replay traces of
random seeds, as CI's fresh-trace job does. docs/design/states.md says how
the replay ties a spec to the code."""
import argparse
import json
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from affected_packages import Workspace, cargo_metadata

# A trace is as long as a simulation's, which the spec job runs.
STEPS = 40
# What Quint records about a trace's making, which changes on every run.
UNSTABLE_META = ("description", "timestamp")
# The ignored test of a spec's package that replays the traces this
# variable names.
FRESH_TEST = "fresh_traces_replay_against_the_decisions"
REPLAY_TRACES = "SHOAL_REPLAY_TRACES"


def corpus(spec):
    """The directory of *spec*'s traces, a path such as
    crates/shoal-daemon/specs/spaces.qnt."""
    spec = Path(spec)
    return spec.parent / "traces" / spec.stem


def trace_name(seed):
    return f"seed-{seed}.itf.json"


def seeds(directory):
    """The seeds of the traces in *directory*, in order."""
    return sorted(int(path.name.removeprefix("seed-").removesuffix(".itf.json"))
                  for path in Path(directory).glob(trace_name("*")))


def normalized(text):
    """*text*, a trace Quint wrote, without what changes from run to run,
    with one state per line so that a change of the spec shows where it
    starts."""
    trace = json.loads(text)
    for key in UNSTABLE_META:
        trace["#meta"].pop(key, None)
    states = trace.pop("states")
    head = json.dumps(trace, separators=(",", ":"))
    lines = ",\n".join(json.dumps(state, separators=(",", ":")) for state in states)
    return f'{head[:-1]},"states":[\n{lines}\n]}}\n'


def write(spec, seed, directory):
    """Writes *spec*'s trace of *seed* into *directory*."""
    out = Path(directory) / trace_name(seed)
    command = ["quint", "run", str(spec), "--mbt", "--backend", "rust",
               "--max-steps", str(STEPS), "--max-samples", "1", "--n-traces", "1",
               "--seed", str(seed), "--out-itf", str(out)]
    ran = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if ran.returncode != 0 or not out.exists():
        raise RuntimeError(f"{' '.join(command)} failed:\n{ran.stdout}")
    out.write_text(normalized(out.read_text()))


def write_all(spec, chosen, directory):
    """Writes *spec*'s traces of the *chosen* seeds into *directory*, in
    parallel."""
    Path(directory).mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor() as pool:
        list(pool.map(lambda seed: write(spec, seed, directory), chosen))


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
    """Each spec with a corpus, the spec's path relative to the working
    directory."""
    return sorted(str(directory.parent.parent / f"{directory.name}.qnt")
                  for directory in Path("crates").glob("*/specs/traces/*") if directory.is_dir())


def replay_fresh(spec, package, count):
    """Replays *count* traces of random seeds of *spec* with *package*'s
    fresh-trace test, and returns whether they replayed."""
    chosen = [random.randrange(1, 2**31) for _ in range(count)]
    print(f"{spec}: seeds {' '.join(map(str, chosen))}", flush=True)
    with tempfile.TemporaryDirectory() as directory:
        write_all(spec, chosen, directory)
        command = ["cargo", "test", "--locked", "-p", package, "--lib", "--",
                   "--ignored", "--exact", f"specs::{Path(spec).stem}::tests::{FRESH_TEST}"]
        replayed = subprocess.run(command, env={**os.environ, REPLAY_TRACES: directory})
    if replayed.returncode != 0:
        print(f"::error file={spec}::a fresh trace of {spec} does not replay; its seed names "
              f"the trace, and `python3 scripts/spec_traces.py corpus {spec} --seed <seed>` "
              "adds it to the corpus", file=sys.stderr)
    return replayed.returncode == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    corpus_command = commands.add_parser(
        "corpus", help="write the traces of the corpus' seeds anew, and of each --seed")
    corpus_command.add_argument("spec", help="the spec's path, such as "
                                "crates/shoal-daemon/specs/spaces.qnt")
    corpus_command.add_argument("--seed", type=int, action="append", default=[],
                                help="a seed to add to the corpus")
    fresh_command = commands.add_parser(
        "fresh", help="replay traces of random seeds of each spec with a corpus")
    fresh_command.add_argument("--count", type=int, default=16, help="traces per spec")
    arguments = parser.parse_args()
    if arguments.command == "corpus":
        directory = corpus(arguments.spec)
        chosen = sorted(set(seeds(directory)) | set(arguments.seed))
        if not chosen:
            sys.exit("the corpus has no seeds yet; name them with --seed")
        write_all(arguments.spec, chosen, directory)
        return
    workspace = Workspace.from_metadata(cargo_metadata())
    results = [replay_fresh(spec, workspace.owner(spec), arguments.count)
               for spec in replayed_specs()]
    if not all(results):
        sys.exit(1)


if __name__ == "__main__":
    main()
