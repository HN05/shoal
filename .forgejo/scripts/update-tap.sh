#!/bin/sh
# Usage: update-tap.sh TAP_REPOSITORY forgejo|github
# Run beside the release's checkout in source/, with RELEASE_TAG, TAP_TOKEN,
# FORGEJO_SERVER and REPOSITORY set.
set -eu

tap=$1
source_kind=$2

test -n "$TAP_TOKEN" || { echo 'Configure HOMEBREW_TAP_TOKEN in Shoal Actions secrets'; exit 1; }
# Keep credentials out of remote URLs, Git config files, and arguments.
export GIT_CONFIG_COUNT=1
export GIT_CONFIG_KEY_0="http.${FORGEJO_SERVER%/}/.extraheader"
export GIT_CONFIG_VALUE_0="Authorization: basic $(printf 'x-access-token:%s' "$TAP_TOKEN" | base64 | tr -d '\n')"
export GIT_TERMINAL_PROMPT=0
unset TAP_TOKEN
git clone --branch main "${FORGEJO_SERVER%/}/${REPOSITORY%/*}/$tap.git" "$tap"
git -C "$tap" config user.name 'Shoal release bot'
git -C "$tap" config user.email 'shoal-release@users.noreply.github.com'
source_url="${FORGEJO_SERVER%/}/$REPOSITORY.git"
if [ "$source_kind" = github ]; then
  source_url="https://github.com/$REPOSITORY.git"
fi
# Recompute after a rejected push so simultaneous project releases
# preserve one another's changes. Never force-push the shared tap.
for attempt in 1 2 3; do
  python3 source/scripts/update-homebrew.py "$RELEASE_TAG" "$tap" --source-url "$source_url"
  if git -C "$tap" diff --quiet -- Formula/shoal.rb; then
    exit 0
  fi
  git -C "$tap" add Formula/shoal.rb
  git -C "$tap" commit -m "Update Shoal to $RELEASE_TAG"
  if git -C "$tap" push origin HEAD:main; then
    exit 0
  fi
  if [ "$attempt" = 3 ]; then
    exit 1
  fi
  git -C "$tap" fetch origin main
  # This is the disposable CI clone, containing only our failed commit.
  git -C "$tap" reset --hard origin/main
done
