module merges {

  type Recorded = NoMerge | Merging | Pushing

  type Ending = NotEnded | Merged | Failed | Cancelled

  var recorded: Recorded
  var pushes: bool
  var planned: bool
  var cancelled: bool
  var resumed: bool
  var ending: Ending

  type Report = NoReport | Began | Did | StepFailed

  var working: bool
  var report: Report
  var stale: Report

  var landed: bool
  var merges: int
  var published: bool
  var pushed: int

  var faults: int

  action init = all {
    recorded' = NoMerge,
    pushes' = false,
    planned' = false,
    cancelled' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = false,
    report' = NoReport,
    stale' = NoReport,
    landed' = false,
    merges' = 0,
    published' = false,
    pushed' = 0,
    faults' = 0,
  }

  action unchangedRecord = all {
    recorded' = recorded,
    pushes' = pushes,
    planned' = planned,
    cancelled' = cancelled,
    resumed' = resumed,
    ending' = ending,
  }

  action unchangedRepository = all {
    landed' = landed,
    merges' = merges,
    published' = published,
    pushed' = pushed,
  }

  // Models `start_merge`.
  action beginWith(isPushing: bool): bool = all {
    recorded == NoMerge,
    ending == NotEnded,
    recorded' = Merging,
    pushes' = isPushing,
    planned' = false,
    cancelled' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = true,
    report' = Began,
    stale' = NoReport,
    unchangedRepository,
    faults' = 3,
  }

  action begin = {
    nondet isPushing = oneOf(Set(true, false))
    beginWith(isPushing)
  }

  val mayTakeStep = working and report == NoReport and recorded != NoMerge

  // Models `record_merge_plan`.
  action mergePlanned = all {
    mayTakeStep,
    recorded == Merging,
    not(planned),
    not(cancelled),
    planned' = true,
    recorded' = recorded,
    pushes' = pushes,
    cancelled' = cancelled,
    resumed' = resumed,
    ending' = ending,
    working' = working,
    report' = report,
    stale' = stale,
    unchangedRepository,
    faults' = faults,
  }

  action mergeLands = all {
    mayTakeStep,
    recorded == Merging,
    planned,
    merges' = merges + 1,
    landed' = true,
    report' = Did,
    published' = published,
    pushed' = pushed,
    unchangedRecord,
    working' = working,
    stale' = stale,
    faults' = faults,
  }

  action pushPublishes = all {
    mayTakeStep,
    recorded == Pushing,
    pushed' = pushed + 1,
    published' = true,
    report' = Did,
    landed' = landed,
    merges' = merges,
    unchangedRecord,
    working' = working,
    stale' = stale,
    faults' = faults,
  }

  val interrupted = cancelled and recorded == Merging

  action stepFailsAfter(afterEffect: bool): bool = all {
    mayTakeStep,
    faults > 0 or interrupted,
    afterEffect implies (recorded == Pushing or planned),
    faults' = if (faults > 0) faults - 1 else faults,
    report' = StepFailed,
    unchangedRecord,
    working' = working,
    stale' = stale,
    landed' = (landed or (afterEffect and recorded == Merging)),
    merges' = if (afterEffect and recorded == Merging) merges + 1 else merges,
    published' = (published or (afterEffect and recorded == Pushing)),
    pushed' = if (afterEffect and recorded == Pushing) pushed + 1 else pushed,
  }

  action stepFails = {
    nondet afterEffect = oneOf(Set(true, false))
    stepFailsAfter(afterEffect)
  }

  // Models `decide::reported`.
  pure def nextAfter(
    at: Recorded, said: Report, isPushing: bool, isCancelled: bool, hasLanded: bool,
    isPublished: bool
  ): (Recorded, Ending) =
    if (said == Began) (at, NotEnded)
    else if (said == StepFailed and at == Merging and not(hasLanded))
      (NoMerge, if (isCancelled) Cancelled else Failed)
    else if (said == StepFailed and at == Pushing and not(isPublished)) (NoMerge, Failed)
    else if (at == Merging and isPushing) (Pushing, NotEnded)
    else (NoMerge, Merged)

  // Models `decide::recover`.
  pure def recoveredTo(
    at: Recorded, isPushing: bool, isCancelled: bool, hasLanded: bool, isPublished: bool
  ): (Recorded, Ending) =
    if (at == Merging and hasLanded) (if (isPushing) (Pushing, NotEnded) else (NoMerge, Merged))
    else if (at == Merging and isCancelled) (NoMerge, Cancelled)
    else if (at == Pushing and isPublished) (NoMerge, Merged)
    else (at, NotEnded)

  // Models `step_merge`.
  action reportArrives = {
    val decided = nextAfter(recorded, report, pushes, cancelled, landed, published)
    all {
      working,
      report != NoReport,
      recorded' = decided._1,
      ending' = decided._2,
      working' = (decided._1 != NoMerge),
      report' = NoReport,
      stale' = stale,
      pushes' = pushes,
      planned' = planned,
      cancelled' = cancelled,
      resumed' = resumed,
      faults' = faults,
      unchangedRepository,
    }
  }

  // Models `operation::report`.
  action staleReportArrives = all {
    stale != NoReport,
    stale' = NoReport,
    unchangedRecord,
    working' = working,
    report' = report,
    unchangedRepository,
    faults' = faults,
  }

