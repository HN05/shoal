"""Print the workspace packages that must build for wasm32-unknown-unknown:
those whose manifest sets `wasm32 = true` under `[package.metadata.shoal]`.
Given package names, such as the ones a PR affects, print only those among
them; `all` or no names prints every one."""
import sys

from affected_packages import cargo_metadata


def wasm_packages(metadata, among=None):
    """The sorted names of *metadata*'s members marked for wasm32, limited
    to the names in *among* unless it is None."""
    members = set(metadata["workspace_members"])
    marked = {package["name"] for package in metadata["packages"]
              if package["id"] in members
              and ((package.get("metadata") or {}).get("shoal") or {}).get("wasm32") is True}
    if among is not None:
        marked &= set(among)
    return sorted(marked)


def main():
    names = sys.argv[1:]
    among = None if not names or names == ["all"] else names
    print(" ".join(wasm_packages(cargo_metadata(), among)))


if __name__ == "__main__":
    main()
