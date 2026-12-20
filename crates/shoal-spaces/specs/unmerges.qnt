// The actions model the decisions in
// `crates/shoal-spaces/src/unmerges/decide.rs` and the steps the daemon
// takes for the worker in `crates/shoal-spaces/src/unmerges/step.rs`.
module unmerges {
  type Recorded = NoUnmerge | Starting | Replaying | Moving | Finishing

  type Ending = NotEnded | Unmerged | Failed | Cancelled

  var recorded: Recorded
  // Models whether `PlannedUnmerge::latest` holds.
  var latest: bool
  // Models whether `UnmergeRecord::target` is known.
  var targetKnown: bool
  var cancelled: bool
  // Models `UnmergeRecord::resumed`.
  var resumed: bool
  var ending: Ending

  type Report = NoReport | Did | StepFailed

  var working: bool
  // The worker asked for the step it stands at, which the daemon takes.
  var asked: bool
  var report: Report
  var reportedAt: Recorded

  // Where the default branch stands: at the tip the unmerge planned for,
  // at its target, or where something else moved it.
  type Main = AtTip | AtTarget | Elsewhere

  var main: Main
  var moves: int

  action init = all {
    recorded' = NoUnmerge,
    latest' = false,
    targetKnown' = false,
    cancelled' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = false,
    asked' = false,
    report' = NoReport,
    reportedAt' = NoUnmerge,
    main' = AtTip,
    moves' = 0,
  }

  action unchangedRecord = all {
    recorded' = recorded,
    latest' = latest,
    targetKnown' = targetKnown,
    cancelled' = cancelled,
    resumed' = resumed,
    ending' = ending,
  }

  action unchangedWorld = all {
    main' = main,
    moves' = moves,
  }

  // Models `start_unmerge` and `decide::begun`.
  action beginWith(isLatest: bool): bool = all {
    recorded == NoUnmerge,
    recorded' = Starting,
    latest' = isLatest,
    targetKnown' = isLatest,
    cancelled' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = true,
    asked' = false,
    report' = NoReport,
    reportedAt' = NoUnmerge,
    main' = AtTip,
    moves' = 0,
  }

  action begin = {
    nondet isLatest = oneOf(Set(true, false))
    beginWith(isLatest)
  }

  // Models `decide::ends_cancelled`.
  val endsCancelled = cancelled and (recorded == Starting or recorded == Replaying)

  pure def first(isLatest: bool): Recorded = if (isLatest) Moving else Replaying

  // Models `Event::Take` in `decide::decide`.
  action workerAsks = all {
    working,
    not(asked),
    report == NoReport,
    recorded != NoUnmerge,
    if (endsCancelled) all {
      recorded' = NoUnmerge,
      ending' = Cancelled,
      working' = false,
      asked' = false,
    } else all {
      recorded' = if (recorded == Starting) first(latest) else recorded,
      ending' = ending,
      working' = working,
      asked' = true,
    },
    latest' = latest,
    targetKnown' = targetKnown,
    cancelled' = cancelled,
    resumed' = resumed,
    report' = report,
    reportedAt' = reportedAt,
    unchangedWorld,
  }

  val mayTakeStep = working and asked and report == NoReport and recorded != NoUnmerge

  action took(result: Report): bool = all {
    report' = result,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    asked' = asked,
  }

  // Models `git::unmerge::replay_unmerge`, which leaves the default branch
  // as it was.
  action replayed = all {
    mayTakeStep,
    recorded == Replaying,
    main == AtTip,
    took(Did),
    unchangedWorld,
  }

  // Models `Spaces::move_default_branch`: a branch at the target took the
  // move already, and `git::unmerge::undo_merge` refuses a branch that no
  // longer stands at the tip.
  action moved = all {
    mayTakeStep,
    recorded == Moving,
    if (main == AtTip) all {
      took(Did),
      main' = AtTarget,
      moves' = moves + 1,
    } else if (main == AtTarget) all {
      took(Did),
      unchangedWorld,
    } else all {
      took(StepFailed),
      unchangedWorld,
    },
  }

  // Models `git::unmerge::recreate_branch` and the merge records' update.
  action finished = all {
    mayTakeStep,
    recorded == Finishing,
    took(Did),
    unchangedWorld,
  }

  action stepFails = all {
    mayTakeStep,
    recorded != Starting,
    took(StepFailed),
    unchangedWorld,
  }

  // Models `decide::reported`.
  pure def nextAfter(at: Recorded, did: bool, isCancelled: bool): (Recorded, Ending) =
    if (not(did)) (NoUnmerge, Failed)
    else if (at == Replaying and isCancelled) (NoUnmerge, Cancelled)
    else if (at == Replaying) (Moving, NotEnded)
    else if (at == Moving) (Finishing, NotEnded)
    else (NoUnmerge, Unmerged)

  // Models `Spaces::step_unmerge` recording how the step went.
  action reportArrives = all {
    working,
    report != NoReport,
    reportedAt == recorded,
    val after = nextAfter(recorded, report == Did, cancelled)
    all {
      recorded' = after._1,
      ending' = after._2,
      targetKnown' = (targetKnown or (recorded == Replaying and after._1 == Moving)),
      working' = (after._1 != NoUnmerge),
      asked' = false,
      report' = NoReport,
      reportedAt' = NoUnmerge,
      latest' = latest,
      cancelled' = cancelled,
      resumed' = resumed,
      unchangedWorld,
    },
  }

  // Models `cancel_unmerge` and `decide::cancelled`.
  action cancel = all {
    recorded != NoUnmerge,
    cancelled' = (cancelled or recorded == Starting or recorded == Replaying),
    recorded' = recorded,
    latest' = latest,
    targetKnown' = targetKnown,
    resumed' = resumed,
    ending' = ending,
    working' = working,
    asked' = asked,
    report' = report,
    reportedAt' = reportedAt,
    unchangedWorld,
  }

