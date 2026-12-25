"""Write a spec's traces of many seeds with one `quint run`.

Quint spends most of a short run parsing the spec, and takes one seed per
run. It hands the parsed spec to an evaluator it looks up in QUINT_HOME, so
`write` points it at a home whose evaluator is this script, which runs the
real evaluator once per seed. Each trace is the one `quint run --seed` alone
writes."""
import json
import os
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path


def workers():
    """Count only CPUs the process can run on inside a restricted runner."""
    if hasattr(os, "sched_getaffinity"):
        return len(os.sched_getaffinity(0))
    return os.cpu_count() or 1


def quint_home():
    return Path(os.environ.get("QUINT_HOME") or Path.home() / ".quint")


def batch_home(home, seeds, directory):
    """Fill *directory* with a Quint home whose evaluators run those of
    *home* once for each of *seeds*."""
    evaluators = sorted(home.glob("rust-evaluator-*/quint_evaluator*"))
    if not evaluators:
        raise RuntimeError(f"{home} holds no Quint evaluator; set QUINT_HOME to the directory "
                           "that does, or run `quint run` once to download it")
    for evaluator in evaluators:
        batch = directory / evaluator.relative_to(home)
        batch.parent.mkdir(exist_ok=True)
        command = shlex.join([sys.executable, __file__, str(evaluator), json.dumps(seeds)])
        batch.write_text(f'#!/bin/sh\nexec {command} "$@"\n')
        batch.chmod(0o755)


def write(spec, seeds, steps, directory):
    """Write *spec*'s trace of each of *seeds*, in Quint's format, and return
    their paths in the order of *seeds*."""
    paths = [Path(directory) / f"{index}.itf.json" for index in range(len(seeds))]
    with tempfile.TemporaryDirectory() as home:
        batch_home(quint_home(), seeds, Path(home))
        command = ["quint", "run", str(spec), "--mbt", "--backend", "rust",
                   "--max-steps", str(steps), "--max-samples", str(len(seeds)),
                   "--n-traces", str(len(seeds)), "--out-itf", str(Path(directory) / "{seq}.itf.json")]
        ran = subprocess.run(command, env={**os.environ, "QUINT_HOME": home},
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if ran.returncode != 0 or not all(path.exists() for path in paths):
        raise RuntimeError(f"{' '.join(command)} failed for the seeds {seeds}:\n{ran.stdout}")
    return paths


def request(simulation, seed):
    """The input of the evaluator that asks for the one trace of *seed*."""
    return {**simulation, "seed": seed, "nruns": 1, "ntraces": 1, "nthreads": 1}


def merged(outcomes):
    """One outcome with every trace, or the first that is not `ok`, which
    makes Quint report it and fail."""
    for outcome in outcomes:
        if outcome["status"] != "ok":
            return outcome
    return {**outcomes[0], "bestTraces": [trace for outcome in outcomes
                                          for trace in outcome["bestTraces"]]}


def evaluate(evaluator, seeds, arguments):
    simulation = json.load(sys.stdin)

    def outcome(seed):
        ran = subprocess.run([evaluator, *arguments], input=json.dumps(request(simulation, seed)),
                             check=True, stdout=subprocess.PIPE, text=True)
        return json.loads(ran.stdout.splitlines()[-1])

    # Each batch already occupies one worker in the spec or fresh-trace pool.
    print(json.dumps(merged([outcome(seed) for seed in seeds])))


if __name__ == "__main__":
    evaluate(sys.argv[1], json.loads(sys.argv[2]), sys.argv[3:])
