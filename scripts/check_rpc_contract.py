#!/usr/bin/env python3
"""Check that the public API's protocol version rises with its contract.

`check_rpc_contract.py <base>` compares the OpenRPC document that the working
tree holds with the one its merge base with the Git revision <base> commits.
The contract is every method and each parameter, result, error and
notification it reaches, without descriptions or the order of lists. During
0.x, a change to it, an addition included, needs a higher minor version than
both the merge base and <base> name, so a branch that changes the contract
takes the version after the newest one.
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys

DOCUMENT = "crates/shoal-bindings/openrpc.json"
SCHEMAS = "#/components/schemas/"
# Keys whose value maps names to schemas, so a `description` among its keys
# names a field rather than describing one.
NAMED_SCHEMAS = {"properties", "patternProperties", "definitions", "$defs"}
# What describes or documents a method without changing what a client sends
# or receives: the `shoal-client` operation it calls.
UNCONTRACTED_METHOD_KEYS = {"description", "x-shoal-client"}


def version(document):
    text = document["info"]["version"]
    major, minor = text.split(".")
    return int(major), int(minor)


def canonical(value, names=False):
    """`value` without descriptions, its lists in a fixed order."""
    if isinstance(value, dict):
        return {key: canonical(item, key in NAMED_SCHEMAS)
                for key, item in value.items() if names or key != "description"}
    if isinstance(value, list):
        return sorted((canonical(item) for item in value), key=lambda item: json.dumps(item, sort_keys=True))
    return value


def references(value):
    if isinstance(value, dict):
        reference = value.get("$ref")
        if isinstance(reference, str) and reference.startswith(SCHEMAS):
            yield reference[len(SCHEMAS):]
        for item in value.values():
            yield from references(item)
    elif isinstance(value, list):
        for item in value:
            yield from references(item)


def contract(document):
    """The parts of `document` that clients depend on, by name."""
    methods = {method["name"]: {key: value for key, value in method.items()
                                if key not in UNCONTRACTED_METHOD_KEYS}
               for method in document["methods"]}
    notifications = {notification["name"]: notification
                     for notification in document.get("x-shoal-notifications", [])}
    failure = document.get("x-shoal-failure")
    schemas = document.get("components", {}).get("schemas", {})
    reachable, pending = set(), list(references([methods, notifications, failure]))
    while pending:
        name = pending.pop()
        if name not in reachable and name in schemas:
            reachable.add(name)
            pending.extend(references(schemas[name]))
    parts = {f"method {name}": method for name, method in methods.items()}
    parts.update({f"notification {name}": notification for name, notification in notifications.items()})
    parts["failure"] = failure
    parts.update({f"schema {name}": schemas[name] for name in reachable})
    return {name: canonical(part) for name, part in parts.items()}


def changes(base, head):
    """The names of the contract's parts that `head` adds, removes or changes."""
    before, after = contract(base), contract(head)
    return sorted(name for name in before.keys() | after.keys() if before.get(name) != after.get(name))


def problem(merge_base, base, head):
    """Why `head`, which branched from `merge_base`, may not follow `base`,
    or None."""
    changed = changes(merge_base, head)
    newest = max(version(merge_base), version(base))
    if not changed or version(head) > newest:
        return None
    major, minor = newest
    rebase = "Raise"
    if version(base) > version(merge_base):
        rebase = f"Rebase onto the base, which raised it to {base['info']['version']}, and raise"
    return (f"The public API's contract changed, but its protocol stays {head['info']['version']}.\n"
            f"Changed: {', '.join(changed)}.\n"
            f"{rebase} `PROTOCOL` in crates/shoal-rpc/src/lib.rs to \"{major}.{minor + 1}\" "
            "and run `shoal run generate`.")


def committed(revision):
    """The document `revision` commits, or None before the repository committed one."""
    shown = subprocess.run(["git", "show", f"{revision}:{DOCUMENT}"], capture_output=True, text=True)
    if shown.returncode != 0:
        exists = subprocess.run(["git", "cat-file", "-e", revision], capture_output=True)
        if exists.returncode != 0:
            raise ValueError(f"cannot read the revision {revision}")
        return None
    return json.loads(shown.stdout)


def merge_base(revision):
    merged = subprocess.run(["git", "merge-base", revision, "HEAD"], capture_output=True, text=True)
    if merged.returncode != 0:
        raise ValueError(f"HEAD shares no history with {revision}")
    return merged.stdout.strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("base", help="the revision whose committed contract the working tree's follows")
    args = parser.parse_args()
    try:
        base = committed(args.base)
        branched = committed(merge_base(args.base))
    except ValueError as error:
        parser.exit(1, f"{error}\n")
    if base is None or branched is None:
        print(f"the merge base with {args.base} commits no {DOCUMENT}; nothing to compare")
        return
    head = json.loads(Path(DOCUMENT).read_text())
    message = problem(branched, base, head)
    if message:
        parser.exit(1, message + "\n")
    print(f"The public API's protocol {head['info']['version']} follows {base['info']['version']}.")


if __name__ == "__main__":
    sys.exit(main())
