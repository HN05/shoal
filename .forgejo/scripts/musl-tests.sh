#!/usr/bin/env bash
# Runs ci.yml's musl-tests job, which `shoal run musl-tests` runs in full to
# attest the check: the musl tests of the ownership module and the
# allocators that the change needs, holding a target directory slot.
#
# Usage: musl-tests.sh [--push] [--base COMMIT]
#
# The change is the commits since HEAD's merge base with COMMIT, origin/main
# by default. An empty COMMIT checks everything. --push chooses the tests for
# a push to main rather than a PR.
set -euo pipefail
base=origin/main
mode=--pull-request
while [ $# -gt 0 ]; do
  case "$1" in
    --push) mode= ;;
    --base) base=${2?--base takes a commit}; shift ;;
    *) echo "usage: $0 [--push] [--base COMMIT]" >&2; exit 2 ;;
  esac
  shift
done
if [ "$(uname -s)" != Linux ]; then
  # Exiting 0 would attest tests that never ran.
  echo "only Linux runs the musl tests: the PR's run checks them in full" >&2
  exit 1
fi
cd "$(dirname "$0")/../.."
# As in the other jobs that build in target directory slots (docs/ci.md#target-directory-slots).
export RUSTFLAGS='-D warnings' CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
. .forgejo/scripts/ci-toolchain.sh
steps=$(python3 scripts/crates_checks.py --musl-tests $mode ${base:+"$base"})
if [ -z "$steps" ]; then
  echo "the change reaches no musl test: skipping the tests"
  exit 0
fi
printf 'steps:\n%s\n' "$steps"
CARGO_TARGET_DIR=${CI_TARGET_DIR:?.shoal.toml sets it in [env]}
. .forgejo/scripts/lock-target-dir.sh
while read -r step package <&3; do
  case "$step" in
    ownership) cargo-zigbuild test --locked --target "$CI_MUSL_TARGET" -p shoal-daemon-base --lib ownership ;;
    allocator) cargo-zigbuild test --locked --target "$CI_MUSL_TARGET" -p "$package" --bin "$package" -- --test-threads=1 ;;
    *) echo "unknown step: $step" >&2; exit 1 ;;
  esac
done 3<<< "$steps"
