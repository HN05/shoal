// A repository's removal, as its operation records it and its decisions in
// `removal/decide.rs` carry it on, across daemon crashes, retries, work that
// appears in the checkout and a checkout that something replaces meanwhile. docs/design/repositories.md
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
    // The recorded removal is cleanup's, which no one asked for.
    unattended: bool,
    // The checkout holds work its remotes lack.
    work: bool,
    // This run of cleanup's removal found no work in the checkout.
    checkedForWork: bool,
    // Whether the removal deleted a directory it did not record.
    deletedReplacement: bool,
    // Whether cleanup's removal began deleting files without checking for
    // work in this run.
    deletedUnchecked: bool,
  }

  var st: State

  action init = st' = {
    checkout: Original,
    registered: true,
    spaces: 0,
    recorded: NoRemoval,
    running: false,
    unattended: false,
    work: false,
    checkedForWork: false,
    deletedReplacement: false,
    deletedUnchecked: false,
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
    st' = { ...st, running: true, checkedForWork: false },
  }

  // `record_removal`, the `Checked` event: the removal someone asked for is
  // recorded before any space goes, or recorded again by a retry.
  action checked = all {
    st.running,
    st.recorded == NoRemoval or st.recorded == RemovingSpaces,
    verified(st.checkout, false),
    st' = { ...st, recorded: RemovingSpaces, unattended: false },
  }

  // `contribution_removal_due`: cleanup's removal of a contribution, or a
  // resume of one that deletes nothing yet, finds no work and goes on.
  action cleanupChecks = all {
    st.running,
    st.recorded == NoRemoval or (st.recorded == RemovingSpaces and st.unattended),
    st.spaces == 0,
    not(st.work),
    verified(st.checkout, false),
    st' = { ...st, recorded: RemovingSpaces, unattended: true, checkedForWork: true },
  }

  // It finds work instead: the `Withdrawn` event forgets the removal.
  action cleanupWithdraws = all {
    st.running,
    st.recorded == RemovingSpaces and st.unattended,
    st.work,
    st' = { ...st, recorded: NoRemoval, unattended: false, running: false },
  }

  action spaceRemoved = all {
    st.running,
    st.recorded == RemovingSpaces,
    st.spaces > 0,
    st' = { ...st, spaces: st.spaces - 1 },
  }

  // `record_files_deleting`, the `SpacesRemoved` event. Cleanup's removal
  // gets here only after this run checked for work.
  action spacesRemoved = all {
    st.running,
    st.recorded == RemovingSpaces,
    st.spaces == 0,
    verified(st.checkout, false),
    not(st.unattended) or st.checkedForWork,
    st' = { ...st,
      recorded: DeletingFiles,
      deletedUnchecked: st.deletedUnchecked or (st.unattended and not(st.checkedForWork)),
    },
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
    st' = { ...st, registered: false, recorded: NoRemoval, unattended: false, running: false },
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

  // Someone edits the checkout, leaving work its remotes lack.
  action workAppears = all {
    st.checkout == Original,
    st' = { ...st, work: true },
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
    cleanupChecks,
    cleanupWithdraws,
    spaceRemoved,
    spacesRemoved,
    filesPartlyDeleted,
    filesDeleted,
    unregistered,
    removalFails,
    daemonCrashes,
    workAppears,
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

  // Cleanup's removal deletes files only after the run that does so found
  // no work, however long the daemon was down before it.
  val cleanupChecksEachRun = not(st.deletedUnchecked)

  // An unregistered repository keeps no spaces and no removal.
  val goneKeepsNothing =
    not(st.registered) implies st.spaces == 0 and st.recorded == NoRemoval

  val invariants = and {
    filesGoAfterTheSpaces,
    neverDeletesAReplacement,
    deletionIsRecorded,
    cleanupChecksEachRun,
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

  // Work added while the daemon was down withdraws cleanup's removal, and
  // the repository takes new work again.
  run workAddedMeanwhileWithdrawsCleanupsRemovalTest =
    init
      .then(removalStarts)
      .then(cleanupChecks)
      .then(daemonCrashes)
      .then(workAppears)
      .then(removalStarts)
      .then(cleanupWithdraws)
      .expect(st.recorded == NoRemoval and st.registered and st.checkout == Original
        and mayCreateSpace and invariants)

  // A checkout replaced meanwhile stays, and the removal with it.
  run aReplacedCheckoutStaysTest =
    init
      .then(removalStarts)
      .then(checked)
      .then(spacesRemoved)
      .then(checkoutReplaced)
      .expect(not(mayDeleteFiles) and st.recorded == DeletingFiles)
}
