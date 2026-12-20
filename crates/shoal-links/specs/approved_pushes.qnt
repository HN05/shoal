// The actions model the decisions in
// `crates/shoal-links/src/approved_push/decide.rs`, the daemon's decision
// of the request in `crates/shoal-links/src/approved_push/deciding.rs` and
// the worker in `crates/shoal-workers/src/operations/push.rs`.
module approved_pushes {
  type Recorded = NoPush | Pushing | Deciding

  pure val MAX_ATTEMPTS = 3

  type Ending = NotEnded | Decided | Failed | Cancelled

  var recorded: Recorded
  // Models `ApprovedPushRecord::cancelled`.
  var cancelled: bool
  var ending: Ending

  // Models `ApprovalRequest::operation`.
  var requestPushing: bool
  var requestApproved: bool

  // The worker attempt the record names. Each replacement and each worker
  // a restarted daemon starts takes the next one.
  var attempt: int
  var working: bool
  var begun: bool
  // Whether the action the worker took is `ApprovedPushAction::Check`.
  var checking: bool

  type Report = NoReport | Pushed | Unpushed | StepFailed

  // A report the worker of attempt `reportFrom` sent, which reaches the
  // daemon later, after a loss or a restart too.
  var report: Report
  var reportFrom: int

  // What the approved destination has on the remote: what the approval
  // saw, the approved commit, or what someone else pushed since.
  type Remote = Seen | Approved | Moved

  var remote: Remote
  var approvedLanded: bool

  action init = all {
    recorded' = NoPush,
    cancelled' = false,
    ending' = NotEnded,
    requestPushing' = false,
    requestApproved' = false,
    attempt' = 0,
    working' = false,
    begun' = false,
    checking' = false,
    report' = NoReport,
    reportFrom' = 0,
    remote' = Seen,
    approvedLanded' = false,
  }

  action unchangedRequest = all {
    requestPushing' = requestPushing,
    requestApproved' = requestApproved,
  }

  action unchangedRemote = all {
    remote' = remote,
    approvedLanded' = approvedLanded,
  }

  action unchangedWorker = all {
    attempt' = attempt,
    working' = working,
    begun' = begun,
    checking' = checking,
  }

  // Models `start_approved_push`, which records the push and names its
  // operation on the request.
  action begin = all {
    recorded == NoPush,
    ending == NotEnded,
    recorded' = Pushing,
    cancelled' = false,
    ending' = NotEnded,
    requestPushing' = true,
    requestApproved' = false,
    attempt' = 1,
    working' = true,
    begun' = false,
    checking' = false,
    report' = NoReport,
    reportFrom' = 0,
    unchangedRemote,
  }

  // Models `decide::step` for the worker's first report.
  action workerBegins = all {
    working,
    not(begun),
    recorded != NoPush,
    begun' = true,
    checking' = (recorded == Pushing and cancelled),
    attempt' = attempt,
    working' = working,
    recorded' = recorded,
    cancelled' = cancelled,
    ending' = ending,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRequest,
    unchangedRemote,
  }

  val mayTakeStep = all {
    working,
    begun,
    recorded == Pushing,
    report == NoReport or reportFrom != attempt,
  }

  action reports(sent: Report): bool = all {
    report' = sent,
    reportFrom' = attempt,
    recorded' = recorded,
    cancelled' = cancelled,
    ending' = ending,
    unchangedRequest,
    unchangedWorker,
  }

  // Models `push_unless_landed`: a push of the approved commit lands where
  // the remote still has what the approval saw, and changes nothing where
  // the remote has it already. Whatever the push did, the worker reports
  // what the remote has.
  action workerPushes = all {
    mayTakeStep,
    not(checking),
    if (remote == Moved) all {
      reports(StepFailed),
      unchangedRemote,
    } else all {
      reports(Pushed),
      remote' = Approved,
      approvedLanded' = true,
    },
  }

  // Models `checked`.
  action workerChecks = all {
    mayTakeStep,
    checking,
    reports(if (remote == Approved) Pushed else Unpushed),
    unchangedRemote,
  }

  // A step that fails before it reads the remote, as when the worktree no
  // longer verifies.
  action stepFails = all {
    mayTakeStep,
    reports(StepFailed),
    unchangedRemote,
  }

