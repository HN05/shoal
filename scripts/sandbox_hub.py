"""Shoal daemons in sandboxes of their own, each a machine, and a hub among
them that the others join through the command transport, as
`shoal network join --connect` does."""
import contextlib
import json
import shlex
import subprocess
import sys
import time
from pathlib import Path

from sandbox import isolated, outside_directory, prepare_directories, remove

DAEMON_START_SECONDS = 60
JOIN_SECONDS = 60
HUB_CONFIG = '[machine.hub]\nenabled = true\nlisten = "127.0.0.1:0"\n'


class Machine:
    """A daemon of the build `shoal` in the sandbox `path`, named `name`,
    whose commits are made as `identity` and whose log is daemon.log there."""

    def __init__(self, name, path, shoal, identity):
        self.name, self.path, self.shoal = name, path, shoal
        path.mkdir(parents=True)
        prepare_directories(path)
        self.env = isolated(path, identity)
        self.log_path = path / "daemon.log"

    @property
    def home(self):
        return Path(self.env["HOME"])

    def configure(self, text):
        """Write the global config, which the daemon reads as it starts."""
        config = self.home / ".config" / "shoal" / "config.toml"
        config.parent.mkdir(parents=True, exist_ok=True)
        config.write_text(text)

    def run(self, args, check=False, prefix=()):
        """Run `shoal args` here, after the command `prefix` names."""
        result = subprocess.run([*prefix, str(self.shoal), *args], env=self.env,
                                cwd=self.home, stdin=subprocess.DEVNULL,
                                capture_output=True, text=True)
        if check and result.returncode != 0:
            sys.exit(f"shoal {shlex.join(args)} failed on {self.name}:\n{result.stderr}")
        return result

    def json(self, args):
        """What `shoal args` prints as JSON, which must succeed."""
        return json.loads(self.run(["--json", *args], check=True).stdout)

    @contextlib.contextmanager
    def running(self, prefix=()):
        """The daemon in the foreground, run after the command `prefix` names,
        stopped on exit."""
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
        """Join `hub` under this machine's name, once its link is open."""
        connect = shlex.join([str(self.shoal), "--state-dir", hub.env["SHOAL_STATE_DIR"],
                              "daemon", "connect"])
        self.json(["network", "join", "--connect", connect, "--name", self.name])
        wait_until(f"the link of {self.name} to the hub",
                   lambda: self.json(["status"])["daemon"]["hub"].get("connected") is True)

    def register(self, repo, name):
        """Register the repository at `repo` as `name`, and return the name."""
        self.run(["repo", "add", str(repo), "--name", name], check=True)
        return name

    def create_workspace(self, repository, branch):
        """The ID of a new workspace of `repository` on the new branch `branch`."""
        return self.json(["create", repository, "--branch", branch])["id"]

    def listed(self, space):
        """The space `space` as this machine lists it, none until it does."""
        listed = self.json(["list"])
        return next((entry for entry in listed if entry["id"] == space), None)

    def remove(self):
        remove(self.path)

    def kept(self):
        """The directories this machine keeps its files in."""
        return f"{self.path} and {outside_directory(self.path)}"


def wait_until(what, ready, seconds=JOIN_SECONDS):
    """Poll `ready` until it holds, exiting after `seconds`."""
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
