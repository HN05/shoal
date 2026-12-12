import sqlite3
from pathlib import Path


def copy_store(store, copy):
    """Copy the SQLite database *store* into *copy*, consistently even while
    a daemon writes it, without changing it. *store* must be another file
    than *copy*, which the copy replaces."""
    if Path(store).resolve() == Path(copy).resolve():
        raise ValueError(f"{store} is the copy itself; pass the store it copied")
    copy.parent.mkdir(parents=True, exist_ok=True)
    copy.unlink(missing_ok=True)
    source = sqlite3.connect(f"{Path(store).resolve().as_uri()}?mode=ro", uri=True)
    try:
        target = sqlite3.connect(copy)
        try:
            source.backup(target)
        finally:
            target.close()
    finally:
        source.close()
