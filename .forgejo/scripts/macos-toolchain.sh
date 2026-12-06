# Source from the source checkout at the top of a macOS job's step, before
# lock-target-dir.sh. It installs what the job builds with in $MACOS_CI_DIR,
# a directory on the Mac of its own, and puts it on PATH: the Rust toolchain at
# the workspace's rust-version with both macOS targets, cargo-nextest and
# rcodesign. The Mac's own Rust, if any, stays as it is. Apple's toolchain
# comes with the Mac's Xcode.
MACOS_CI_DIR=$HOME/ci/shoal
export MACOS_CI_DIR RUSTUP_HOME=$MACOS_CI_DIR/rustup CARGO_HOME=$MACOS_CI_DIR/cargo
export PATH="$MACOS_CI_DIR/tools/bin:$CARGO_HOME/bin:$PATH"
mkdir -p "$MACOS_CI_DIR"

# Jobs install one at a time; flock(1) is missing on macOS, as in
# lock-target-dir.sh.
exec 8>"$MACOS_CI_DIR/.install.lock"
python3 -c 'import fcntl; fcntl.flock(8, fcntl.LOCK_EX)'

if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
  case "$(uname -m)" in
    arm64) macos_ci_host=aarch64-apple-darwin ;;
    *) macos_ci_host=x86_64-apple-darwin ;;
  esac
  macos_ci_url="https://static.rust-lang.org/rustup/dist/$macos_ci_host/rustup-init"
  curl -fsSL "$macos_ci_url" -o "$MACOS_CI_DIR/rustup-init"
  echo "$(curl -fsSL "$macos_ci_url.sha256" | cut -d ' ' -f 1)  $MACOS_CI_DIR/rustup-init" \
    | shasum -a 256 -c -
  chmod +x "$MACOS_CI_DIR/rustup-init"
  "$MACOS_CI_DIR/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  rm "$MACOS_CI_DIR/rustup-init"
fi
RUSTUP_TOOLCHAIN=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)
export RUSTUP_TOOLCHAIN
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal \
  --target aarch64-apple-darwin --target x86_64-apple-darwin
# rustc strips release binaries with the toolchain's rust-objcopy, which looks
# for libLLVM.dylib only in lib/rustlib/<host>/lib, while the toolchain
# installs it in lib. DYLD_FALLBACK_LIBRARY_PATH cannot point there instead:
# macOS drops DYLD_* variables when it starts a protected binary, such as the
# /usr/bin/env that build-release.sh starts through.
macos_ci_rustlib="$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)"
ln -sfn ../../../libLLVM.dylib "$macos_ci_rustlib/lib/libLLVM.dylib"

# cargo-nextest at the CI image's version (.forgejo/ci-image/Containerfile),
# and rcodesign pinned because sign-macos.sh parses its output. They build
# apart from the job's target directory and flags.
env -u CARGO_TARGET_DIR -u RUSTFLAGS cargo install --locked --root "$MACOS_CI_DIR/tools" \
  cargo-nextest --version 0.9.151
env -u CARGO_TARGET_DIR -u RUSTFLAGS cargo install --locked --root "$MACOS_CI_DIR/tools" \
  apple-codesign --version 0.29.0
exec 8>&-

rustc --version
cargo nextest --version
rcodesign --version
