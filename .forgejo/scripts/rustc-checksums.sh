#!/bin/sh
# Cargo's RUSTC_WRAPPER in a /ci-target slot (lock-target-dir.sh). Content
# fingerprints make Cargo pass rustc the unstable `-Z checksum-hash-algorithm`.
# Only that compilation may take it: RUSTC_BOOTSTRAP names its crate alone,
# and `-Zallow-features=` refuses every `#![feature]`, so the code builds as
# on stable. Every other rustc run, such as a build script's probe for nightly
# features, runs as plain stable.
case " $* " in
  *" checksum-hash-algorithm="* | *" -Zchecksum-hash-algorithm="*)
    crate=
    previous=
    for argument in "$@"; do
      [ "$previous" = --crate-name ] && crate=$argument
      previous=$argument
    done
    RUSTC_BOOTSTRAP=${crate:?rustc was given no --crate-name} exec "$@" -Zallow-features=
    ;;
esac
exec "$@"
