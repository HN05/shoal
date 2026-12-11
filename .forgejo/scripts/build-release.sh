#!/usr/bin/env bash
# Build one release target on its own platform: a macOS target with Apple's
# toolchain on the Mac, and a Linux target, static musl, with Zig on Linux.
# Run from the source checkout, after taking a target directory slot.
set -euo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
targets_file="$script_dir/release-targets.txt"
# Columns: Rust target, release asset platform, Homebrew OS and architecture selectors.

target=${1:?expected a Rust release target}
target_os=''
while read -r known_target _platform known_os _arch; do
  if [ "$known_target" = "$target" ]; then
    target_os=$known_os
    break
  fi
done < "$targets_file"

case "$target_os:$(uname -s)" in
  :*)
    echo "Unknown release target: $target" >&2
    exit 1
    ;;
  macos:Darwin)
    # sign-macos.sh adds a code signature load command where the linker wrote
    # none, as on x86_64, which needs room before __text. With --target,
    # RUSTFLAGS reaches only the target's artifacts; cargo would ignore a
    # target-specific variable whenever the caller sets RUSTFLAGS.
    export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-Wl,-headerpad_max_install_names"
    build=build
    ;;
  linux:Linux)
    build=zigbuild
    ;;
  *)
    echo "Build $target on $target_os, not on $(uname -s)" >&2
    exit 1
    ;;
esac

cargo clean --workspace --release --target "$target"
cargo "$build" --locked --release --target "$target"

# rustc only warns when it cannot strip, so check the binaries themselves: a
# stripped one keeps a few hundred symbols, an unstripped one hundreds of
# thousands.
for name in shoal quay; do
  binary="${CARGO_TARGET_DIR:-target}/$target/release/$name"
  symbols=$(nm "$binary" | wc -l)
  if [ "$symbols" -gt 10000 ]; then
    echo "Expected a stripped $binary, found $((symbols)) symbols" >&2
    exit 1
  fi
done
