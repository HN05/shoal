// A thread a moved space carries, and the thread changes of its other
// party, which reach the source and the destination as notices in order,
// each at its own pace (`notices/carried.rs`). Each machine keeps only the
// last number of each kind of change, from which it knows the party's
// state. The package carries the state the source knew. If the destination
// knows a later one, the restore that numbers the arrived thread brings it
// to that state.
module carried_threads {
  // The party's changes, in notice order.
  pure val COMPLETED = 1
  pure val UNDONE = 2
  pure val REMOVED = 3
  pure val RESTORED = 4

  // The thread's state.
  pure val OPEN = 0
  pure val CLOSED_BY_COMPLETION = 1
  pure val CLOSED_BY_REMOVAL = 2

  pure val MAX_CHANGES = 6

  var changes: List[int]
  // Whether the party has finished, and whether it is removed.
  var done: bool
  var removed: bool
  var sourceThrough: int
  var sourceThread: int
  var packed: bool
  var packedThrough: int
  var packedThread: int
  var destThrough: int
  // 0 before the import, 1 imported without a number, 2 restored.
  var phase: int
  var arrived: int

  // A change closes or reopens only the threads in the matching state.
  pure def effect(thread: int, change: int): int =
    if (change == COMPLETED and thread == OPEN) CLOSED_BY_COMPLETION
    else if (change == REMOVED and thread == OPEN) CLOSED_BY_REMOVAL
    else if (change == UNDONE and thread == CLOSED_BY_COMPLETION) OPEN
    else if (change == RESTORED and thread == CLOSED_BY_REMOVAL) OPEN
    else thread

  // The thread after the first `n` changes, had it stayed where it was.
  def truth(n: int): int = range(0, n).foldl(OPEN, (thread, i) => effect(thread, changes[i]))

  def lastOf(kind: int, n: int): int =
    range(0, n).foldl(0, (last, i) => if (changes[i] == kind) i + 1 else last)

  // The party's state after the first `n` changes, from what a machine
  // keeps of them: the last number of each kind, with a removal as the
  // applied number no completion or undo took.
  def finishedAfter(n: int): bool = lastOf(COMPLETED, n) > lastOf(UNDONE, n)
  def removedAfter(n: int): bool =
    val completed = lastOf(COMPLETED, n)
    val undone = lastOf(UNDONE, n)
    val removal = lastOf(REMOVED, n)
    val applied = if (completed > undone) { if (completed > removal) completed else removal }
      else { if (undone > removal) undone else removal }
    val removedAt = if (applied != completed and applied != undone) applied else 0
    removedAt > lastOf(RESTORED, n)

  // The thread of a party in that state, which was working when the thread
  // opened.
  def threadOf(n: int): int =
    if (removedAfter(n) and not(finishedAfter(n))) CLOSED_BY_REMOVAL
    else if (finishedAfter(n)) CLOSED_BY_COMPLETION
    else OPEN

  def sameState(m: int, n: int): bool =
    finishedAfter(m) == finishedAfter(n) and removedAfter(m) == removedAfter(n)

  def caughtUp(thread: int, through: int, n: int): int =
    if (n > through and not(sameState(through, n))) threadOf(n) else thread

  action init = all {
    changes' = [], done' = false, removed' = false,
    sourceThrough' = 0, sourceThread' = OPEN,
    packed' = false, packedThrough' = 0, packedThread' = OPEN,
    destThrough' = 0, phase' = 0, arrived' = OPEN,
  }

  action unchangedThreads = all {
    sourceThrough' = sourceThrough, sourceThread' = sourceThread,
    packed' = packed, packedThrough' = packedThrough, packedThread' = packedThread,
    destThrough' = destThrough, phase' = phase, arrived' = arrived,
  }

  action change(kind, finished, gone) = all {
    changes.length() < MAX_CHANGES,
    changes' = changes.append(kind), done' = finished, removed' = gone,
    unchangedThreads,
  }

  action finish = all { not(removed), not(done), change(COMPLETED, true, false) }
  action undo = all { not(removed), done, change(UNDONE, false, false) }
  action remove = all { not(removed), change(REMOVED, done, true) }
  action restore = all { removed, change(RESTORED, done, false) }

  action sourceTakes = all {
    sourceThrough < changes.length(),
    sourceThrough' = sourceThrough + 1,
    sourceThread' = effect(sourceThread, changes[sourceThrough]),
    changes' = changes, done' = done, removed' = removed,
    packed' = packed, packedThrough' = packedThrough, packedThread' = packedThread,
    destThrough' = destThrough, phase' = phase, arrived' = arrived,
  }

