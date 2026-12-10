"""Waits for Shoal's attestation of a CI check on a commit.

Usage: attested.py --check NAME --commit SHA [--wait SECONDS]

Reads the commit's statuses through the forge's API at GITHUB_API_URL, for
the repository GITHUB_REPOSITORY, with the token in ATTEST_TOKEN, until the
status shoal/attest/NAME shows success or the wait ends. Writes
attested=true or attested=false to the file GITHUB_OUTPUT names. A read
that fails counts as no attestation, so the job runs its steps."""
import argparse
import json
import os
import sys
import time
import urllib.request

POLL_SECONDS = 5
READ_TIMEOUT_SECONDS = 20


def context(check):
    """The context of the status that attests *check*."""
    return f"shoal/attest/{check}"


def attested(statuses, check):
    """Whether *statuses*, the forge's combined status of a commit, show
    *check* attested. GitHub names a status's state `state`, Forgejo
    `status`."""
    wanted = context(check)
    return any(status.get("context") == wanted
               and (status.get("state") or status.get("status")) == "success"
               for status in statuses)


def read_statuses(api, repository, commit, token):
    """The latest status of each context on *commit*."""
    url = f"{api}/repos/{repository}/commits/{commit}/status?per_page=100&limit=50"
    request = urllib.request.Request(url, headers={"Authorization": f"token {token}",
                                                   "Accept": "application/json"})
    with urllib.request.urlopen(request, timeout=READ_TIMEOUT_SECONDS) as response:
        return json.load(response).get("statuses") or []


def wait_for(check, read, wait, clock=time.monotonic, sleep=time.sleep):
    """Whether *read* shows *check* attested within *wait* seconds. It
    reads once more after the wait ends."""
    deadline = clock() + wait
    while True:
        try:
            if attested(read(), check):
                return True
        except (OSError, ValueError) as error:
            print(f"could not read the commit's statuses: {error}", file=sys.stderr)
        left = deadline - clock()
        if left <= 0:
            return False
        sleep(min(POLL_SECONDS, left))


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--wait", type=float, default=45)
    arguments = parser.parse_args()
    api, repository = os.environ["GITHUB_API_URL"], os.environ["GITHUB_REPOSITORY"]
    token = os.environ.get("ATTEST_TOKEN", "")

    def read():
        return read_statuses(api, repository, arguments.commit, token)

    found = wait_for(arguments.check, read, arguments.wait)
    name = context(arguments.check)
    print(f"{name} attested {arguments.commit}" if found
          else f"no {name} on {arguments.commit}: running the check")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"attested={'true' if found else 'false'}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
