#!/usr/bin/env python3
"""Archive a signed Shoal.app as a gzipped tar that depends only on its files
and the given time: entries in name order, that time as every mtime, root as
the owner, no extended attributes and no gzip timestamp.

Usage: archive-app.py <Shoal.app> <output.tar.gz> <mtime>

The macOS release job runs this with macOS's own Python 3.9. macOS's tar
would add AppleDouble files for extended attributes, and has no options for
the rest."""
import gzip
from pathlib import Path
import sys
import tarfile


def archive(app, output, mtime):
    def normalized(info):
        info.mtime = mtime
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        return info

    with open(output, "wb") as raw, \
            gzip.GzipFile(filename="", mode="wb", fileobj=raw, compresslevel=9, mtime=0) as compressed, \
            tarfile.open(fileobj=compressed, mode="w", format=tarfile.GNU_FORMAT) as tar:
        # Since Python 3.7, add() recurses in sorted order.
        tar.add(app, arcname=app.name, filter=normalized)


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    archive(Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3]))


if __name__ == "__main__":
    main()
