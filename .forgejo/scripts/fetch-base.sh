#!/usr/bin/env sh
# Deepens a shallow checkout until it meets BASE, and writes BASE to the
# step's `base` output only once it shares a merge base with HEAD, and on a
# push only once HEAD contains it: a rewritten branch's diff would miss what
# changed. Without that output, the job's steps check everything.
#
# BASE is a PR's base, the previous head of `main` on a push, or empty. A push
# that creates the branch gives zeros. A merge queue's candidate, pushed to
# `shoal/queue/<branch>` as REF names, builds on <branch>, so its base is that
# branch's head rather than the previous candidate.
set -eu
auth="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$TOKEN" | base64 | tr -d '\n')"
case "${REF:-}" in
  refs/heads/shoal/queue/*)
    branch=${REF#refs/heads/shoal/queue/}
    BASE=$(git -c http.extraheader="$auth" ls-remote origin "refs/heads/$branch" | cut -f1)
    [ -n "$BASE" ] || echo "could not look up the head of $branch: checking everything"
    ;;
esac
case "$BASE" in
  "" | *[!0]*) ;;
  *) BASE="" ;;
esac
[ -n "$BASE" ] || exit 0
# A Shoal workspace has the repository's whole history, which a fetch with
# --depth would cut for every workspace.
if [ "$(git rev-parse --is-shallow-repository)" = false ]; then
  git cat-file -e "$BASE^{commit}" 2>/dev/null ||
    git -c http.extraheader="$auth" fetch -q origin "$BASE" ||
    echo "could not fetch the base $BASE"
else
  git -c http.extraheader="$auth" fetch -q --depth 1 origin "$BASE" ||
    echo "could not fetch the base $BASE"
  for depth in 50 500; do
    git merge-base "$BASE" HEAD > /dev/null 2>&1 && break
    git -c http.extraheader="$auth" fetch -q --depth "$depth" origin "$SHA" "$BASE" ||
      break
  done
fi
if ! git merge-base "$BASE" HEAD > /dev/null 2>&1; then
  echo "no merge base with $BASE: checking everything"
elif [ "$GITHUB_EVENT_NAME" = push ] && ! git merge-base --is-ancestor "$BASE" HEAD; then
  echo "the push does not build on $BASE: checking everything"
else
  echo "base=$BASE" >> "$GITHUB_OUTPUT"
fi