  // Another merge or a commit moves the default branch.
  action mainMovesElsewhere = all {
    recorded != NoUnmerge,
    main' = Elsewhere,
    moves' = moves,
    unchangedRecord,
    working' = working,
    asked' = asked,
    report' = report,
    reportedAt' = reportedAt,
  }

  // Models `decide::recovered`.
  pure def recoveredTo(at: Recorded, isCancelled: bool, stands: Main): (Recorded, Ending) =
    if (isCancelled and (at == Starting or at == Replaying)) (NoUnmerge, Cancelled)
    else if (at == Moving and stands == Elsewhere) (NoUnmerge, Failed)
    else (at, NotEnded)

  // A lost worker's step, and its report, are cut off, as a daemon that
  // restarts cuts them off.
  action recoverWith(restarted: bool): bool = all {
    recorded != NoUnmerge,
    val after = recoveredTo(recorded, cancelled, main)
    all {
      recorded' = after._1,
      ending' = after._2,
      working' = (after._1 != NoUnmerge),
    },
    asked' = false,
    report' = NoReport,
    reportedAt' = NoUnmerge,
    latest' = latest,
    targetKnown' = targetKnown,
    cancelled' = cancelled,
    resumed' = (resumed or restarted),
    unchangedWorld,
  }

  // Models `Event::Restarted` in `decide::decide`.
  action daemonRestarts = recoverWith(true)

  // Models `Event::Lost` in `decide::decide`.
  action workerLost = all {
    working,
    recoverWith(false),
  }

  action step = any {
    begin,
    workerAsks,
    replayed,
    moved,
    finished,
    stepFails,
    reportArrives,
    cancel,
    mainMovesElsewhere,
    daemonRestarts,
    workerLost,
  }

  val ended = recorded == NoUnmerge and ending != NotEnded

  // A repeated step never moves the default branch a second time, so it
  // never undoes an earlier merge.
  val atMostOneMove = moves <= 1

  val aMoveHasATarget = recorded == Moving implies targetKnown

  val aCancelledUnmergeChangesNothing = (ended and ending == Cancelled) implies moves == 0

  val anUnmergedUnmergeMovedTheBranch = (ended and ending == Unmerged) implies moves == 1

  val noCancelOnceTheBranchMayMove =
    (recorded == Moving or recorded == Finishing) implies not(cancelled)

  val anEndedUnmergeHasNoWorker = recorded == NoUnmerge implies not(working)

  val invariants = and {
    atMostOneMove,
    aMoveHasATarget,
    aCancelledUnmergeChangesNothing,
    anUnmergedUnmergeMovedTheBranch,
    noCancelOnceTheBranchMayMove,
    anEndedUnmergeHasNoWorker,
  }

  run aReplayedUnmergeMovesTheBranchOnceTest =
    init
      .then(beginWith(false))
      .then(workerAsks)
      .then(replayed)
      .then(reportArrives)
      .then(workerAsks)
      .then(moved)
      .then(reportArrives)
      .then(workerAsks)
      .then(finished)
      .then(reportArrives)
      .expect(ending == Unmerged and moves == 1 and invariants)

  run aWorkerLostAfterTheMoveGoesOnWithoutMovingAgainTest =
    init
      .then(beginWith(true))
      .then(workerAsks)
      .then(moved)
      .then(workerLost)
      .expect(recorded == Moving and working and moves == 1)
      .then(workerAsks)
      .then(moved)
      .then(reportArrives)
      .expect(recorded == Finishing and moves == 1)
      .then(workerAsks)
      .then(finished)
      .then(reportArrives)
      .expect(ending == Unmerged and moves == 1 and invariants)

  run aWorkerLostBeforeTheMoveRepeatsItTest =
    init
      .then(beginWith(true))
      .then(workerAsks)
      .then(workerLost)
      .expect(recorded == Moving and working and not(resumed))
      .then(workerAsks)
      .then(moved)
      .then(reportArrives)
      .expect(recorded == Finishing and moves == 1 and invariants)

  run aRestartAfterTheMoveRepeatsTheMoveStepTest =
    init
      .then(beginWith(false))
      .then(workerAsks)
      .then(replayed)
      .then(reportArrives)
      .then(workerAsks)
      .then(moved)
      .then(daemonRestarts)
      .expect(recorded == Moving and resumed and working)
      .then(workerAsks)
      .then(moved)
      .then(reportArrives)
      .then(workerAsks)
      .then(finished)
      .then(reportArrives)
      .expect(ending == Unmerged and moves == 1 and invariants)

  run aBranchMovedElsewhereEndsALostMoveTest =
    init
      .then(beginWith(true))
      .then(workerAsks)
      .then(mainMovesElsewhere)
      .then(workerLost)
      .expect(ending == Failed and moves == 0 and invariants)

  run aCancelDuringTheReplayEndsTheUnmergeUnmovedTest =
    init
      .then(beginWith(false))
      .then(workerAsks)
      .then(cancel)
      .then(replayed)
      .then(reportArrives)
      .expect(ending == Cancelled and moves == 0 and not(working) and invariants)

  run aCancelOnceTheBranchMayMoveLetsTheUnmergeFinishTest =
    init
      .then(beginWith(true))
      .then(workerAsks)
      .then(cancel)
      .then(moved)
      .then(reportArrives)
      .then(workerAsks)
      .then(finished)
      .then(reportArrives)
      .expect(ending == Unmerged and moves == 1 and invariants)
}
