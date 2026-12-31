"""Final build outputs of its own for a script's `cargo nextest` runs.

Cargo hard-links the programs it builds into the target directory, such as to
`target/debug/shoal`. A build of other packages can resolve other features. It
then links another program to the same path, which removes the one running
tests still start. A run with a private target directory keeps its programs,
and shares every compiled unit through the usual build directory."""
import contextlib
import fcntl
import itertools
import json
import os
import re
import shutil
import subprocess
import uuid
from dataclasses import dataclass
from pathlib import Path

SLOTS = "private-outputs"
DIRECTORY_NAME = re.compile(rb"run-[0-9a-f]{32}")


class NoOutputs(Exception):
    """There is no place for a run's own outputs."""


@dataclass(frozen=True)
class PrivateOutputs:
    # For `cargo nextest run`: the private directories, then the caller's own.
    arguments: list
    # Pass this descriptor to nextest, whose tests inherit it. The directory
    # stays theirs until the last of them ends, however this script ends.
    lock: int


@dataclass(frozen=True)
class Directories:
    target: Path
    build: Path


@contextlib.contextmanager
def private_outputs(arguments, cwd=None):
    """The outputs of nextest runs in `cwd` with the caller's `arguments`. The
    directories those, the environment or Cargo's config name hold them."""
    target, rest = split_target_directory(arguments)
    directories = cargo_directories(target, config_arguments(rest), cwd)
    slots = own_directory(directories.target / SLOTS)
    number, lock = first_free(slots)
    try:
        clear_free(slots)
        directory = create_directory(slots, lock)
        yield PrivateOutputs(["--target-dir", str(directory), "--config",
                              f"build.build-dir={toml_string(directories.build)}", *rest], lock)
    finally:
        os.close(lock)
        # A test that outlived nextest still holds the lock. The slot's next
        # holder clears it then. After a `cargo clean`, nothing is left to clear.
        with contextlib.suppress(FileNotFoundError):
            if (again := acquire(slots, number)) is not None:
                os.close(again)


def own_directory(path):
    """`path` as a directory itself: a link would put the outputs elsewhere."""
    if path.is_symlink():
        raise NoOutputs(f"{path} is a symbolic link")
    path.mkdir(parents=True, exist_ok=True)
    return path


def first_free(slots):
    for number in itertools.count():
        if (lock := acquire(slots, number)) is not None:
            return number, lock


def clear_free(slots):
    """Remove the directories that killed runs left in slots now free."""
    for path in slots.glob("*.lock"):
        if path.stem.isdecimal() and (lock := acquire(slots, path.stem)) is not None:
            os.close(lock)


def acquire(slots, number):
    """The lock of the slot `number`, whose last directory is gone, or None
    while another holds it or when its lock file is not one of ours."""
    path = slots / f"{number}.lock"
    lock = os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o644)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        # `cargo clean` removes a held lock's file, and another run may have
        # locked the file that replaced it.
        ours = os.path.samestat(os.fstat(lock), path.stat()) and clear(slots, lock)
    except (BlockingIOError, FileNotFoundError):
        ours = False
    except BaseException:
        os.close(lock)
        raise
    if not ours:
        os.close(lock)
        return None
    return lock


def create_directory(slots, lock):
    """A new directory for the holder of `lock`. The lock file names it once it
    is made, so a run that ends in between leaves an empty directory at most."""
    name = f"run-{uuid.uuid4().hex}"
    directory = slots / name
    directory.mkdir()
    os.pwrite(lock, name.encode(), 0)
    return directory


def clear(slots, lock):
    """Remove the directory the held lock file names, and only that one.
    False when the file holds something else, which it keeps."""
    name = os.pread(lock, 4096, 0)
    if not name:
        return True
    if not DIRECTORY_NAME.fullmatch(name):
        return False
    with contextlib.suppress(FileNotFoundError):
        shutil.rmtree(slots / name.decode())
    os.ftruncate(lock, 0)
    return True


def split_target_directory(arguments):
    """The last `--target-dir` among `arguments`, or None, and the others.
    Those after `--` go to the test binaries."""
    end = arguments.index("--") if "--" in arguments else len(arguments)
    options, target, rest = iter(arguments[:end]), None, []
    for argument in options:
        name, equals, value = argument.partition("=")
        if name != "--target-dir":
            rest.append(argument)
            # An option's value is no option, whatever it looks like.
            if argument == "--config":
                rest += itertools.islice(options, 1)
        else:
            target = value if equals else next(options, None)
            if not target:
                raise NoOutputs("--target-dir names no directory")
    return target, rest + arguments[end:]


def config_arguments(arguments):
    """The `--config` options among `arguments`, which can name directories."""
    end = arguments.index("--") if "--" in arguments else len(arguments)
    options, found = iter(arguments[:end]), []
    for argument in options:
        if argument == "--config":
            found += [argument, *itertools.islice(options, 1)]
        elif argument.startswith("--config="):
            found.append(argument)
    return found


def cargo_directories(target, config, cwd):
    """Where Cargo builds in `cwd`, with `target` as its `--target-dir` unless
    that is None."""
    env = {**os.environ, "CARGO_TARGET_DIR": target} if target else None
    metadata = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", *config],
        cwd=cwd, env=env, stdout=subprocess.PIPE, text=True)
    if metadata.returncode != 0:
        raise NoOutputs(f"cargo metadata exited with status {metadata.returncode}")
    found = json.loads(metadata.stdout)
    return Directories(Path(found["target_directory"]), Path(found["build_directory"]))


def toml_string(path):
    return json.dumps(str(path), ensure_ascii=False)