  // Models `decide::reported` and `operation::settle_request`.
  pure def afterReport(at: Recorded, sent: Report, isCancelled: bool): (Recorded, Ending) =
    if (sent == Pushed) (Deciding, NotEnded)
    else if (sent == Unpushed and isCancelled) (NoPush, Cancelled)
    else (NoPush, Failed)

  // Models `step_approved_push`, whose binding takes only the reports of
  // the attempt the record names.
  action reportArrives = all {
    working,
    report != NoReport,
    reportFrom == attempt,
    recorded == Pushing,
    val after = afterReport(recorded, report, cancelled)
    all {
      recorded' = after._1,
      ending' = after._2,
      requestPushing' = (after._1 != NoPush),
      requestApproved' = requestApproved,
      working' = (after._1 != NoPush),
      begun' = (after._1 != NoPush and begun),
      checking' = checking,
      attempt' = attempt,
    },
    report' = NoReport,
    reportFrom' = 0,
    cancelled' = cancelled,
    unchangedRemote,
  }

  // Models the binding's refusal of a replaced attempt's report.
  action staleReportArrives = all {
    report != NoReport,
    reportFrom != attempt,
    report' = NoReport,
    reportFrom' = 0,
    recorded' = recorded,
    cancelled' = cancelled,
    ending' = ending,
    unchangedRequest,
    unchangedWorker,
    unchangedRemote,
  }

  // Models `decide_pushed_request` for an approval it decides.
  action daemonDecides = all {
    recorded == Deciding,
    working,
    begun,
    recorded' = NoPush,
    ending' = Decided,
    requestPushing' = false,
    requestApproved' = true,
    working' = false,
    begun' = false,
    checking' = checking,
    attempt' = attempt,
    cancelled' = cancelled,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRemote,
  }

  // Models `decide_pushed_request` for a decision that fails, as when the
  // proposed PR does not open.
  action decisionFails = all {
    recorded == Deciding,
    working,
    begun,
    recorded' = NoPush,
    ending' = Failed,
    requestPushing' = false,
    requestApproved' = false,
    working' = false,
    begun' = false,
    checking' = checking,
    attempt' = attempt,
    cancelled' = cancelled,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRemote,
  }

  // Models `cancel_approved_push` and `decide::cancelled`. The interrupt
  // may still find the worker's push on its way, so the push it started
  // may land.
  action cancel = all {
    recorded != NoPush,
    not(cancelled),
    cancelled' = (recorded == Pushing),
    recorded' = recorded,
    ending' = ending,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRequest,
    unchangedWorker,
    unchangedRemote,
  }

  // Models `Event::Lost`: the registry starts the next attempt once the
  // lost worker exited, whose report may still arrive.
  // A bound on the attempts keeps traces short enough to reach the end of
  // the push.
  val mayReplace = attempt < MAX_ATTEMPTS

  action workerLost = all {
    recorded != NoPush,
    working,
    mayReplace,
    attempt' = attempt + 1,
    begun' = false,
    checking' = false,
    working' = true,
    recorded' = recorded,
    cancelled' = cancelled,
    ending' = ending,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRequest,
    unchangedRemote,
  }

  // Models `Event::Restarted` and `resume_approved_pushes`.
  action daemonRestarts = all {
    recorded != NoPush,
    mayReplace,
    attempt' = attempt + 1,
    begun' = false,
    checking' = false,
    working' = true,
    recorded' = recorded,
    cancelled' = cancelled,
    ending' = ending,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRequest,
    unchangedRemote,
  }

  // Someone else pushes to the approved destination.
  action remoteMoves = all {
    recorded != NoPush,
    remote != Moved,
    remote' = Moved,
    approvedLanded' = approvedLanded,
    recorded' = recorded,
    cancelled' = cancelled,
    ending' = ending,
    report' = report,
    reportFrom' = reportFrom,
    unchangedRequest,
    unchangedWorker,
  }

  action step = any {
    begin,
    workerBegins,
    workerPushes,
    workerChecks,
    stepFails,
    reportArrives,
    staleReportArrives,
    daemonDecides,
    decisionFails,
    cancel,
    workerLost,
    daemonRestarts,
    remoteMoves,
  }

