# Source at the top of a step that runs cargo: points CARGO_TARGET_DIR at the
# first free slot under it, held until the step's shell exits, since Forgejo
# ignores job-level `concurrency`. A busy slot moves on to the next instead of
# waiting, because a waiting job would occupy a runner slot (#203).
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

# docs/ci.md#target-directory-slots says why slots fingerprint by content.
export __CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS=nightly
export CARGO_UNSTABLE_CHECKSUM_FRESHNESS=true
export CARGO_BUILD_FINGERPRINT=content
export RUSTC_WRAPPER="$PWD/.forgejo/scripts/rustc-checksums.sh"
if ! cargo -Zchecksum-freshness metadata --no-deps --format-version 1 >/dev/null; then
  echo "cargo refuses -Zchecksum-freshness, so a slot's builds cannot be trusted" >&2
  exit 1
fi
