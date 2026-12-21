// Models `removal/decide.rs`.
module removal {
  type Checkout = Original | PartlyDeleted | Gone | Replacement

  type Recorded = NoRemoval | RemovingSpaces | DeletingFiles

  type State = {
    checkout: Checkout,
    registered: bool,
    spaces: int,
    recorded: Recorded,
    running: bool,
    unattended: bool,
    work: bool,
    checkedForWork: bool,
    deletedReplacement: bool,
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

  // Models `verify_directory`.
  pure def verified(c: Checkout, allowMissing: bool): bool =
    c == Original or c == PartlyDeleted or (allowMissing and c == Gone)

  val mayCreateSpace = st.registered and st.recorded == NoRemoval

  action spaceCreated = all {
    mayCreateSpace,
    st.spaces < 2,
    st' = { ...st, spaces: st.spaces + 1 },
  }

  action removalStarts = all {
    st.registered,
    not(st.running),
    st' = { ...st, running: true, checkedForWork: false },
  }

  // Models `record_removal`, the `Checked` event.
  action checked = all {
    st.running,
    st.recorded == NoRemoval or st.recorded == RemovingSpaces,
    verified(st.checkout, false),
    st' = { ...st, recorded: RemovingSpaces, unattended: false },
  }

  // Models `contribution_removal_due`.
  action cleanupChecks = all {
    st.running,
    st.recorded == NoRemoval or (st.recorded == RemovingSpaces and st.unattended),
    st.spaces == 0,
    not(st.work),
    verified(st.checkout, false),
    st' = { ...st, recorded: RemovingSpaces, unattended: true, checkedForWork: true },
  }

  // Models the `Withdrawn` event.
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

  // Models `record_files_deleting`, the `SpacesRemoved` event.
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

  // Models `delete_files`.
  val mayDeleteFiles =
    st.recorded == DeletingFiles and st.spaces == 0 and verified(st.checkout, true)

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

  // Models `unregister`.
  action unregistered = all {
    st.running,
    st.recorded == DeletingFiles,
    st.checkout == Gone,
    st.spaces == 0,
    st' = { ...st, registered: false, recorded: NoRemoval, unattended: false, running: false },
  }

  action removalFails = all {
    st.running,
    st' = { ...st, running: false },
  }

  action daemonCrashes = all {
    st.running,
    st' = { ...st, running: false },
  }

  action workAppears = all {
    st.checkout == Original,
    st' = { ...st, work: true },
  }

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

  val filesGoAfterTheSpaces = st.recorded == DeletingFiles implies st.spaces == 0

  val neverDeletesAReplacement = not(st.deletedReplacement)

  val deletionIsRecorded =
    (st.checkout == PartlyDeleted or (st.checkout == Gone and st.registered))
      implies st.recorded == DeletingFiles

  val cleanupChecksEachRun = not(st.deletedUnchecked)

  val goneKeepsNothing =
    not(st.registered) implies st.spaces == 0 and st.recorded == NoRemoval

  val invariants = and {
    filesGoAfterTheSpaces,
    neverDeletesAReplacement,
    deletionIsRecorded,
    cleanupChecksEachRun,
    goneKeepsNothing,
  }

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

  run aRecordedRemovalRefusesNewSpacesTest =
    init
      .then(removalStarts)
      .then(checked)
      .then(daemonCrashes)
      .expect(not(mayCreateSpace) and st.spaces == 0)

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

  run aReplacedCheckoutStaysTest =
    init
      .then(removalStarts)
      .then(checked)
      .then(spacesRemoved)
      .then(checkoutReplaced)
      .expect(not(mayDeleteFiles) and st.recorded == DeletingFiles)
}