  val ended = recorded == NoPush and ending != NotEnded

  val anApprovalDecidesOnlyAPushThatLanded = requestApproved implies approvedLanded

  val aDecidingPushLanded = recorded == Deciding implies approvedLanded

  val theRequestNamesThePushWhileItIsRecorded = requestPushing == (recorded != NoPush)

  val onlyADecidedPushApprovesItsRequest = requestApproved == (ending == Decided)

  val anEndedPushHasNoWorker = recorded == NoPush implies not(working)

  val aCheckingWorkerFollowsACancel = checking implies cancelled

  val aCancelledPushIsNotOnItsRemote = ending == Cancelled implies remote != Approved

  val invariants = and {
    anApprovalDecidesOnlyAPushThatLanded,
    aDecidingPushLanded,
    theRequestNamesThePushWhileItIsRecorded,
    onlyADecidedPushApprovesItsRequest,
    anEndedPushHasNoWorker,
    aCheckingWorkerFollowsACancel,
    aCancelledPushIsNotOnItsRemote,
  }

  run anApprovedPushLandsAndDecidesItsRequestTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(workerPushes)
      .then(reportArrives)
      .expect(recorded == Deciding and approvedLanded)
      .then(daemonDecides)
      .expect(ending == Decided and requestApproved and not(requestPushing) and invariants)

  run aLostReportAfterThePushLandedDecidesWithoutPushingAgainTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(workerPushes)
      .then(workerLost)
      .expect(recorded == Pushing and remote == Approved and report == Pushed)
      .then(staleReportArrives)
      .expect(recorded == Pushing and report == NoReport)
      .then(workerBegins)
      .then(workerPushes)
      .then(reportArrives)
      .then(daemonDecides)
      .expect(ending == Decided and attempt == 2 and invariants)

  run aLateReportOfAReplacedWorkerChangesNothingTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(stepFails)
      .then(workerLost)
      .then(staleReportArrives)
      .expect(recorded == Pushing and ending == NotEnded and report == NoReport)
      .then(workerBegins)
      .then(workerPushes)
      .then(reportArrives)
      .expect(recorded == Deciding and invariants)

  run aRestartAfterTheRemoteAcceptedThePushDecidesTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(workerPushes)
      .then(daemonRestarts)
      .then(workerBegins)
      .then(workerPushes)
      .then(reportArrives)
      .then(daemonDecides)
      .expect(ending == Decided and invariants)

  run aRestartWhileDecidingDecidesOnceTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(workerPushes)
      .then(reportArrives)
      .then(daemonRestarts)
      .expect(recorded == Deciding and working and not(begun))
      .then(workerBegins)
      .then(daemonDecides)
      .expect(ending == Decided and invariants)

  run aFailedCheckAfterACancelFailsAndReleasesTheRequestTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(cancel)
      .then(stepFails)
      .then(reportArrives)
      .expect(ending == Failed and not(requestPushing) and invariants)

  run aCancelAfterThePushLandedStillDecidesTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(workerPushes)
      .then(cancel)
      .then(reportArrives)
      .then(daemonDecides)
      .expect(ending == Decided and invariants)

  run aLostCancelledWorkerSPushIsFoundByTheCheckTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(workerPushes)
      .then(cancel)
      .then(workerLost)
      .then(staleReportArrives)
      .then(workerBegins)
      .expect(checking)
      .then(workerChecks)
      .then(reportArrives)
      .then(daemonDecides)
      .expect(ending == Decided and invariants)

  run aLostCancelledWorkerWithoutAPushEndsCancelledTest =
    init
      .then(begin)
      .then(workerBegins)
      .then(cancel)
      .then(workerLost)
      .then(workerBegins)
      .then(workerChecks)
      .then(reportArrives)
      .expect(ending == Cancelled and remote == Seen and invariants)

  run aMovedRemoteFailsThePushTest =
    init
      .then(begin)
      .then(remoteMoves)
      .then(workerBegins)
      .then(workerPushes)
      .then(reportArrives)
      .expect(ending == Failed and not(approvedLanded) and not(requestPushing) and invariants)
}
