"""Shoal daemons in sandboxes of their own, each a machine, and a hub among
them that the others join through the command transport, as
`shoal network join --connect` does."""
import contextlib
import json
import os
import shlex
import subprocess
import sys
import time
from pathlib import Path

from sandbox import (isolated, outside_directory, prepare_directories, release_store_reserve,
                     remove)

DAEMON_START_SECONDS = 60
JOIN_SECONDS = 60
# The host's load, disk or absent user would hold work back or stop it, which
# changes what is measured.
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
HUB_CONFIG = '[machine.hub]\nenabled = true\nlisten = "127.0.0.1:0"\n'


class Machine:
    """A daemon of the build `shoal` in the sandbox `path`, whose log is
    daemon.log there."""

    def __init__(self, name, path, shoal, identity):
        self.name, self.path, self.shoal = name, path, shoal
        path.mkdir(parents=True)
        prepare_directories(path)
        self.env = isolated(path, identity)
        self.log_path = path / "daemon.log"
        self.configure("")
        self.install_stub_agent()

    @property
    def home(self):
        return Path(self.env["HOME"])

    def install_stub_agent(self):
        """Put a `codex` that exits at once first on the machine's PATH, since
        every new workspace starts an agent."""
        bin_dir = self.path / "bin"
        bin_dir.mkdir()
        stub = bin_dir / "codex"
        stub.write_text("#!/bin/sh\nexit 0\n")
        stub.chmod(0o755)
        self.env["PATH"] = os.pathsep.join([str(bin_dir), self.env.get("PATH", "")])

    def configure(self, text):
        """Add `text` to the global config, which the daemon reads as it starts."""
        config = self.home / ".config" / "shoal" / "config.toml"
        config.parent.mkdir(parents=True, exist_ok=True)
        config.write_text(MACHINE_CONFIG + text)

    def run(self, args, check=False, prefix=()):
        result = subprocess.run([*prefix, str(self.shoal), *args], env=self.env,
                                cwd=self.home, stdin=subprocess.DEVNULL,
                                capture_output=True, text=True)
        if check and result.returncode != 0:
            sys.exit(f"shoal {shlex.join(args)} failed on {self.name}:\n{result.stderr}")
        return result

    def json(self, args):
        return json.loads(self.run(["--json", *args], check=True).stdout)

    @contextlib.contextmanager
    def running(self, prefix=()):
        with open(self.log_path, "w") as log:
            daemon = subprocess.Popen([*prefix, str(self.shoal), "daemon", "run"],
                                      env=self.env, stdin=subprocess.DEVNULL,
                                      stdout=log, stderr=log)
            try:
                self.wait_for_daemon(daemon)
                yield
            finally:
                self.run(["daemon", "stop"])
                daemon.wait()
                release_store_reserve(self.path)

    def wait_for_daemon(self, daemon):
        deadline = time.monotonic() + DAEMON_START_SECONDS
        while time.monotonic() < deadline and daemon.poll() is None:
            status = self.run(["--json", "status"])
            if status.returncode == 0 and json.loads(status.stdout).get("running"):
                return
            time.sleep(0.1)
        daemon.kill()
        sys.exit(f"the daemon of {self.name} did not start; see {self.log_path}")

    def join(self, hub):
        connect = shlex.join([str(self.shoal), "--state-dir", hub.env["SHOAL_STATE_DIR"],
                              "daemon", "connect"])
        self.json(["network", "join", "--connect", connect, "--name", self.name])
        wait_until(f"the link of {self.name} to the hub",
                   lambda: self.json(["status"])["daemon"]["hub"].get("connected") is True)

    def register(self, repo, name):
        self.run(["repo", "add", str(repo), "--name", name], check=True)
        return name

    def create_workspace(self, repository, branch):
        """The ready workspace of a new space on `branch`, whose stub agent has exited."""
        return self.json(["start", repository, "--branch", branch, "--agent", "codex",
                          "--mode", "worker", "--here", "--now", "--wait"])

    def listed(self, space):
        listed = self.json(["list"])
        return next((entry for entry in listed if entry["id"] == space), None)

    def remove(self):
        remove(self.path)

    def kept(self):
        return f"{self.path} and {outside_directory(self.path)}"


def wait_until(what, ready, seconds=JOIN_SECONDS):
    deadline = time.monotonic() + seconds
    while not ready():
        if time.monotonic() >= deadline:
            sys.exit(f"gave up waiting for {what} after {seconds}s")
        time.sleep(0.1)


def visible_across(owner, caller, space):
    """The number of `owner`'s space `space` once it is past its preparation
    and `caller` lists it under the number `owner` does, which the hub's
    renumbering settles."""
    def agreed():
        own, seen = owner.listed(space), caller.listed(space)
        if own and seen and own["state"] != "preparing" and own["number"] == seen.get("number"):
            return own["number"]
        return None
    wait_until(f"{caller.name} to list the space of {owner.name}", lambda: agreed() is not None)
    return agreed()
