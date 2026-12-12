#!/usr/bin/env sh
# Run on the runner host, whose jobs take the image from its local store.
#
#   build.sh [<rust version>] [--push]
#
# The runner is an LXC without /dev/net/tun, so Podman's pasta cannot give RUN
# steps a network namespace.
set -eu

cd "$(dirname "$0")"
REGISTRY=git.henriknordvik.com/hn05/ci-shoal
DEFAULT_RUST=$(sed -n 's/^ARG RUST=//p' Containerfile)
RUST=${1:-$DEFAULT_RUST}
PUSH=${2:-}
IMAGE=$REGISTRY:$RUST

podman build --network host --build-arg "RUST=$RUST" -t "$IMAGE" -f Containerfile ../..

if [ "$PUSH" = "--push" ]; then
  podman push "$IMAGE"
fi

echo
echo "built $IMAGE"

ESCAPED_REGISTRY=$(printf '%s' "$REGISTRY" | sed 's/[./]/\\&/g')
STALE=''
for wf in ../workflows/*.yml; do
  tag=$(sed -n "s/.*image: *$ESCAPED_REGISTRY:\([0-9.]*\).*/\1/p" "$wf" | head -1)
  [ -n "$tag" ] || continue
  [ "$tag" = "$RUST" ] || STALE="${STALE:+$STALE, }$(basename "$wf") ($tag)"
done
if [ -n "$STALE" ]; then
  echo "still asking for an older tag: $STALE; bump each to $RUST (and ARG RUST in the Containerfile and workspace.package.rust-version in Cargo.toml) in a PR, fixing any new clippy lints there."
else
  echo "every workflow using this image already asks for this tag; the next run picks the image up."
fi
echo "Old versions stay in the store until removed: podman rmi $REGISTRY:<old>"
