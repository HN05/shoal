# Source at the top of a step that runs cargo: points CARGO_TARGET_DIR at the
# first free numbered slot under it and holds that slot until the step's shell
# exits. Forgejo ignores job-level `concurrency`, so this flock is what keeps
# concurrent jobs' cargo runs apart. A busy slot moves on to the next instead of
# waiting, because a waiting job would occupy a runner slot (#203); the slot
# count therefore never exceeds the jobs the runner runs at once. Lock files
# live inside the shared directory, so they are the same inodes in every job
# container, whichever repository it builds. The macOS jobs keep their slots
# in a directory on the Mac.
: "${CARGO_TARGET_DIR:?}"
# macOS has no flock(1). Python locks the shell's descriptor there instead: the
# lock belongs to the open file, which the shell's fd 9 keeps after Python exits.
lock_target_try() {
  if command -v flock >/dev/null 2>&1; then
    flock -n 9
  else
    python3 -c 'import fcntl; fcntl.flock(9, fcntl.LOCK_EX | fcntl.LOCK_NB)' 2>/dev/null
  fi
}
lock_target_base=$CARGO_TARGET_DIR
lock_target_slot=0
while :; do
  CARGO_TARGET_DIR=$lock_target_base/slot-$lock_target_slot
  mkdir -p "$CARGO_TARGET_DIR"
  exec 9>"$CARGO_TARGET_DIR/.lock"
  if lock_target_try; then
    break
  fi
  lock_target_slot=$((lock_target_slot + 1))
done
export CARGO_TARGET_DIR
echo "building in $CARGO_TARGET_DIR"

# Cargo decides freshness by the files' contents, not their mtimes, so a slot
# keeps every unit a change leaves alone, whichever branch built it last. Every
# job that builds in a slot sets this here: a unit fingerprinted by mtime last
# rebuilds under content fingerprints, and the other way round. The setting is
# unstable, so cargo runs as nightly; rustc does not (rustc-checksums.sh).
export __CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS=nightly
export CARGO_UNSTABLE_CHECKSUM_FRESHNESS=true
export CARGO_BUILD_FINGERPRINT=content
export RUSTC_WRAPPER="$PWD/.forgejo/scripts/rustc-checksums.sh"
# Cargo ignores the fingerprint setting, with only a warning, when it runs as
# stable; it would then take another branch's newer build as fresh.
if ! cargo -Zchecksum-freshness metadata --no-deps --format-version 1 >/dev/null; then
  echo "cargo refuses -Zchecksum-freshness, so a slot's builds cannot be trusted" >&2
  exit 1
fi
