#!/usr/bin/env python3
"""Try a development build of Shoal against sample data.

Builds Shoal, starts its daemon in a fresh sandbox under target/demo, fills
it with a repository, workspaces, a thread, an approval request, a ready
mark and a notification, then opens a shell where `shoal` is that build.
Each workspace starts with a stand-in agent that exits at once, so the
workspaces are stopped and the alerts begin with those exits. Leaving the
shell stops the daemon; the next run starts over.

  python3 scripts/demo.py
  shoal demo start shoal -- python3 scripts/demo.py   # Offer it as a demo"""
import json
import os
import subprocess
import sys

from sandbox import ROOT, Sandbox, build, install_stub_agent

SANDBOX = ROOT / "target" / "demo"
# Only the starts that fill the sandbox find it, so the shell keeps the real agents.
STUB_AGENT = SANDBOX / "stub-agent"
REPOSITORY = "acme-app"
WORKSPACES = ("fix-login", "new-onboarding", "refactor-api")


def start(sandbox, stub_env, repo, branch):
    """The number of a new workspace on `branch`, once its stub agent has exited."""
    started = sandbox.run(["--json", "start", str(repo), "--branch", branch, "--agent", "codex",
                           "--mode", "worker", "--here", "--now", "--wait"], env=stub_env)
    return str(json.loads(started.stdout)["number"])


def in_workspace(sandbox, workspace, args, check=True):
    return sandbox.run(["run", "--workspace", workspace, "--", "shoal", *args], check)


def repository(env):
    repo = SANDBOX / REPOSITORY
    repo.mkdir()
    (repo / "README.md").write_text("Sample repository for the Shoal demo\n")
    # Agents need approval for this port, so the inbox has a request to decide.
    (repo / ".shoal.toml").write_text("[ports.web]\nrequires_approval = true\n")
    for args in (["init", "-q", "-b", "main"], ["add", "."], ["commit", "-qm", "Start"]):
        subprocess.run(["git", "-C", str(repo), *args], env=env, check=True)
    return repo


def ask_about_session_cache(sandbox, login):
    opened = in_workspace(sandbox, login,
                          ["--json", "thread", "open", "Session cache database"])
    thread = json.loads(opened.stdout)["selector"]
    in_workspace(sandbox, login,
                 ["send", thread, "Which database should the session cache use?",
                  "--recommend", "SQLite", "--reason", "No server to run",
                  "--choice", "SQLite", "--choice", "Postgres"])


def fill(sandbox, stub_env):
    repo = repository(sandbox.env)
    sandbox.run(["repo", "add", str(repo)])
    login, onboarding, api = (start(sandbox, stub_env, repo, branch) for branch in WORKSPACES)
    ask_about_session_cache(sandbox, login)
    in_workspace(sandbox, login, ["send", "Login fix pushed; checks are running"])
    # Pending approval exits 2 by design.
    in_workspace(sandbox, onboarding,
                 ["acquire", "port", "web", "--reason", "Preview the onboarding flow"],
                 check=False)
    in_workspace(sandbox, api, ["ready"])


def shell(env):
    print("Shoal development build with sample data. Try `shoal`, `shoal inbox`,\n"
          "`shoal list` and `shoal thread list`. Exit the shell to stop.", flush=True)
    program = os.environ.get("SHELL") or "/bin/sh"
    return subprocess.call([program, "-i"], env=env, cwd=env["HOME"])


def main():
    sandbox = Sandbox(SANDBOX)
    sandbox.prepare(build(), "shoal-demo")
    stub_env = install_stub_agent(STUB_AGENT, sandbox.env)
    sandbox.start_daemon()
    try:
        fill(sandbox, stub_env)
        return shell(sandbox.env)
    finally:
        sandbox.stop_daemon()


if __name__ == "__main__":
    sys.exit(main())
