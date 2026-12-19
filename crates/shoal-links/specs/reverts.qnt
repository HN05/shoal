// A revert of a merged PR, as its operation records it and its decisions in
// `revert/decide.rs` carry it on, across its worker's reports, cancels,
// worker losses and daemon restarts. docs/design/forge.md (Reverts) describes the revert.
module reverts {
  // ---- What the store records

  type Recorded =
    | NoRevert
    | Asking
    | Creating
    | Preparing
    | Reverting
    | Opening
    | Finishing
    | Removing

  type Ending = NotEnded | Opened | Failed | Unopened | Cancelled

  var recorded: Recorded
  // The record names the workspace.
  var knowsWorkspace: bool
  var cancelled: bool
  // A step before the revert commit failed, so the workspace goes.
  var failure: bool
  // A restarted daemon carries the revert on.
  var resumed: bool
  var ending: Ending

  // ---- What the worker holds

  // What the worker did and has yet to report.
  type Report = NoReport | Did | StepFailed

  var working: bool
  var report: Report
  // The state whose step the report is about.
  var reportedAt: Recorded

  // ---- What is on disk and on the forge

  // The revert reverts with Git, not through the forge.
  var revertsWithGit: bool
  // The workspaces on the revert's branch.
  var workspaces: int
  var commits: int
  var prs: int
  var done: bool
  // The times Shoal asked the forge to revert.
  var forgeRevertRequests: int

  action init = all {
    recorded' = NoRevert,
    knowsWorkspace' = false,
    cancelled' = false,
    failure' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = false,
    report' = NoReport,
    reportedAt' = NoRevert,
    revertsWithGit' = false,
    workspaces' = 0,
    commits' = 0,
    prs' = 0,
    done' = false,
    forgeRevertRequests' = 0,
  }

  action unchangedRecord = all {
    recorded' = recorded,
    knowsWorkspace' = knowsWorkspace,
    cancelled' = cancelled,
    failure' = failure,
    resumed' = resumed,
    ending' = ending,
  }

  action unchangedWorld = all {
    workspaces' = workspaces,
    commits' = commits,
    prs' = prs,
    done' = done,
    forgeRevertRequests' = forgeRevertRequests,
  }

  // ---- The revert's start

  // `start_revert`: the revert is recorded before its worker starts. Once
  // one ends, the next is of another PR, on a branch of its own.
  action beginWith(withGit: bool): bool = all {
    recorded == NoRevert,
    revertsWithGit' = withGit,
    recorded' = if (withGit) Creating else Asking,
    working' = true,
    report' = NoReport,
    reportedAt' = NoRevert,
    knowsWorkspace' = false,
    cancelled' = false,
    failure' = false,
    resumed' = false,
    ending' = NotEnded,
    workspaces' = 0,
    commits' = 0,
    prs' = 0,
    done' = false,
    forgeRevertRequests' = 0,
  }

  action begin = {
    nondet withGit = oneOf(Set(true, false))
    beginWith(withGit)
  }

  // ---- The worker's steps

  // The worker takes the step the revert waits for, and holds its report.
  val mayTakeStep = working and report == NoReport and recorded != NoRevert

  action took(world: bool): bool = all {
    report' = Did,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    revertsWithGit' = revertsWithGit,
    world,
  }

  action forgeReverts = all {
    mayTakeStep,
    recorded == Asking,
    took(all {
      forgeRevertRequests' = forgeRevertRequests + 1,
      prs' = prs + 1,
      workspaces' = workspaces,
      commits' = commits,
      done' = done,
    }),
  }

  // The creation takes the ID the revert recorded when it began.
  action workspaceCreated = all {
    mayTakeStep,
    recorded == Creating,
    took(all {
      workspaces' = workspaces + 1,
      commits' = commits,
      prs' = prs,
      done' = done,
      forgeRevertRequests' = forgeRevertRequests,
    }),
  }

  action workspacePrepared = all {
    mayTakeStep,
    recorded == Preparing,
    took(unchangedWorld),
  }

  // `shoal_git::revert::revert` commits once: a repeat finds HEAD already
  // the revert commit on the start commit.
  action mergeReverted = all {
    mayTakeStep,
    recorded == Reverting,
    took(all {
      commits' = if (commits == 0) 1 else commits,
      workspaces' = workspaces,
      prs' = prs,
      done' = done,
      forgeRevertRequests' = forgeRevertRequests,
    }),
  }

  // `push_and_open` finds the workspace's open PR before it opens one.
  action prOpened = all {
    mayTakeStep,
    recorded == Opening,
    took(all {
      prs' = if (prs == 0) 1 else prs,
      workspaces' = workspaces,
      commits' = commits,
      done' = done,
      forgeRevertRequests' = forgeRevertRequests,
    }),
  }

  action workspaceFinished = all {
    mayTakeStep,
    recorded == Finishing,
    took(all {
      done' = true,
      workspaces' = workspaces,
      commits' = commits,
      prs' = prs,
      forgeRevertRequests' = forgeRevertRequests,
    }),
  }

