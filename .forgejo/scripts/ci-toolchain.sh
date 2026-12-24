# Source from the source checkout at the top of a job's step, before
# lock-target-dir.sh, on macOS or Linux. It installs what the job builds with
# in ~/ci/shoal, apart from the machine's own Rust, and exports
# CI_MUSL_TARGET, the host architecture's musl target. With `quint` as its
# argument, it also installs Quint for the specs' traces.
CI_DIR=$HOME/ci/shoal
export CI_DIR RUSTUP_HOME=$CI_DIR/rustup CARGO_HOME=$CI_DIR/cargo
export PATH="$CI_DIR/tools/bin:$CARGO_HOME/bin:$PATH"
mkdir -p "$CI_DIR/tools"

case "$(uname -m)" in
  arm64 | aarch64) ci_arch=aarch64 ;;
  x86_64) ci_arch=x86_64 ;;
  *) echo "no CI toolchain for $(uname -m)" >&2; return 1 ;;
esac
case "$(uname -s)" in
  Darwin) ci_os=macos ci_host=$ci_arch-apple-darwin ;;
  Linux) ci_os=linux ci_host=$ci_arch-unknown-linux-gnu ;;
  *) echo "no CI toolchain for $(uname -s)" >&2; return 1 ;;
esac
export CI_MUSL_TARGET=$ci_arch-unknown-linux-musl

# Reads `<sha256>  <file>` lines on stdin.
ci_verify() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -c -
  else
    shasum -a 256 -c -
  fi
}

ci_containerfile_arg() {
  sed -n "s/^ARG $1=//p" .forgejo/ci-image/Containerfile
}

ci_install_rust() {
  if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
    ci_url="https://static.rust-lang.org/rustup/dist/$ci_host/rustup-init"
    curl -fsSL "$ci_url" -o "$CI_DIR/rustup-init"
    echo "$(curl -fsSL "$ci_url.sha256" | cut -d ' ' -f 1)  $CI_DIR/rustup-init" | ci_verify
    chmod +x "$CI_DIR/rustup-init"
    "$CI_DIR/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
    rm "$CI_DIR/rustup-init"
  fi
  RUSTUP_TOOLCHAIN=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)
  export RUSTUP_TOOLCHAIN
  # Every Linux release target, since a Mac builds them too, and the host's
  # own release targets.
  rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal \
    --component clippy --component rustfmt --target wasm32-unknown-unknown \
    $(awk -v os="$ci_os" '$3 == "linux" || $3 == os { print "--target", $1 }' \
      .forgejo/scripts/release-targets.txt)
  if [ "$ci_os" = macos ]; then
    # rustc strips release binaries with the toolchain's rust-objcopy, which
    # looks for libLLVM.dylib only in lib/rustlib/<host>/lib, while the
    # toolchain installs it in lib. DYLD_FALLBACK_LIBRARY_PATH cannot point
    # there instead: macOS drops DYLD_* variables when it starts a protected
    # binary, such as the /usr/bin/env that build-release.sh starts through.
    ci_rustlib="$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)"
    ln -sfn ../../../libLLVM.dylib "$ci_rustlib/lib/libLLVM.dylib"
  fi
}

ci_cargo_install() {
  env -u CARGO_TARGET_DIR -u RUSTFLAGS cargo install --locked --root "$CI_DIR/tools" "$@"
}

