import socket
import sqlite3
import subprocess
from contextlib import closing
from pathlib import Path


def copy_store(store, copy):
    """Save a consistent copy of a live Shoal store or an offline database."""
    store = Path(store).resolve()
    if store == Path(copy).resolve():
        raise ValueError(f"{store} is the copy itself; pass the store it copied")
    copy.parent.mkdir(parents=True, exist_ok=True)
    # The same dump command for the same copy, so an approval of it holds
    # for the next run.
    snapshot = copy.with_name(f"{copy.name}.partial")
    snapshot.unlink(missing_ok=True)
    try:
        if store.name == "state.db" and daemon_listening(store.with_name("daemon.sock")):
            subprocess.run(["shoal", "--state-dir", str(store.parent), "daemon", "dump",
                            "--database", str(snapshot)], check=True)
        else:
            copy_offline(store, snapshot)
        snapshot.replace(copy)
    finally:
        snapshot.unlink(missing_ok=True)


def daemon_listening(path):
    if not path.is_socket():
        return False
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as probe:
        try:
            probe.connect(str(path))
        except (ConnectionRefusedError, FileNotFoundError):
            return False
    return True


def copy_offline(store, snapshot):
    def check_lock(status, remaining, total):
        if status in (sqlite3.SQLITE_BUSY, sqlite3.SQLITE_LOCKED):
            raise ValueError(f"{store} is locked. Use shoal daemon dump --database to copy it.")

    snapshot.touch(mode=0o600, exist_ok=False)
    with closing(sqlite3.connect(f"{store.as_uri()}?mode=ro", uri=True, timeout=0)) as source:
        with closing(sqlite3.connect(snapshot)) as target:
            source.backup(target, progress=check_lock)
