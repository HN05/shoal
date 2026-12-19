// `shoal pr open`'s push and PR opening, as its operation records it and its
// decisions in `pull_opening/decide.rs` carry it on, across its worker's
// reports, cancels, lost workers and daemon restarts. docs/design/links.md
// (The recorded opening) describes the opening.
module pull_openings {
  // ---- What the store records

  type Recorded = NoOpening | Pushing | Opening

  type Ending = NotEnded | Opened | Failed | Cancelled

  var recorded: Recorded
  // The push step found the push held for the user's approval.
  var pushHeld: bool
  var cancelled: bool
  // A restarted daemon carries the opening on.
  var resumed: bool
  var ending: Ending

  // ---- What the worker holds

  // What the worker did and has yet to report.
  type Report = NoReport | Did | StepFailed

  // A worker carries the opening out. A restart ends it.
  var working: bool
  // The worker asked for its first step.
  var begun: bool
  var report: Report
  // The state whose step the report is about.
  var reportedAt: Recorded

  // ---- What is on the remote and on the forge

  // The `push` permission holds the branch's push for the user.
  var pushNeedsApproval: bool
  // The branch is on its remote.
  var pushed: bool
  var prs: int
  // The push waits for the user as an approval request.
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

  // ---- The opening's start

  // `start_pull_opening`: the opening is recorded before its worker
  // starts. Once one ends, the next is of another branch.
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

  // ---- The worker's steps

  // A cancel recorded before the PR starts to open ends the opening with
  // the worker's next word, as `decide::reported` decides it.
  val endsCancelled = recorded == Pushing and cancelled

  // The worker asks for its first step.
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

  // The worker takes the step the opening waits for, and holds its report.
  val mayTakeStep = working and begun and report == NoReport and recorded != NoOpening

  action took(world: bool): bool = all {
    report' = Did,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    begun' = begun,
    world,
  }

  // `push_unless_held`: a push of what the remote has changes nothing, and
  // a held push sends nothing.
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

  // `open_pull` finds the branch's open PR before it opens one, and
  // proposes a held push in its place.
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

  // A step fails before its effect, as a check that refuses the PR does.
  action stepFails = all {
    mayTakeStep,
    report' = StepFailed,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    begun' = begun,
    unchangedWorld,
  }

  // ---- The decisions

  // What the report of the step of `at` that `did` or failed moves the
  // opening to, as `decide::reported` decides it.
  pure def nextAfter(at: Recorded, did: bool, isCancelled: bool): (Recorded, Ending) =
    if (at == Pushing and isCancelled) (NoOpening, Cancelled)
    else if (not(did)) (NoOpening, Failed)
    else if (at == Pushing) (Opening, NotEnded)
    else (NoOpening, Opened)

  // `step_pull_opening`: the daemon records what the worker reported
  // about the step the opening waits for, and the worker ends with the
  // opening.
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

  // `cancel_pull_opening`: before the PR starts to open, a cancel is
  // recorded for the worker's next word to end the opening; from then on,
  // the opening finishes.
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

  // The daemon restarts, which ends the worker and what it held.
  // `decide::restarted` resumes the opening with a new worker, which takes
  // the cut-off step again, and ends an opening a cancel reached.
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

  // The worker exits without ending the opening, as one that is killed,
  // and the registry replaces it. `decide::recover` ends an opening a
  // cancel reached, and one whose PR the daemon opened for the lost worker,
  // which is the answer the daemon `kept`. The replacement takes any other
  // cut-off step again.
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

  // The daemon keeps its answer to the request that opened the PR, which
  // the worker has yet to report.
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

  // ---- Invariants

  val ended = recorded == NoOpening and ending != NotEnded

  // It opens one PR, however often its opening runs.
  val onePr = prs <= 1

  // A held push sends nothing: the user's approval pushes it.
  val aHeldPushSendsNothing = pushNeedsApproval implies not(pushed)

  // A PR opens only once its branch is on the remote.
  val aPrOpensFromAPushedBranch = prs > 0 implies pushed

  // An opening a cancel ended opened and proposed nothing.
  val aCancelledOpeningOpensNothing =
    (ended and ending == Cancelled) implies (prs == 0 and not(pushProposed))

  // An opening that ends as opened left a PR or a proposal.
  val anOpenedOpeningLeftItsPr = (ended and ending == Opened) implies (prs == 1 or pushProposed)

  // Once the PR starts to open, no cancel is recorded.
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

  // ---- Scenarios

  // A restart after the push reached the remote, before the worker
  // reported it, pushes again and opens one PR.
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

  // A restart after the PR opened, before the worker reported it, finds
  // that PR instead of opening a second one.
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

  // A worker lost after the PR opened, before it reported the PR, ends
  // the opening with the answer the daemon kept.
  run aWorkerLostAfterItsPrOpenedEndsTheOpeningTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(reportArrives)
      .then(prOpened)
      .then(answeredWorkerLost)
      .expect(ending == Opened and prs == 1 and not(working) and invariants)

  // A worker lost during the push is replaced, and its replacement pushes
  // again and opens one PR.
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

  // A cancel that interrupts the push ends the opening once its worker is
  // lost, without a replacement.
  run aWorkerLostAfterACancelEndsTheOpeningTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(cancel)
      .then(workerLost)
      .expect(ending == Cancelled and prs == 0 and not(working) and invariants)

  // A cancel during the push ends the opening without a PR, and leaves
  // the pushed branch.
  run aCancelDuringThePushOpensNoPrTest =
    init
      .then(beginWith(false))
      .then(workerBegins)
      .then(branchPushed)
      .then(cancel)
      .then(reportArrives)
      .expect(ending == Cancelled and pushed and prs == 0 and not(working) and invariants)

  // A cancel once the PR starts to open lets the opening finish.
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

  // A held push is proposed for the user instead of sent.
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
