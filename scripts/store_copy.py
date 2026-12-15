import sqlite3
import subprocess
import tempfile
from contextlib import closing
from pathlib import Path


def copy_store(store, copy):
    """Save a consistent copy of a live Shoal store or an offline database."""
    store = Path(store).resolve()
    if store == Path(copy).resolve():
        raise ValueError(f"{store} is the copy itself; pass the store it copied")
    copy.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=copy.parent) as directory:
        snapshot = Path(directory) / "copy.db"
        if store.name == "state.db" and store.with_name("daemon.sock").is_socket():
            subprocess.run(["shoal", "--state-dir", str(store.parent), "daemon", "dump",
                            "--database", str(snapshot)], check=True)
        else:
            copy_offline(store, snapshot)
        snapshot.replace(copy)


def copy_offline(store, snapshot):
    def check_lock(status, remaining, total):
        if status in (sqlite3.SQLITE_BUSY, sqlite3.SQLITE_LOCKED):
            raise ValueError(f"{store} is locked. Use shoal daemon dump --database to copy it.")

    snapshot.touch(mode=0o600, exist_ok=False)
    with closing(sqlite3.connect(f"{store.as_uri()}?mode=ro", uri=True, timeout=0)) as source:
        with closing(sqlite3.connect(snapshot)) as target:
            source.backup(target, progress=check_lock)
