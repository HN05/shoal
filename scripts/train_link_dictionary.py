"""Train the hub link's zstd dictionary from the link messages the tests build.

The tests that open hub links, and the daemons they start, record each
message a link compresses, as MessagePack, while `HUB_LINK_SAMPLES` names a
directory. This runs them, then trains the dictionary from the samples large
enough to compress and writes it where `shoal-hub` builds it in. A stale dictionary
only compresses less: run this again when the link's messages change shape a
lot. It needs `cargo nextest` and the `zstd` command.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DICTIONARY = ROOT / "crates/shoal-hub/src/compression/link.dict"
# The tests that open hub links: those of the hub and the daemon, and the
# root package's tests of joined machines.
TESTS = "package(=shoal-hub) | package(=shoal-daemon) | (package(=shoal) & binary(=integration) & test(/^hub::/))"
# What the tests run with of this process's environment. Some messages carry
# the tests' own environment, and the dictionary keeps what recurs in them, so
# the runner's other variables, its secrets among them, stay out.
KEPT = ("PATH", "HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN")
# The fewest bytes the link compresses, `SMALLEST` in `compression.rs`.
SMALLEST = 256
# The dictionary's size: larger ones gain little on messages this size, and
# each process keeps a copy per compression level.
SIZE = 64 << 10


def record(samples: Path) -> None:
    """Run the tests, which leave their messages in `samples`."""
    environment = {name: os.environ[name] for name in KEPT if name in os.environ}
    environment["HUB_LINK_SAMPLES"] = str(samples)
    # A failing test still recorded what it sent, so the run goes on.
    subprocess.run(["cargo", "nextest", "run", "--no-fail-fast", "-E", TESTS],
                   cwd=ROOT, env=environment, check=False)


def training_files(samples: Path) -> list[Path]:
    """The MessagePack samples the link would compress."""
    return sorted(path for path in samples.glob("*.msgpack") if path.stat().st_size >= SMALLEST)


def train(files: list[Path], output: Path) -> None:
    with tempfile.NamedTemporaryFile("w", suffix=".txt") as listing:
        listing.write("".join(f"{path}\n" for path in files))
        listing.flush()
        subprocess.run(["zstd", "--train", "--filelist", listing.name, f"--maxdict={SIZE}",
                        "-o", str(output), "-f"], check=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--samples", type=Path,
                        help="keep the samples in this directory instead of a temporary one")
    parser.add_argument("--reuse", action="store_true",
                        help="train from the samples already in --samples, without running the tests")
    arguments = parser.parse_args()
    if arguments.reuse and arguments.samples is None:
        parser.error("--reuse needs --samples")
    with tempfile.TemporaryDirectory() as temporary:
        samples = arguments.samples or Path(temporary)
        samples.mkdir(parents=True, exist_ok=True)
        if not arguments.reuse:
            record(samples)
        files = training_files(samples)
        if not files:
            print(f"no samples of {SMALLEST} bytes or more in {samples}", file=sys.stderr)
            return 1
        print(f"training from {len(files)} samples", file=sys.stderr)
        train(files, DICTIONARY)
    return 0


if __name__ == "__main__":
    sys.exit(main())
