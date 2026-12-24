"""A build of Shoal in a sandbox directory, without the caller's Shoal, Git,
host or agent settings, so that nothing reaches the user's own daemon or
sessions."""
import fcntl
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

import isolated_git

ROOT = Path(__file__).resolve().parent.parent
IDENTITY = {f"GIT_{role}_{field}": value for role in ("AUTHOR", "COMMITTER")
            for field, value in (("NAME", "Shoal Demo"), ("EMAIL", "demo@example.invalid"))}
LEAKING = ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "SHOAL_", "HERDR_", "ZMX_", "HAPPY_", "REX_",
           "TMUX", "ZELLIJ")
DAEMON_START_SECONDS = 60
# The host's load, disk or absent user would hold the sandbox's work back or
# stop it, as the default disk warning holds back every new worktree on a
# small tmpfs /tmp.
MACHINE_CONFIG = """\
[machine]
keep_awake = "off"
[machine.overload.warning]
enabled = false
[machine.overload.memory]
enabled = false
[machine.overload.disk]
enabled = false
"""
# Not TMPDIR, which can itself be deep or inside a checkout.
OUTSIDE_ROOT = Path("/tmp")


def build(profile="dev"):
    output = subprocess.run(["cargo", "build", "--profile", profile, "--bin", "shoal",
                             "--message-format=json-render-diagnostics"],
                            cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
    for line in output.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("executable"):
            return Path(message["executable"])
    sys.exit("cargo built no shoal executable")


def outside_directory(sandbox):
    """The short directory, named after the sandbox, for its home and the
    directories that hold sockets. Socket paths hold about 100 bytes, and zmx
    fits session names into what its directory leaves. Shoal refuses
    workspaces inside a Git checkout, so the home cannot lie under target/."""
    digest = hashlib.sha256(str(sandbox).encode()).hexdigest()[:16]
    return OUTSIDE_ROOT / f"shoal-sandbox-{digest}"


def owner_file(outside):
    return outside / "sandbox"


def state(sandbox):
    return outside_directory(sandbox) / "state"


def home(sandbox):
    return outside_directory(sandbox) / "home"


def isolated(sandbox, identity):
    env = isolated_git.environment(home(sandbox), **identity)
    env = {name: value for name, value in env.items() if not name.startswith(LEAKING)}
    outside = outside_directory(sandbox)
    env.update(SHOAL_STATE_DIR=str(state(sandbox)), ZMX_DIR=str(outside / "zmx"),
               TMUX_TMPDIR=str(outside / "tmux"), ZELLIJ_SOCKET_DIR=str(outside / "zellij"),
               TMPDIR=str(outside / "tmp"))
    return env


def environment(sandbox, bin_dir):
    env = isolated(sandbox, IDENTITY)
    env["PATH"] = os.pathsep.join([str(bin_dir), env.get("PATH", "")])
    return env


def prepare_directories(sandbox):
    plan_tidying().apply()
    outside = outside_directory(sandbox)
    outside.mkdir(mode=0o700)
    owner_file(outside).write_text(str(sandbox))
    home(sandbox).mkdir()
    (outside / "tmux").mkdir()
    (outside / "tmp").mkdir()


def prepare_zmx_lock(sandbox):
    """Debug builds only open an existing zmx lock, leaving the user's own to
    the installed Shoal."""
    (outside_directory(sandbox) / "zmx.shoal-ownership.lock").touch()


def configure(home, text=""):
    """Write the global config of the daemon whose home is `home`, which it
    reads as it starts: MACHINE_CONFIG followed by `text`."""
    config = home / ".config" / "shoal" / "config.toml"
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text(MACHINE_CONFIG + text)


def install_stub_agent(bin_dir, env):
    """Put a `codex` that exits at once in `bin_dir`, for starts that only
    need the workspace, since every new workspace starts an agent. Returns
    `env` with `bin_dir` first on its PATH."""
    bin_dir.mkdir(exist_ok=True)
    stub = bin_dir / "codex"
    stub.write_text("#!/bin/sh\nexit 0\n")
    stub.chmod(0o755)
    return {**env, "PATH": os.pathsep.join([str(bin_dir), env.get("PATH", "")])}


def release_store_reserve(sandbox):
    """The daemon makes its store reserve again as it starts. On a tmpfs /tmp
    the reserve holds 512 MiB of memory, which stays charged to the work
    slice after the run's scope ends."""
    (state(sandbox) / "state.db.reserve").unlink(missing_ok=True)


class Tidying:
    """What a sweep of stopped sandboxes changes: the sandboxes whose store
    reserve it releases and the outside directories it removes."""

    def __init__(self, releases, removals):
        self.releases, self.removals = releases, removals

    def apply(self):
        for sandbox in self.releases:
            release_store_reserve(sandbox)
        for outside in self.removals:
            shutil.rmtree(outside, ignore_errors=True)


def plan_tidying():
    """Plan to release the store reserve of every sandbox whose daemon
    stopped, as one an interrupted run killed, and to remove the outside
    directory of each such sandbox that is gone, as with its removed
    workspace. A directory without an owner file names no sandbox, so it
    stays."""
    releases, removals = [], []
    for outside in OUTSIDE_ROOT.glob("shoal-sandbox-*"):
        try:
            sandbox = Path(owner_file(outside).read_text())
        except OSError:
            continue
        if outside_directory(sandbox) != outside or daemon_running(state(sandbox)):
            continue
        if sandbox.exists():
            releases.append(sandbox)
        else:
            removals.append(outside)
    return Tidying(releases, removals)


def daemon_running(state_directory):
    try:
        lock = open(state_directory / "daemon.lock", "rb")
    except FileNotFoundError:
        return False
    with lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return True
    return False


def remove(sandbox):
    shutil.rmtree(sandbox, ignore_errors=True)
    shutil.rmtree(outside_directory(sandbox), ignore_errors=True)


class Sandbox:
    def __init__(self, path):
        self.path = path
        self.bin_dir = path / "bin"
        self.home = home(path)
        self.env = environment(path, self.bin_dir)
        self.daemon = None

    def run(self, args, check=True, cwd=None, env=None):
        result = subprocess.run(["shoal", *args], env=env or self.env, cwd=cwd or self.home,
                                stdin=subprocess.DEVNULL, capture_output=True, text=True)
        if check and result.returncode != 0:
            sys.exit(f"shoal {' '.join(args)} failed:\n{result.stderr}")
        return result

    def clear(self):
        """Remove the last run's sandbox, stopping a daemon an interrupted run left.
        The stop runs from the sandbox, since /tmp cleaners can have removed the
        home in the outside directory."""
        if (self.bin_dir / "shoal").exists():
            self.run(["daemon", "stop"], check=False, cwd=self.path)
        remove(self.path)

    def prepare(self, shoal, prompt):
        self.clear()
        self.bin_dir.mkdir(parents=True)
        prepare_directories(self.path)
        # An empty home would start zsh's first-run wizard instead of a prompt.
        (self.home / ".zshrc").write_text(f"PROMPT='{prompt} %1~ %# '\n")
        (self.home / ".bashrc").write_text(f"PS1='{prompt} \\W \\$ '\n")
        # Nor Zellij's first-run tips over the recording.
        zellij = self.home / ".config" / "zellij"
        zellij.mkdir(parents=True)
        (zellij / "config.kdl").write_text("show_startup_tips false\nshow_release_notes false\n")
        configure(self.home)
        (self.bin_dir / "shoal").symlink_to(shoal)
        prepare_zmx_lock(self.path)

    def start_daemon(self):
        log_path = self.path / "daemon.log"
        log = open(log_path, "w")
        self.daemon = subprocess.Popen(["shoal", "daemon", "run"], env=self.env,
                                       stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        deadline = time.monotonic() + DAEMON_START_SECONDS
        while time.monotonic() < deadline and self.daemon.poll() is None:
            status = self.run(["--json", "status"], check=False)
            if status.returncode == 0 and json.loads(status.stdout).get("running"):
                return
            time.sleep(0.1)
        self.daemon.kill()
        sys.exit(f"the daemon did not start; see {log_path}")

    def stop_daemon(self):
        if self.daemon is None:
            return
        self.run(["daemon", "stop"], check=False)
        self.daemon.wait()
        self.daemon = None
        release_store_reserve(self.path)
