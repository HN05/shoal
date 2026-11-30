#!/usr/bin/env sh
# Fetches the commit a Docker job compares its checkout with into the shallow
# checkout, deepening both histories until they meet, as
# scripts/affected_packages.py and diffs against the base need. Writes the
# base to the step's `base` output only once it shares a merge base with HEAD.
# Without that output, the job's steps check everything.
#
# Reads BASE: a PR's base, the previous head of `main` on a push to it, and
# empty for a dispatch. A push that creates or force-pushes the branch gives
# zeros or a commit HEAD does not contain, which leave the output out too.
# Also reads SHA, the commit checked out, and TOKEN.
set -eu
case "$BASE" in
  "" | *[!0]*) ;;
  *) BASE="" ;;
esac
[ -n "$BASE" ] || exit 0
auth="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$TOKEN" | base64 | tr -d '\n')"
git -c http.extraheader="$auth" fetch -q --depth 1 origin "$BASE" ||
  echo "could not fetch the base $BASE"
for depth in 50 500; do
  git merge-base "$BASE" HEAD > /dev/null 2>&1 && break
  git -c http.extraheader="$auth" fetch -q --depth "$depth" origin "$SHA" "$BASE" ||
    break
done
if git merge-base "$BASE" HEAD > /dev/null 2>&1; then
  echo "base=$BASE" >> "$GITHUB_OUTPUT"
else
  echo "no merge base with $BASE: checking everything"
fi