  action pack = all {
    not(packed),
    packed' = true, packedThrough' = sourceThrough, packedThread' = sourceThread,
    changes' = changes, done' = done, removed' = removed,
    sourceThrough' = sourceThrough, sourceThread' = sourceThread,
    destThrough' = destThrough, phase' = phase, arrived' = arrived,
  }

  // A change reaches only a numbered thread, so the imported one misses it.
  action destTakes = all {
    destThrough < changes.length(),
    destThrough' = destThrough + 1,
    arrived' = if (phase == 2) effect(arrived, changes[destThrough]) else arrived,
    changes' = changes, done' = done, removed' = removed,
    sourceThrough' = sourceThrough, sourceThread' = sourceThread,
    packed' = packed, packedThrough' = packedThrough, packedThread' = packedThread,
    phase' = phase,
  }

  action importPackage = all {
    packed, phase == 0,
    phase' = 1, arrived' = packedThread,
    changes' = changes, done' = done, removed' = removed,
    sourceThrough' = sourceThrough, sourceThread' = sourceThread,
    packed' = packed, packedThrough' = packedThrough, packedThread' = packedThread,
    destThrough' = destThrough,
  }

  // A restore reopens the threads that a removal closed. The arrived thread
  // came as the source left it, and the restore of an arrival reopens only
  // what the space's own removal closed (`reopen_on_arrival`), never the
  // party's closing, so only the catch-up changes it.
  action restoreArrived = all {
    phase == 1,
    phase' = 2, arrived' = caughtUp(arrived, packedThrough, destThrough),
    changes' = changes, done' = done, removed' = removed,
    sourceThrough' = sourceThrough, sourceThread' = sourceThread,
    packed' = packed, packedThrough' = packedThrough, packedThread' = packedThread,
    destThrough' = destThrough,
  }

  action step = any {
    finish, undo, remove, restore, sourceTakes, pack, destTakes, importPackage, restoreArrived,
  }

  // Until the destination hears what the source had, a change it takes
  // again may close the arrived thread for a while.
  val theArrivedThreadEndsAsIfItStayed =
    (phase == 2 and destThrough >= packedThrough) implies arrived == truth(destThrough)

  val eachMachineKnowsThePartysState =
    finishedAfter(changes.length()) == done and removedAfter(changes.length()) == removed

  val aThreadFollowsItsParty = sourceThread == threadOf(sourceThrough)

  val invariants = and {
    theArrivedThreadEndsAsIfItStayed,
    eachMachineKnowsThePartysState,
    aThreadFollowsItsParty,
  }

  run removalBeforeImportTest =
    init.then(pack).then(remove).then(sourceTakes).then(destTakes)
      .then(importPackage).then(restoreArrived)
      .expect(arrived == CLOSED_BY_REMOVAL and sourceThread == CLOSED_BY_REMOVAL)

  run removalBetweenImportAndRestoreTest =
    init.then(pack).then(importPackage).then(remove).then(destTakes).then(restoreArrived)
      .expect(arrived == CLOSED_BY_REMOVAL)

  run removedAndRestoredBeforeImportTest =
    init.then(pack).then(remove).then(restore).then(destTakes).then(destTakes)
      .then(importPackage).then(restoreArrived).expect(arrived == OPEN)

  run completionThenRemovalKeepsItsCauseTest =
    init.then(pack).then(finish).then(remove).then(destTakes).then(destTakes)
      .then(importPackage).then(restoreArrived).expect(arrived == CLOSED_BY_COMPLETION)

  run repeatedChangesAfterPackingTest =
    init.then(remove).then(sourceTakes).then(pack).then(restore).then(finish).then(remove)
      .then(restore).then(destTakes).then(destTakes).then(destTakes).then(destTakes)
      .then(destTakes).then(importPackage).then(restoreArrived)
      .expect(arrived == CLOSED_BY_COMPLETION)

  run removalBeforePackingTest =
    init.then(remove).then(sourceTakes).then(destTakes).then(pack)
      .then(importPackage).then(restoreArrived).expect(arrived == CLOSED_BY_REMOVAL)

  run removalBeforePackingUnheardHereTest =
    init.then(remove).then(sourceTakes).then(pack)
      .then(importPackage).then(restoreArrived).then(destTakes)
      .expect(arrived == CLOSED_BY_REMOVAL)

  run heardByTheSourceAppliesOnceTest =
    init.then(finish).then(sourceTakes).then(pack).then(destTakes)
      .then(importPackage).then(restoreArrived).expect(arrived == CLOSED_BY_COMPLETION)
}