  action workspaceRemoved = all {
    mayTakeStep,
    recorded == Removing,
    took(all {
      workspaces' = 0,
      commits' = commits,
      prs' = prs,
      done' = done,
      forgeRevertRequests' = forgeRevertRequests,
    }),
  }

  // The creation records the workspace, then fails, as when its
  // preparation cannot start.
  action creationFailsAfterRecording = all {
    mayTakeStep,
    recorded == Creating,
    report' = StepFailed,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    revertsWithGit' = revertsWithGit,
    workspaces' = workspaces + 1,
    commits' = commits,
    prs' = prs,
    done' = done,
    forgeRevertRequests' = forgeRevertRequests,
  }

  // A step fails before its effect. A failed removal, which ends the
  // revert with its workspace left, is the decisions' tests' to cover.
  action stepFails = all {
    mayTakeStep,
    recorded != Removing,
    report' = StepFailed,
    reportedAt' = recorded,
    unchangedRecord,
    working' = working,
    revertsWithGit' = revertsWithGit,
    unchangedWorld,
  }

  // ---- The decisions

  // What the report of the step of `at` that `did` or failed moves the
  // revert to, as `decide::reported` decides it.
  pure def nextAfter(at: Recorded, did: bool, isCancelled: bool, hasFailed: bool): (Recorded, Ending) =
    if (not(did)) {
      if (at == Asking) (NoRevert, Failed)
      // A failed creation may have recorded its workspace, which goes.
      else if (at == Creating or at == Preparing or at == Reverting) (Removing, NotEnded)
      else if (at == Opening) (NoRevert, Unopened)
      // Finishing: the PR opened, and only marking the workspace done
      // failed.
      else (NoRevert, Opened)
    }
    else if (at == Asking) (NoRevert, Opened)
    else if (at == Creating) (if (isCancelled) Removing else Preparing, NotEnded)
    else if (at == Preparing) (Reverting, NotEnded)
    else if (at == Reverting) (Opening, NotEnded)
    else if (at == Opening) (Finishing, NotEnded)
    else if (at == Finishing) (NoRevert, Opened)
    else (NoRevert, if (hasFailed) Failed else Cancelled)

  // Whether a failure of the step of `at` before the revert commit leaves
  // the reason its removal ends with; a cancel's removal ends cancelled.
  pure def failsBeforeTheCommit(at: Recorded, isCancelled: bool): bool =
    at == Preparing or at == Reverting or (at == Creating and not(isCancelled))

  // `step_revert`: the daemon records what the worker reported about the
  // step the revert waits for, and the worker ends with the revert.
  action reportDecided = all {
    reportedAt == recorded,
    recorded' = nextAfter(recorded, report == Did, cancelled, failure)._1,
    ending' = nextAfter(recorded, report == Did, cancelled, failure)._2,
    knowsWorkspace' = (knowsWorkspace or recorded == Creating),
    failure' = (failure or (report == StepFailed and failsBeforeTheCommit(recorded, cancelled))),
    working' = (nextAfter(recorded, report == Did, cancelled, failure)._1 != NoRevert),
  }

  // A report of a step the revert no longer waits for, as after a cancel,
  // changes nothing.
  action reportIgnored = all {
    reportedAt != recorded,
    recorded == Removing,
    unchangedRecordState,
    working' = working,
  }

  action reportArrives = all {
    working,
    report != NoReport,
    any { reportDecided, reportIgnored },
    report' = NoReport,
    reportedAt' = NoRevert,
    cancelled' = cancelled,
    resumed' = resumed,
    revertsWithGit' = revertsWithGit,
    unchangedWorld,
  }

  action unchangedRecordState = all {
    recorded' = recorded,
    ending' = ending,
    knowsWorkspace' = knowsWorkspace,
    failure' = failure,
  }

  // `cancel_revert`: before the PR starts to open, the revert undoes
  // itself once it knows its workspace; from then on, it finishes.
  action cancel = all {
    recorded != NoRevert,
    if (recorded == Preparing or recorded == Reverting) all {
      recorded' = Removing,
      cancelled' = true,
    } else if (recorded == Creating) all {
      recorded' = recorded,
      cancelled' = true,
    } else all {
      recorded' = recorded,
      cancelled' = cancelled,
    },
    knowsWorkspace' = knowsWorkspace,
    failure' = failure,
    resumed' = resumed,
    ending' = ending,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    revertsWithGit' = revertsWithGit,
    unchangedWorld,
  }

