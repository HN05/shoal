"""Project reachable spaces and Quint's answers for the Rust guard tests."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

SPEC = "crates/shoal-daemon/specs/space_guards.qnt"
CASES = Path(SPEC).with_suffix(".json")


def project(probe):
    presence = probe["presence"]
    probe["presence"] = (presence["value"]["tag"] if presence["tag"] == "Preparing"
                         else presence["tag"])
    probe["agent"] = probe["agent"]["tag"]
    work = probe["work"]
    probe["work"] = None if work["tag"] == "Open" else work["value"]
    probe["expected"] = dict(probe["expected"]["#map"])
    return json.dumps(probe, sort_keys=True, separators=(",", ":"))


def generate(directory):
    command = ["quint", "run", SPEC, "--init", "start", "--step", "sample",
               "--backend", "rust", "--max-steps", "80", "--max-samples", "60",
               "--n-traces", "60", "--seed", "1", "--verbosity", "0",
               "--out-itf", str(directory / "trace{seq}.json")]
    subprocess.run(command, check=True)
    probes = {project(probe) for trace in directory.glob("trace*.json")
              for state in json.loads(trace.read_text())["states"] for probe in state["probes"]}
    if not probes:
        raise ValueError("Quint wrote no probes")
    return "[\n" + ",\n".join(sorted(probes)) + "\n]\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    with tempfile.TemporaryDirectory() as directory:
        output = generate(Path(directory))
    if parser.parse_args().check:
        if output != CASES.read_text():
            raise SystemExit("Refresh the guard probes with python3 scripts/space_guards.py")
    else:
        CASES.write_text(output)


if __name__ == "__main__":
    main()
