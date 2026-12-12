#!/usr/bin/env sh
# Deepens the shallow checkout until it meets BASE, and writes BASE to the
# step's `base` output only once it shares a merge base with HEAD, and on a
# push only once HEAD contains it: a rewritten branch's diff would miss what
# changed. Without that output, the job's steps check everything.
#
# BASE is a PR's base, the previous head of `main` on a push, or empty. A push
# that creates the branch gives zeros.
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
