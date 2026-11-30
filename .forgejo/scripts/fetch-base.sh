#!/usr/bin/env sh
# Fetches the commit a Docker job compares its checkout with into the shallow
# checkout, deepening both histories until they meet, as
# scripts/affected_packages.py and diffs against the base need. Writes the
# base to the step's `base` output only once it shares a merge base with HEAD,
# and on a push only once HEAD contains it. Without that output, the job's
# steps check everything.
#
# Reads BASE: a PR's base, the previous head of `main` on a push to it, and
# empty for a dispatch. A push that creates the branch gives zeros. One that
# rewinds or rewrites it gives a base HEAD does not contain, whose diff would
# miss what changed. Also reads SHA, the commit checked out, TOKEN, and the
# runner's GITHUB_EVENT_NAME.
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
if ! git merge-base "$BASE" HEAD > /dev/null 2>&1; then
  echo "no merge base with $BASE: checking everything"
elif [ "$GITHUB_EVENT_NAME" = push ] && ! git merge-base --is-ancestor "$BASE" HEAD; then
  echo "the push does not build on $BASE: checking everything"
else
  echo "base=$BASE" >> "$GITHUB_OUTPUT"
fi
