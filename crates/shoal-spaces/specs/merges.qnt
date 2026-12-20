// A local merge, as its operation records it and its decisions in
// `merges/decide.rs` carry it on, across its worker's reports, cancels,
// lost workers and daemon restarts. docs/design/git.md (Recorded merges)
// describes the merge.
module merges {
  // ---- What the store records

  type Recorded = NoMerge | Merging | Pushing

  type Ending = NotEnded | Merged | Failed | Cancelled

  var recorded: Recorded
  // The merge pushes the default branch once it merged.
  var pushes: bool
  // A merge execution recorded what it set out to merge.
  var planned: bool
  var cancelled: bool
  // A restarted daemon carries the merge on.
  var resumed: bool
  var ending: Ending

  // ---- What the worker holds

  // What the worker has yet to report: that it began, or how a step went.
  type Report = NoReport | Began | Did | StepFailed

  // A worker carries the merge out. A restart ends it, and the daemon
  // replaces one it loses, as after a cancel interrupts it.
  var working: bool
  var report: Report
  // What a worker that no longer carries the merge out still holds.
  var stale: Report

  // ---- The repository

  // The default branch holds the merge.
  var landed: bool
  // The times a merge execution merged the branch.
  var merges: int
  // The branch the merge pushes to holds the merged commit.
  var published: bool
  // The times a push published the merge.
  var pushed: int

  // ---- The model's own bound

  // The failures, cancels, restarts and lost workers the model may still
  // bring on this merge.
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

  // ---- The merge's start

  // `start_merge`: the merge is recorded before its worker starts, which
  // first reports that it began.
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

  // ---- The worker's steps

  // The worker takes the step the merge stands at, once the daemon
  // answered its last report.
  val mayTakeStep = working and report == NoReport and recorded != NoMerge

  // `record_merge_plan`: the merge execution records its plan before it
  // merges, which a cancelled merge refuses, failing the execution.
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

  // The merge execution merges the branch into the default branch.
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

  // A cancel before the merge landed interrupts its worker, which then
  // fails its step or exits.
  val interrupted = cancelled and recorded == Merging

  // A step fails, as a refused plan or a cancel's interrupt makes it. A
  // step can fail `afterEffect`, as a merge execution killed after it moved
  // the default branch, or a push rejected after a later push published
  // the merge.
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

  // ---- The decisions

  // What the report `said` moves the merge to, as `decide::reported`
  // decides it. A failed step that had its effect, as the repository
  // shows, goes on as one that succeeded.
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

  // `decide::recover`: how the merge goes on without the worker that
  // carried out the step of `at`, from what the repository shows. A merge
  // the default branch holds goes on to its push, and a push its branch
  // holds ends the merge. A cancel recorded before the merge landed ends
  // it. The next worker repeats any other step.
  pure def recoveredTo(
    at: Recorded, isPushing: bool, isCancelled: bool, hasLanded: bool, isPublished: bool
  ): (Recorded, Ending) =
    if (at == Merging and hasLanded) (if (isPushing) (Pushing, NotEnded) else (NoMerge, Merged))
    else if (at == Merging and isCancelled) (NoMerge, Cancelled)
    else if (at == Pushing and isPublished) (NoMerge, Merged)
    else (at, NotEnded)

  // `step_merge`: the daemon records what the worker reported, and the
  // worker ends with the merge.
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

  // `operation::report`: the daemon refuses the report of a worker that no
  // longer carries the merge out, which changes nothing.
  action staleReportArrives = all {
    stale != NoReport,
    stale' = NoReport,
    unchangedRecord,
    working' = working,
    report' = report,
    unchangedRepository,
    faults' = faults,
  }

  // The merge goes on from `recoveredTo` with a new worker, which reports
  // that it began, or ends where that decision ends it.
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

  // `cancel_merge`: until the default branch holds the merge, the cancel
  // is recorded and interrupts the worker, whose loss or failed step then
  // stops the merge. From the push on, the merge finishes.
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

  // The daemon restarts, which takes the merge from its worker, if the
  // daemon had not lost it already. `resume_merges` recovers the merge in
  // a new operation.
  action daemonRestarts = all {
    recorded != NoMerge,
    faults > 0,
    faults' = faults - 1,
    stale' = if (working) report else stale,
    recoversAs(true),
  }

  // The worker exits without ending the merge, as a killed or interrupted
  // one does, while the daemon stays up.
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

  // `MergeOwner::recover`: the daemon recovers the merge whose worker it
  // lost, in the same operation. A cancel that came since the loss counts.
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

  // ---- Invariants

  val ended = recorded == NoMerge and ending != NotEnded

  // A worker takes the merge step only while the default branch lacks the
  // merge, and the push step only while its branch lacks it.
  val noStepRepeatsItsEffect = and {
    (mayTakeStep and recorded == Merging) implies not(landed),
    (mayTakeStep and recorded == Pushing) implies not(published),
  }

  val oneMergeAndOnePush = merges <= 1 and pushed <= 1

  // The merge pushes only what the default branch holds, as its plan said.
  val aPushFollowsTheMerge = recorded == Pushing implies (landed and pushes and planned)

  // A merge ends merged once the default branch holds it and, where it
  // pushes, its branch does too.
  val aMergedMergeHoldsItsEffects =
    (ended and ending == Merged) implies (landed and (pushes implies published))

  // A cancelled merge left the default branch as it was.
  val aCancelledMergeChangedNothing = (ended and ending == Cancelled) implies not(landed)

  val anEndedMergeHasNoWorker = recorded == NoMerge implies not(working)

  // Only the worker that carries the merge out holds a report the daemon
  // takes.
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

  // ---- Scenarios

  // A merge records its plan, merges, then pushes.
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

  // A worker lost after the merge landed, before it reported the merge, is
  // replaced by one that pushes without merging again.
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

  // A worker lost after the remote branch took the merge ends the merge
  // without a second push.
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

  // A restart before the merge landed repeats the merge step in the scope
  // the merge recorded.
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

  // A cancel before the merge landed interrupts the worker and ends the
  // merge cancelled.
  run aCancelBeforeTheMergeEndsItTest =
    init
      .then(beginWith(true))
      .then(reportArrives)
      .then(cancel)
      .then(workerLost)
      .then(workerReplaced)
      .expect(ending == Cancelled and not(landed) and invariants)

  // A merge execution that fails after it moved the default branch, as a
  // killed one can, goes on to the push.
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

  // A push rejected after the remote branch took the merge ends the merge
  // merged.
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

  // A cancel once the merge landed changes nothing: the merge pushes.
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
