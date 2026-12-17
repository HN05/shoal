// The actions model the decisions in
// `crates/shoal-links/src/pull_opening/decide.rs` and the worker in
// `crates/shoal-workers/src/operations/open_pull.rs`.
module pull_openings {
  type Recorded = NoOpening | Pushing | Opening

  type Ending = NotEnded | Opened | Failed | Cancelled

  var recorded: Recorded
  // Models `PullOpeningRecord::push_held`.
  var pushHeld: bool
  var cancelled: bool
  // Models `PullOpeningRecord::resumed`.
  var resumed: bool
  var ending: Ending

  type Report = NoReport | Did | StepFailed

  var working: bool
  var begun: bool
  var report: Report
  var reportedAt: Recorded

  var pushNeedsApproval: bool
  var pushed: bool
  var prs: int
  var pushProposed: bool

  action init = all {
    recorded' = NoOpening,
    pushHeld' = false,
    cancelled' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = false,
    begun' = false,
    report' = NoReport,
    reportedAt' = NoOpening,
    pushNeedsApproval' = false,
    pushed' = false,
    prs' = 0,
    pushProposed' = false,
  }

  action unchangedRecord = all {
    recorded' = recorded,
    pushHeld' = pushHeld,
    cancelled' = cancelled,
    resumed' = resumed,
    ending' = ending,
  }

  action unchangedWorld = all {
    pushNeedsApproval' = pushNeedsApproval,
    pushed' = pushed,
    prs' = prs,
    pushProposed' = pushProposed,
  }

  // Models `start_pull_opening`.
  action beginWith(needsApproval: bool): bool = all {
    recorded == NoOpening,
    recorded' = Pushing,
    pushHeld' = false,
    cancelled' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = true,
    begun' = false,
    report' = NoReport,
    reportedAt' = NoOpening,
    pushNeedsApproval' = needsApproval,
    pushed' = false,
    prs' = 0,
    pushProposed' = false,
  }

  action begin = {
    nondet needsApproval = oneOf(Set(true, false))
    beginWith(needsApproval)
  }

  // Models `decide::ends_cancelled`.
  val endsCancelled = recorded == Pushing and cancelled

  action workerBegins = all {
    working,
    not(begun),
    recorded != NoOpening,
    if (endsCancelled) all {
      recorded' = NoOpening,
      ending' = Cancelled,
      working' = false,
      begun' = false,
    } else all {
      recorded' = recorded,
      ending' = ending,
      working' = working,
      begun' = true,
    },
    pushHeld' = pushHeld,
    cancelled' = cancelled,
    resumed' = resumed,
    report' = report,
    reportedAt' = reportedAt,
    unchangedWorld,
  }

  val mayTakeStep = working and begun and report == NoReport and recorded != NoOpening

  action took(world: bool): bool = all {
    report' = Did,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    begun' = begun,
    world,
  }

  // Models `push_unless_held`.
  action branchPushed = all {
    mayTakeStep,
    recorded == Pushing,
    took(all {
      pushed' = (pushed or not(pushNeedsApproval)),
      pushNeedsApproval' = pushNeedsApproval,
      prs' = prs,
      pushProposed' = pushProposed,
    }),
  }

  // Models `Links::open_pull`.
  action prOpened = all {
    mayTakeStep,
    recorded == Opening,
    took(all {
      prs' = if (pushHeld or prs > 0) prs else 1,
      pushProposed' = (pushProposed or pushHeld),
      pushNeedsApproval' = pushNeedsApproval,
      pushed' = pushed,
    }),
  }

  action stepFails = all {
    mayTakeStep,
    report' = StepFailed,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    begun' = begun,
    unchangedWorld,
  }

  // Models `decide::reported`.
  pure def nextAfter(at: Recorded, did: bool, isCancelled: bool): (Recorded, Ending) =
    if (at == Pushing and isCancelled) (NoOpening, Cancelled)
    else if (not(did)) (NoOpening, Failed)
    else if (at == Pushing) (Opening, NotEnded)
    else (NoOpening, Opened)

  // Models `step_pull_opening`.
  action reportArrives = all {
    working,
    report != NoReport,
    reportedAt == recorded,
    recorded' = nextAfter(recorded, report == Did, cancelled)._1,
    ending' = nextAfter(recorded, report == Did, cancelled)._2,
    pushHeld' =
      if (nextAfter(recorded, report == Did, cancelled)._1 == Opening) pushNeedsApproval
      else pushHeld,
    working' = (nextAfter(recorded, report == Did, cancelled)._1 != NoOpening),
    begun' = (nextAfter(recorded, report == Did, cancelled)._1 != NoOpening),
    report' = NoReport,
    reportedAt' = NoOpening,
    cancelled' = cancelled,
    resumed' = resumed,
    unchangedWorld,
  }

