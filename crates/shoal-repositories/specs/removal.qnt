// A repository's removal, as its operation records it and its decisions in
// `removal/decide.rs` carry it on, across daemon crashes, retries and a
// checkout that something replaces meanwhile. docs/design/repositories.md
// describes the removal.
module removal {
  // ---- What is on disk

  // The checkout: the repository's own, which carries the identity the
  // removal recorded, partly deleted, gone, or another directory put there.
  type Checkout = Original | PartlyDeleted | Gone | Replacement

  // ---- What the store records

  type Recorded = NoRemoval | RemovingSpaces | DeletingFiles

  type State = {
    checkout: Checkout,
    registered: bool,
    // The repository's spaces, at most two.
    spaces: int,
    recorded: Recorded,
    // A removal runs: started by `repo rm`, by cleanup for a contribution,
    // or by the daemon resuming one when it starts. A crash forgets it.
    running: bool,
    // Whether the removal deleted a directory it did not record.
    deletedReplacement: bool,
  }

  var st: State

  action init = st' = {
    checkout: Original,
    registered: true,
    spaces: 0,
    recorded: NoRemoval,
    running: false,
    deletedReplacement: false,
  }

  // `verify_directory`: the checkout still carries its recorded identity,
  // or is gone when `allowMissing`.
  pure def verified(c: Checkout, allowMissing: bool): bool =
    c == Original or c == PartlyDeleted or (allowMissing and c == Gone)

  // ---- New work, which a recorded removal refuses

  val mayCreateSpace = st.registered and st.recorded == NoRemoval

  action spaceCreated = all {
    mayCreateSpace,
    st.spaces < 2,
    st' = { ...st, spaces: st.spaces + 1 },
  }

  // ---- The removal's steps

  // `repo rm`, or the daemon resuming a recorded removal when it starts.
  action removalStarts = all {
    st.registered,
    not(st.running),
    st' = { ...st, running: true },
  }

  // `record_removal`, the `Checked` event: the removal is recorded before
  // any space goes, or recorded again by a retry.
  action checked = all {
    st.running,
    st.recorded == NoRemoval or st.recorded == RemovingSpaces,
    verified(st.checkout, false),
    st' = { ...st, recorded: RemovingSpaces },
  }

  action spaceRemoved = all {
    st.running,
    st.recorded == RemovingSpaces,
    st.spaces > 0,
    st' = { ...st, spaces: st.spaces - 1 },
  }

  // `record_files_deleting`, the `SpacesRemoved` event.
  action spacesRemoved = all {
    st.running,
    st.recorded == RemovingSpaces,
    st.spaces == 0,
    verified(st.checkout, false),
    st' = { ...st, recorded: DeletingFiles },
  }

  // `delete_files` deletes part or all of the checkout once it verified
  // the recorded identity.
  val mayDeleteFiles =
    st.recorded == DeletingFiles and st.spaces == 0 and verified(st.checkout, true)

  // A deletion that stops partway, as a crash or a failed file leaves it.
  action filesPartlyDeleted = all {
    st.running,
    mayDeleteFiles,
    st.checkout != Gone,
    st' = { ...st,
      checkout: PartlyDeleted,
      deletedReplacement: st.deletedReplacement or st.checkout == Replacement,
    },
  }

  action filesDeleted = all {
    st.running,
    mayDeleteFiles,
    st.checkout != Gone,
    st' = { ...st,
      checkout: Gone,
      deletedReplacement: st.deletedReplacement or st.checkout == Replacement,
    },
  }

  // `unregister`: the registration goes, and its operation with it.
  action unregistered = all {
    st.running,
    st.recorded == DeletingFiles,
    st.checkout == Gone,
    st.spaces == 0,
    st' = { ...st, registered: false, recorded: NoRemoval, running: false },
  }

  // A check refuses, or a step fails, and the removal stops for a retry.
  action removalFails = all {
    st.running,
    st' = { ...st, running: false },
  }

  // ---- What happens around it

  action daemonCrashes = all {
    st.running,
    st' = { ...st, running: false },
  }

  // Someone puts another directory where the checkout was.
  action checkoutReplaced = all {
    st.checkout != Replacement,
    st' = { ...st, checkout: Replacement },
  }

  action step = any {
    spaceCreated,
    removalStarts,
    checked,
    spaceRemoved,
    spacesRemoved,
    filesPartlyDeleted,
    filesDeleted,
    unregistered,
    removalFails,
    daemonCrashes,
    checkoutReplaced,
  }

  // ---- Invariants

  // The checkout's files go only once its spaces have.
  val filesGoAfterTheSpaces = st.recorded == DeletingFiles implies st.spaces == 0

  // The removal deletes only the directory it recorded.
  val neverDeletesAReplacement = not(st.deletedReplacement)

  // Deleting begins only once the removal records it, so a retry or a
  // restart finds it deleting files.
  val deletionIsRecorded =
    (st.checkout == PartlyDeleted or (st.checkout == Gone and st.registered))
      implies st.recorded == DeletingFiles

  // An unregistered repository keeps no spaces and no removal.
  val goneKeepsNothing =
    not(st.registered) implies st.spaces == 0 and st.recorded == NoRemoval

  val invariants = and {
    filesGoAfterTheSpaces,
    neverDeletesAReplacement,
    deletionIsRecorded,
    goneKeepsNothing,
  }

  // ---- Scenarios

  // A removal a crash cut off while deleting files finishes once the
  // daemon starts again.
  run aRemovalFinishesAfterACrashTest =
    init
      .then(spaceCreated)
      .then(removalStarts)
      .then(checked)
      .then(spaceRemoved)
      .then(spacesRemoved)
      .then(filesPartlyDeleted)
      .then(daemonCrashes)
      .expect(st.recorded == DeletingFiles)
      .then(removalStarts)
      .then(filesDeleted)
      .then(unregistered)
      .expect(not(st.registered) and invariants)

  // A recorded removal refuses new spaces, whoever asks.
  run aRecordedRemovalRefusesNewSpacesTest =
    init
      .then(removalStarts)
      .then(checked)
      .then(daemonCrashes)
      .expect(not(mayCreateSpace) and st.spaces == 0)

  // A checkout replaced meanwhile stays, and the removal with it.
  run aReplacedCheckoutStaysTest =
    init
      .then(removalStarts)
      .then(checked)
      .then(spacesRemoved)
      .then(checkoutReplaced)
      .expect(not(mayDeleteFiles) and st.recorded == DeletingFiles)
}
