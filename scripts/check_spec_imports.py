"""Fail when a Quint file lies outside the `specs/` directory of a workspace
package, or when a spec imports the spec of a package that its manifest does
not depend on. docs/design/states.md says why specs follow the crate
graph."""
import sys

from affected_packages import Workspace, cargo_metadata
from check_crate_dependencies import declared_dependencies
from check_specs import imports, quint_files


def spec_owner(workspace, path):
    """The package whose `specs/` directory holds *path*, or None."""
    owner = workspace.owner(path)
    if owner is None:
        return None
    return owner if any(path.startswith(f"{directory}specs/")
                        for directory in workspace.directories[owner]) else None


def problems(workspace, declared, files):
    """(path, problem) for each of *files*, a map of each Quint file's path to
    its text, that lies outside a package's `specs/`, and for each import
    of a spec whose package the importer's package does not depend on, by
    the (dependency, kind) pairs *declared* lists for each package."""
    found = []
    for path, text in sorted(files.items()):
        owner = spec_owner(workspace, path)
        if owner is None:
            found.append((path, "lies outside the `specs/` directory of a workspace package"))
            continue
        may_import = {owner, *(dependency for dependency, kind in declared.get(owner, [])
                               if kind == "normal")}
        for target in imports(path, text):
            imported = spec_owner(workspace, target)
            if imported is None:
                found.append((path, f"imports `{target}`, which is no package's spec"))
            elif imported not in may_import:
                found.append((path, f"imports `{target}` of {imported}, which {owner} "
                                    "does not depend on"))
    return found


def main():
    metadata = cargo_metadata()
    workspace = Workspace.from_metadata(metadata)
    found = problems(workspace, declared_dependencies(metadata), quint_files())
    for path, problem in found:
        print(f"::error file={path}::{path} {problem}; docs/design/states.md says where "
              "specs live", file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
