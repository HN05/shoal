#!/usr/bin/env bash
# Run from the source checkout, after acquiring a /ci-target slot.
set -euo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
targets_file="$script_dir/release-targets.txt"
# Columns: Rust target, release asset platform, Homebrew OS and architecture selectors.

target=${1:?expected a Rust release target}
platform=''
while read -r known_target known_platform _selectors; do
  if [ "$known_target" = "$target" ]; then
    platform=$known_platform
    break
  fi
done < "$targets_file"
if [ -z "$platform" ]; then
  echo "Unknown release target: $target" >&2
  exit 1
fi

export CI_ZIG_BINARY=$(command -v zig)
export CARGO_ZIGBUILD_ZIG_PATH="$script_dir/zig-wrapper.py"

case "$target:$(uname -s)" in
  *-apple-darwin:Linux)
    # Expose Zig's bundled macOS headers and libSystem stub in SDK layout so
    # rustc can locate it without xcrun. Zig bundles no Apple frameworks, so
    # the SDK takes stubs that export only the symbols Shoal's dependencies
    # reference. A link that reports an undefined Security or CoreFoundation
    # symbol needs it added to the framework's .tbd.
    # `zig env` prints ZON, one field per line.
    zig_lib=$("$CI_ZIG_BINARY" env | sed -n 's/^ *\.lib_dir = "\(.*\)",$/\1/p')
    zig_lib=$(cd "${zig_lib:?zig env printed no lib_dir}" && pwd -P)
    sdk="${CARGO_TARGET_DIR:?}/zig-macos-sdk"
    mkdir -p "$sdk/usr"
    ln -sfn "$zig_lib/libc/include/any-darwin-any" "$sdk/usr/include"
    ln -sfn "$zig_lib/libc/darwin" "$sdk/usr/lib"
    ln -sfn "$zig_lib/libc/darwin/SDKSettings.json" "$sdk/SDKSettings.json"
    for framework in CoreFoundation Security; do
      mkdir -p "$sdk/System/Library/Frameworks/$framework.framework"
      ln -sfn "$script_dir/$framework.tbd" "$sdk/System/Library/Frameworks/$framework.framework/$framework.tbd"
    done
    export SDKROOT="$(cd "$sdk" && pwd)"
    ;;
esac
case "$target" in
  *-apple-darwin)
    # sign-macos.sh adds a code signature load command where the linker wrote
    # none, as on x86_64. Zig ends the load commands only as far before __text
    # as its alignment happens to leave, which can be too little room. With
    # --target, RUSTFLAGS reaches only the target's artifacts; cargo would
    # ignore a target-specific variable whenever the caller sets RUSTFLAGS.
    export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-Wl,-headerpad_max_install_names"
    ;;
esac

cargo clean --workspace --release --target "$target"
cargo zigbuild --locked --release --target "$target"
