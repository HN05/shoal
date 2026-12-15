module completion_owners {
  var owner: str
  var listed: bool
  var completedBy: str

  action init = all {
    owner' = "source", listed' = false, completedBy' = "source",
  }

  action claim = all {
    not(listed),
    owner' = if (owner == "source") "destination" else "source",
    listed' = false, completedBy' = "",
  }

  action restore = all {
    not(listed),
    owner' = owner, listed' = true, completedBy' = "",
  }

  action reconnectRestoredSource(live) = all {
    not(listed),
    owner' = "source", listed' = live, completedBy' = "",
  }

  action removeUnfinished = all {
    listed,
    owner' = owner, listed' = false, completedBy' = "",
  }

  action promoteCopy = all {
    listed,
    owner' = if (owner == "source") "destination" else "source",
    listed' = true, completedBy' = "",
  }

  action report(machine) = all {
    not(listed),
    owner' = owner, listed' = false,
    completedBy' = if (machine == owner) machine else completedBy,
  }

  action step = any {
    claim, restore, reconnectRestoredSource(true), reconnectRestoredSource(false),
    promoteCopy, removeUnfinished, report("source"), report("destination"),
  }

  val invariants = completedBy == "" or (not(listed) and completedBy == owner)

  run failedArchiveRestoreTest =
    init.then(claim).then(restore).then(removeUnfinished)
      .then(claim).expect(owner == "source" and completedBy == "")

  run restoredArchiveSourceTest =
    init.then(claim).then(restore).then(removeUnfinished)
      .then(report("destination")).expect(completedBy == "destination")
      .then(reconnectRestoredSource(true)).then(removeUnfinished)
      .then(report("destination")).expect(completedBy == "")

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