  action recoversAs(isResumed: bool): bool = {
    val decided = recoveredTo(recorded, pushes, cancelled, landed, published)
    all {
      recorded' = decided._1,
      ending' = decided._2,
      resumed' = isResumed,
      working' = (decided._1 != NoMerge),
      report' = if (decided._1 != NoMerge) Began else NoReport,
      pushes' = pushes,
      planned' = planned,
      cancelled' = cancelled,
      unchangedRepository,
    }
  }

  // Models `cancel_merge`.
  action cancel = all {
    recorded != NoMerge,
    faults > 0,
    faults' = faults - 1,
    cancelled' = (cancelled or recorded == Merging),
    recorded' = recorded,
    pushes' = pushes,
    planned' = planned,
    resumed' = resumed,
    ending' = ending,
    working' = working,
    report' = report,
    stale' = stale,
    unchangedRepository,
  }

  // Models `resume_merges`.
  action daemonRestarts = all {
    recorded != NoMerge,
    faults > 0,
    faults' = faults - 1,
    stale' = if (working) report else stale,
    recoversAs(true),
  }

  action workerLost = all {
    recorded != NoMerge,
    working,
    faults > 0 or interrupted,
    faults' = if (faults > 0) faults - 1 else faults,
    working' = false,
    stale' = report,
    report' = NoReport,
    unchangedRecord,
    unchangedRepository,
  }

  // Models `MergeOwner::recover`.
  action workerReplaced = all {
    recorded != NoMerge,
    not(working),
    faults' = faults,
    stale' = stale,
    recoversAs(resumed),
  }

  action step = any {
    begin,
    mergePlanned,
    mergeLands,
    pushPublishes,
    stepFails,
    reportArrives,
    staleReportArrives,
    cancel,
    daemonRestarts,
    workerLost,
    workerReplaced,
  }

  val ended = recorded == NoMerge and ending != NotEnded

  val noStepRepeatsItsEffect = and {
    (mayTakeStep and recorded == Merging) implies not(landed),
    (mayTakeStep and recorded == Pushing) implies not(published),
  }

  val oneMergeAndOnePush = merges <= 1 and pushed <= 1

  val aPushFollowsTheMerge = recorded == Pushing implies (landed and pushes and planned)

  val aMergedMergeHoldsItsEffects =
    (ended and ending == Merged) implies (landed and (pushes implies published))

  val aCancelledMergeChangedNothing = (ended and ending == Cancelled) implies not(landed)

  val anEndedMergeHasNoWorker = recorded == NoMerge implies not(working)

  val aLostWorkerHoldsNoReport = not(working) implies report == NoReport

  val invariants = and {
    noStepRepeatsItsEffect,
    oneMergeAndOnePush,
    aPushFollowsTheMerge,
    aMergedMergeHoldsItsEffects,
    aCancelledMergeChangedNothing,
    anEndedMergeHasNoWorker,
    aLostWorkerHoldsNoReport,
  }

  run aMergeMergesThenPushesTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(mergePlanned)
      .then(mergeLands)
      .then(reportArrives)
      .expect(recorded == Pushing)
      .then(pushPublishes)
      .then(reportArrives)
      .expect(ending == Merged and published and invariants)

  run aLostReportAfterTheMergePushesOnceTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(mergePlanned)
      .then(mergeLands)
      .then(workerLost)
      .then(workerReplaced)
      .expect(working and recorded == Pushing and report == Began and merges == 1)
      .then(staleReportArrives)
      .then(reportArrives)
      .then(pushPublishes)
      .then(reportArrives)
      .expect(ending == Merged and merges == 1 and pushed == 1 and invariants)

  run aLostReportAfterThePushEndsTheMergeTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(mergePlanned)
      .then(mergeLands)
      .then(reportArrives)
      .then(pushPublishes)
      .then(workerLost)
      .then(workerReplaced)
      .expect(ending == Merged and not(working) and pushed == 1 and invariants)

  run aRestartBeforeTheMergeRepeatsItTest =
    init
      .then(beginWith(false))
      .then(reportArrives)
      .then(mergePlanned)
      .then(daemonRestarts)
      .expect(working and recorded == Merging and resumed and not(landed))
      .then(reportArrives)
      .then(mergeLands)
      .then(reportArrives)
      .expect(ending == Merged and merges == 1 and invariants)

  run aCancelBeforeTheMergeEndsItTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(cancel)
      .then(workerLost)
      .then(workerReplaced)
      .expect(ending == Cancelled and not(landed) and invariants)

  run aMergeThatFailsAfterItLandedPushesTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(mergePlanned)
      .then(stepFailsAfter(true))
      .then(reportArrives)
      .expect(recorded == Pushing and merges == 1)
      .then(pushPublishes)
      .then(reportArrives)
      .expect(ending == Merged and invariants)

  run aPushThatFailsAfterItPublishedEndsMergedTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(mergePlanned)
      .then(mergeLands)
      .then(reportArrives)
      .then(stepFailsAfter(true))
      .then(reportArrives)
      .expect(ending == Merged and pushed == 1 and invariants)

  run aCancelAfterTheMergeFinishesTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(mergePlanned)
      .then(mergeLands)
      .then(reportArrives)
      .then(cancel)
      .expect(not(cancelled))
      .then(pushPublishes)
      .then(reportArrives)
      .expect(ending == Merged and invariants)
}