  // A lost worker leaves the caller connected. A restarted daemon
  // knows only the record and what it finds on disk and on the forge.
  action recover(restart: bool): bool = all {
    recorded != NoRevert,
    if (recorded == Asking) all {
      recorded' = NoRevert,
      ending' = Failed,
      knowsWorkspace' = knowsWorkspace,
      working' = false,
    } else if (recorded == Creating and cancelled and workspaces == 0) all {
      recorded' = NoRevert,
      ending' = Cancelled,
      knowsWorkspace' = false,
      working' = false,
    } else if (recorded == Creating and workspaces > 0) all {
      recorded' = if (cancelled) Removing else Preparing,
      ending' = ending,
      knowsWorkspace' = true,
      working' = true,
    } else if (recorded == Opening and not(restart) and report == Did) all {
      recorded' = Finishing,
      ending' = ending,
      knowsWorkspace' = true,
      working' = true,
    } else all {
      recorded' = recorded,
      ending' = ending,
      knowsWorkspace' = knowsWorkspace,
      working' = true,
    },
    resumed' = (resumed or restart),
    report' = NoReport,
    reportedAt' = NoRevert,
    cancelled' = cancelled,
    failure' = failure,
    revertsWithGit' = revertsWithGit,
    unchangedWorld,
  }

  action daemonRestarts = recover(true)
  action workerLost = recover(false)

  action step = any {
    begin,
    forgeReverts,
    workspaceCreated,
    creationFailsAfterRecording,
    workspacePrepared,
    mergeReverted,
    prOpened,
    workspaceFinished,
    workspaceRemoved,
    stepFails,
    reportArrives,
    cancel,
    daemonRestarts,
    workerLost,
  }

  // ---- Invariants

  val ended = recorded == NoRevert and ending != NotEnded

  // The revert makes one workspace, however often its creation runs.
  val oneWorkspace = workspaces <= 1

  val oneCommit = commits <= 1

  // A publication is a PR or a proposal.
  val onePr = prs <= 1

  // It asks the forge once: a restart while the forge answers ends it.
  val asksOnce = forgeRevertRequests <= 1

  // A revert that failed or was cancelled leaves no workspace behind.
  val undoneLeavesNothing =
    (ended and (ending == Failed or ending == Cancelled)) implies workspaces == 0

  // The workspace of an opened PR stays.
  val anOpenedPrKeepsItsWorkspace = (revertsWithGit and prs > 0) implies workspaces == 1

  // A PR that failed to open leaves the workspace with its commit.
  val unopenedKeepsTheCommit =
    (ended and ending == Unopened) implies (workspaces == 1 and commits == 1)

  val anEndedRevertHasNoWorker = recorded == NoRevert implies not(working)

  // Past its creation, the revert's record names its workspace.
  val theRecordKnowsItsWorkspace =
    (recorded != NoRevert and recorded != Asking and recorded != Creating)
      implies knowsWorkspace

  val invariants = and {
    oneWorkspace,
    oneCommit,
    onePr,
    asksOnce,
    undoneLeavesNothing,
    anOpenedPrKeepsItsWorkspace,
    unopenedKeepsTheCommit,
    anEndedRevertHasNoWorker,
    theRecordKnowsItsWorkspace,
  }

  // ---- Scenarios

  // A restart after the creation made the workspace, before the worker
  // reported it, takes that workspace on instead of making a second one.
  run aCutOffCreationKeepsItsWorkspaceTest =
    init
      .then(beginWith(true))
      .then(workspaceCreated)
      .then(daemonRestarts)
      .expect(recorded == Preparing and knowsWorkspace and workspaces == 1)
      .then(workspacePrepared)
      .then(reportArrives)
      .then(mergeReverted)
      .then(reportArrives)
      .then(prOpened)
      .then(reportArrives)
      .then(workspaceFinished)
      .then(reportArrives)
      .expect(ending == Opened and workspaces == 1 and prs == 1 and done and invariants)

  // A cancel after the commit, before the PR starts to open, removes the
  // workspace with its commit.
  run aCancelBeforeTheOpeningRemovesTheCommitTest =
    init
      .then(beginWith(true))
      .then(workspaceCreated)
      .then(reportArrives)
      .then(workspacePrepared)
      .then(reportArrives)
      .then(mergeReverted)
      .then(cancel)
      .then(reportArrives)
      .expect(recorded == Removing and commits == 1)
      .then(workspaceRemoved)
      .then(reportArrives)
      .expect(ending == Cancelled and workspaces == 0 and prs == 0 and invariants)

  run aLostWorkerKeepsTheCallerAndPublicationTest =
    init.then(beginWith(true)).then(workerLost)
      .then(workspaceCreated).then(workerLost)
      .then(workspacePrepared).then(reportArrives)
      .then(mergeReverted).then(workerLost).then(mergeReverted).then(reportArrives)
      .then(prOpened).then(workerLost).then(cancel).then(workerLost)
      .expect(recorded == Finishing and not(resumed))
      .then(workspaceFinished).then(reportArrives)
      .expect(ending == Opened and prs == 1 and commits == 1 and done and invariants)

  run aLostWorkerDoesNotCreateACancelledWorkspaceTest =
    init.then(beginWith(true)).then(cancel).then(workerLost)
      .expect(ending == Cancelled and workspaces == 0 and invariants)

  // A restart while the forge reverts ends the revert without asking again.
  run aRestartWhileTheForgeRevertsEndsItTest =
    init
      .then(beginWith(false))
      .then(forgeReverts)
      .then(daemonRestarts)
      .expect(ending == Failed and forgeRevertRequests == 1 and not(working) and invariants)
}
