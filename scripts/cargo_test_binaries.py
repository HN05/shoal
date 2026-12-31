"""The test binaries a Cargo build leaves, and the environment `cargo test`
gives them, for scripts that run the binaries directly."""
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def cargo_env():
    return config_env((ROOT / ".cargo" / "config.toml").read_text(), os.environ)


def config_env(config, environ):
    """`environ` with the plain string variables of `config`'s [env] table,
    which a variable already set overrides."""
    env, section = {}, None
    for line in config.splitlines():
        line = line.strip()
        if line.startswith("["):
            section = line
        elif section == "[env]" and "=" in line and not line.startswith("#"):
            name, value = (part.strip() for part in line.split("=", 1))
            env[name] = value.strip('"')
    return {**env, **environ}


def program_env(lines):
    """The variables that name the built programs, as Cargo sets them for
    integration tests. A test binary can carry a path from an earlier build."""
    messages = map(json.loads, lines)
    return {f"CARGO_BIN_EXE_{message['target']['name']}": message["executable"]
            for message in messages
            if message.get("reason") == "compiler-artifact" and message.get("executable")
            and message["target"]["kind"] == ["bin"] and not message["profile"]["test"]}


def built_binaries(lines):
    found = []
    for line in lines:
        message = json.loads(line)
        # A proc-macro's tests need the toolchain's libraries, which only
        # cargo puts on the library path; they have none here.
        if (message.get("reason") == "compiler-artifact" and message.get("executable")
                and message["profile"]["test"] and message["target"]["kind"] != ["proc-macro"]):
            target = message["target"]
            name = target["name"] if target["kind"] == ["test"] else f"{target['name']} ({target['kind'][0]})"
            found.append((name, message["executable"], str(Path(message["manifest_path"]).parent)))
    return found