# Zig's index publishes each archive's checksum.
ci_install_zig() {
  ci_zig_version=0.17.1
  ci_zig=$CI_DIR/tools/zig-$ci_zig_version
  if [ ! -x "$ci_zig/zig" ]; then
    ci_archive=$(curl -fsSL https://ziglang.org/download/index.json | python3 -c '
import json, sys
archive = json.load(sys.stdin)[sys.argv[1]][sys.argv[2]]
print(archive["tarball"], archive["shasum"])' "$ci_zig_version" "$ci_arch-$ci_os")
    ci_tmp=$(mktemp -d "$CI_DIR/zig.XXXXXX")
    curl -fsSL "${ci_archive% *}" -o "$ci_tmp/zig.tar.xz"
    echo "${ci_archive#* }  $ci_tmp/zig.tar.xz" | ci_verify
    mkdir "$ci_tmp/zig"
    tar -xJf "$ci_tmp/zig.tar.xz" -C "$ci_tmp/zig" --strip-components=1
    mv "$ci_tmp/zig" "$ci_zig"
    rm -rf "$ci_tmp"
  fi
  export PATH="$ci_zig:$PATH"
  ci_cargo_install cargo-zigbuild --version 0.24.1
}

# The Containerfile pins Bun, Quint and Quint's evaluator for the spec job,
# so the specs' traces come from the same Quint wherever they run.
ci_install_quint() {
  ci_bun_version=$(ci_containerfile_arg BUN)
  ci_quint_version=$(ci_containerfile_arg QUINT)
  ci_evaluator_version=$(ci_containerfile_arg QUINT_EVALUATOR)
  ci_bun=$CI_DIR/tools/bun-$ci_bun_version
  if [ ! -x "$ci_bun/bun" ]; then
    case "$ci_os-$ci_arch" in
      macos-aarch64) ci_bun_name=bun-darwin-aarch64 ;;
      macos-x86_64) ci_bun_name=bun-darwin-x64 ;;
      linux-aarch64) ci_bun_name=bun-linux-aarch64 ;;
      linux-x86_64) ci_bun_name=bun-linux-x64 ;;
    esac
    ci_base="https://github.com/oven-sh/bun/releases/download/bun-v$ci_bun_version"
    ci_tmp=$(mktemp -d "$CI_DIR/bun.XXXXXX")
    curl -fsSL "$ci_base/$ci_bun_name.zip" -o "$ci_tmp/$ci_bun_name.zip"
    curl -fsSL "$ci_base/SHASUMS256.txt" | grep " $ci_bun_name.zip\$" \
      | (cd "$ci_tmp" && ci_verify)
    python3 -m zipfile -e "$ci_tmp/$ci_bun_name.zip" "$ci_tmp"
    mkdir "$ci_tmp/bun"
    install -m 755 "$ci_tmp/$ci_bun_name/bun" "$ci_tmp/bun/bun"
    mv "$ci_tmp/bun" "$ci_bun"
    rm -rf "$ci_tmp"
  fi
  ci_quint=$CI_DIR/tools/quint-$ci_quint_version
  ci_quint_cli=$ci_quint/install/global/node_modules/@informalsystems/quint/dist/src/cli.js
  if [ ! -f "$ci_quint_cli" ]; then
    BUN_INSTALL=$ci_quint "$ci_bun/bun" add -g "@informalsystems/quint@$ci_quint_version"
  fi
  # Quint fetches its evaluator from GitHub's API on first use, which
  # rate-limits a runner.
  ci_evaluator=$CI_DIR/tools/quint-home/rust-evaluator-$ci_evaluator_version
  if [ ! -d "$ci_evaluator" ]; then
    case "$ci_os" in
      macos) ci_evaluator_name=quint_evaluator-$ci_arch-apple-darwin.tar.gz ;;
      linux) ci_evaluator_name=quint_evaluator-$ci_arch-unknown-linux-gnu.tar.gz ;;
    esac
    ci_tmp=$(mktemp -d "$CI_DIR/evaluator.XXXXXX")
    curl -fsSL "https://github.com/quint-co/quint/releases/download/evaluator%2F$ci_evaluator_version/$ci_evaluator_name" \
      -o "$ci_tmp/$ci_evaluator_name"
    grep " $ci_evaluator_name\$" .forgejo/ci-image/quint-evaluator.sha256 | (cd "$ci_tmp" && ci_verify)
    mkdir "$ci_tmp/evaluator"
    tar -xzf "$ci_tmp/$ci_evaluator_name" -C "$ci_tmp/evaluator"
    mkdir -p "${ci_evaluator%/*}"
    mv "$ci_tmp/evaluator" "$ci_evaluator"
    rm -rf "$ci_tmp"
  fi
  # Quint's CLI names Node in its shebang; the wrapper runs it under Bun.
  # Bun's own bin/quint links to the CLI, which writing through it would
  # overwrite. scripts/quint_traces.py runs it with a QUINT_HOME of its own.
  mkdir -p "$ci_quint/launcher"
  printf '#!/bin/sh\nexec %s %s "$@"\n' \
    "'$ci_bun/bun'" "'$ci_quint_cli'" > "$ci_quint/launcher/quint"
  chmod +x "$ci_quint/launcher/quint"
  export QUINT_HOME="${ci_evaluator%/*}" PATH="$ci_quint/launcher:$PATH"
}

# macOS has no flock(1).
exec 8>"$CI_DIR/.install.lock"
python3 -c 'import fcntl; fcntl.flock(8, fcntl.LOCK_EX)'
ci_install_rust
ci_install_zig
if [ "$ci_os" = macos ]; then
  # rcodesign at the version whose output sign-macos.sh parses.
  ci_cargo_install apple-codesign --version 0.29.0
fi
if [ "${1-}" = quint ]; then
  ci_install_quint
fi
exec 8>&-

rustc --version
zig version
cargo-zigbuild --version
if [ "$ci_os" = macos ]; then
  rcodesign --version
fi
if [ "${1-}" = quint ]; then
  quint --version
fi
