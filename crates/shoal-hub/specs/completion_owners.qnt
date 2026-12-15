module completion_owners {
  var pending: bool
  var owner: str
  var listed: bool
  var completedBy: str

  action init = all {
    pending' = false,
    owner' = "source", listed' = false, completedBy' = "source",
  }

  action claim = all {
    pending' = pending,
    not(listed),
    owner' = if (owner == "source") "destination" else "source",
    listed' = false, completedBy' = "",
  }

  action restore = all {
    pending' = pending,
    not(listed),
    owner' = owner, listed' = true, completedBy' = "",
  }

  action reconnectRestoredSource(live) = all {
    pending' = false,
    not(listed),
    owner' = "source", listed' = live, completedBy' = "",
  }

  action deferRestore = all {
    listed, owner == "destination",
    owner' = owner, listed' = listed, completedBy' = "", pending' = true,
  }

  action removeUnfinished = all {
    pending' = pending,
    listed,
    owner' = owner, listed' = false, completedBy' = "",
  }

  action promoteCopy = all {
    pending' = pending,
    listed,
    owner' = if (owner == "source") "destination" else "source",
    listed' = true, completedBy' = "",
  }

  action snapshot(machine, afterClaim) = all {
    pending' = pending,
    not(listed),
    owner' = owner, listed' = false,
    completedBy' = if (afterClaim and machine == owner and not(pending)) machine else completedBy,
  }

  action report(machine) = snapshot(machine, true)

  action step = any {
    snapshot("source", false), snapshot("destination", false),
    claim, restore, reconnectRestoredSource(true), reconnectRestoredSource(false),
    deferRestore, promoteCopy, removeUnfinished, report("source"), report("destination"),
  }

  val invariants = completedBy == "" or (not(pending) and not(listed) and completedBy == owner)

  run archiveImportRemovedOfflineTest =
    init.then(claim).then(report("destination")).then(reconnectRestoredSource(false))
      .then(report("destination")).expect(completedBy == "")

  run failedArchiveRestoreTest =
    init.then(claim).then(restore).then(removeUnfinished)
      .then(claim).then(snapshot("source", false))
      .expect(owner == "source" and completedBy == "")

  run restoredArchiveSourceTest =
    init.then(claim).then(restore).then(removeUnfinished)
      .then(report("destination")).expect(completedBy == "destination")
      .then(reconnectRestoredSource(true)).then(removeUnfinished)
      .then(report("destination")).expect(completedBy == "")

  run reconnectBeforeImporterTest =
    init.then(claim).then(restore).then(deferRestore)
      .then(removeUnfinished).then(report("destination"))
      .expect(pending and completedBy == "")
      .then(reconnectRestoredSource(false)).expect(not(pending) and owner == "source")

  run removedBeforeReconnectionTest =
    init.then(claim).then(report("destination"))
      .then(reconnectRestoredSource(false)).expect(completedBy == "")
      .then(report("destination")).expect(completedBy == "")

  run promotedCopyReportsCompletionTest =
    init.then(restore).then(promoteCopy).then(removeUnfinished)
      .then(report("source")).expect(completedBy == "")
      .then(report("destination")).expect(completedBy == "destination")

  run delayedCompletionAfterRestoreTest =
    init.then(claim).then(restore).then(removeUnfinished)
      .then(report("source")).expect(completedBy == "")
      .then(claim).then(report("source")).expect(completedBy == "source")
}