  // Models `cancel_pull_opening` and `decide::cancelled`.
  action cancel = all {
    recorded != NoOpening,
    cancelled' = (cancelled or recorded == Pushing),
    recorded' = recorded,
    pushHeld' = pushHeld,
    resumed' = resumed,
    ending' = ending,
    working' = working,
    begun' = begun,
    report' = report,
    reportedAt' = reportedAt,
    unchangedWorld,
  }

  // Models `Event::Restarted` in `decide::decide`.
  action daemonRestarts = all {
    recorded != NoOpening,
    if (endsCancelled) all {
      recorded' = NoOpening,
      ending' = Cancelled,
      working' = false,
    } else all {
      recorded' = recorded,
      ending' = ending,
      working' = true,
    },
    resumed' = true,
    begun' = false,
    report' = NoReport,
    reportedAt' = NoOpening,
    pushHeld' = pushHeld,
    cancelled' = cancelled,
    unchangedWorld,
  }

  // Models `decide::recover`.
  action workerLostWith(kept: bool): bool = all {
    recorded != NoOpening,
    working,
    if (endsCancelled) all {
      recorded' = NoOpening,
      ending' = Cancelled,
      working' = false,
    } else if (kept) all {
      recorded' = NoOpening,
      ending' = Opened,
      working' = false,
    } else all {
      recorded' = recorded,
      ending' = ending,
      working' = true,
    },
    begun' = false,
    report' = NoReport,
    reportedAt' = NoOpening,
    pushHeld' = pushHeld,
    cancelled' = cancelled,
    resumed' = resumed,
    unchangedWorld,
  }

  action workerLost = workerLostWith(false)

  // Models `Live::opened`.
  action answeredWorkerLost = all {
    report == Did,
    reportedAt == Opening,
    workerLostWith(true),
  }

  action step = any {
    begin,
    workerBegins,
    branchPushed,
    prOpened,
    stepFails,
    reportArrives,
    cancel,
    daemonRestarts,
    workerLost,
    answeredWorkerLost,
  }

  val ended = recorded == NoOpening and ending != NotEnded

  val onePr = prs <= 1

  val aHeldPushSendsNothing = pushNeedsApproval implies not(pushed)

  val aPrOpensFromAPushedBranch = prs > 0 implies pushed

  val aCancelledOpeningOpensNothing =
    (ended and ending == Cancelled) implies (prs == 0 and not(pushProposed))

  val anOpenedOpeningLeftItsPr = (ended and ending == Opened) implies (prs == 1 or pushProposed)

  val noCancelOnceThePrOpens = recorded == Opening implies not(cancelled)

  val anEndedOpeningHasNoWorker = recorded == NoOpening implies not(working)

  val invariants = and {
    onePr,
    aHeldPushSendsNothing,
    aPrOpensFromAPushedBranch,
    aCancelledOpeningOpensNothing,
    anOpenedOpeningLeftItsPr,
    noCancelOnceThePrOpens,
    anEndedOpeningHasNoWorker,
  }

  run aRestartDuringThePushResumesItTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(daemonRestarts)
      .expect(recorded == Pushing and resumed and working and pushed)
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .then(prOpened)
      .then(reportArrives)
      .expect(ending == Opened and prs == 1 and invariants)

  run aRestartDuringTheOpeningFindsItsPrTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .then(prOpened)
      .then(daemonRestarts)
      .expect(recorded == Opening and prs == 1)
      .then(workerBegins)
      .then(prOpened)
      .then(reportArrives)
      .expect(ending == Opened and prs == 1 and invariants)

  run aWorkerLostAfterItsPrOpenedEndsTheOpeningTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .then(prOpened)
      .then(answeredWorkerLost)
      .expect(ending == Opened and prs == 1 and not(working) and invariants)

  run aWorkerLostDuringThePushIsReplacedTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(workerLost)
      .expect(recorded == Pushing and working and not(begun) and not(resumed))
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .then(prOpened)
      .then(reportArrives)
      .expect(ending == Opened and prs == 1 and invariants)

  run aWorkerLostAfterACancelEndsTheOpeningTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(cancel)
      .then(workerLost)
      .expect(ending == Cancelled and prs == 0 and not(working) and invariants)

  run aCancelDuringThePushOpensNoPrTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(cancel)
      .then(reportArrives)
      .expect(ending == Cancelled and pushed and prs == 0 and not(working) and invariants)

  run aCancelOnceThePrOpensLetsItFinishTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .then(cancel)
      .then(prOpened)
      .then(reportArrives)
      .expect(ending == Opened and prs == 1 and invariants)

  run aHeldPushIsProposedTest =
    init
      .then(beginWith(true))
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .expect(recorded == Opening and pushHeld and not(pushed))
      .then(prOpened)
      .then(reportArrives)
      .expect(ending == Opened and pushProposed and prs == 0 and invariants)
}
