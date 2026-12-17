// The actions model the decisions in `crates/shoal-links/src/revert/decide.rs`
// and the worker in `crates/shoal-workers/src/operations`.
module reverts {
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
  var knowsWorkspace: bool
  var cancelled: bool
  var failure: bool
  // Models `RevertRecord::resumed`.
  var resumed: bool
  var ending: Ending

  type Report = NoReport | Did | StepFailed

  var working: bool
  var report: Report
  var reportedAt: Recorded

  var revertsWithGit: bool
  var workspaces: int
  var commits: int
  var prs: int
  var done: bool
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

  // Models `start_revert`.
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

  // Models `shoal_git::revert::revert`.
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

  // Models `push_and_open`.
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

  // Models `decide::reported`.
  pure def nextAfter(at: Recorded, did: bool, isCancelled: bool, hasFailed: bool): (Recorded, Ending) =
    if (not(did)) {
      if (at == Asking) (NoRevert, Failed)
      else if (at == Creating or at == Preparing or at == Reverting) (Removing, NotEnded)
      else if (at == Opening) (NoRevert, Unopened)
      else (NoRevert, Opened)
    }
    else if (at == Asking) (NoRevert, Opened)
    else if (at == Creating) (if (isCancelled) Removing else Preparing, NotEnded)
    else if (at == Preparing) (Reverting, NotEnded)
    else if (at == Reverting) (Opening, NotEnded)
    else if (at == Opening) (Finishing, NotEnded)
    else if (at == Finishing) (NoRevert, Opened)
    else (NoRevert, if (hasFailed) Failed else Cancelled)

  // Models `decide::failed`.
  pure def failsBeforeTheCommit(at: Recorded, isCancelled: bool): bool =
    at == Preparing or at == Reverting or (at == Creating and not(isCancelled))

  // Models `step_revert`.
  action reportDecided = all {
    reportedAt == recorded,
    recorded' = nextAfter(recorded, report == Did, cancelled, failure)._1,
    ending' = nextAfter(recorded, report == Did, cancelled, failure)._2,
    knowsWorkspace' = (knowsWorkspace or recorded == Creating),
    failure' = (failure or (report == StepFailed and failsBeforeTheCommit(recorded, cancelled))),
    working' = (nextAfter(recorded, report == Did, cancelled, failure)._1 != NoRevert),
  }

  // Models `decide::reported_step`.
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

  // Models `cancel_revert` and `decide::cancelled`.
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

  // Models `decide::recover`.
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

  val ended = recorded == NoRevert and ending != NotEnded

  val oneWorkspace = workspaces <= 1

  val oneCommit = commits <= 1

  val onePr = prs <= 1

  val asksOnce = forgeRevertRequests <= 1

  val undoneLeavesNothing =
    (ended and (ending == Failed or ending == Cancelled)) implies workspaces == 0

  val anOpenedPrKeepsItsWorkspace = (revertsWithGit and prs > 0) implies workspaces == 1

  val unopenedKeepsTheCommit =
    (ended and ending == Unopened) implies (workspaces == 1 and commits == 1)

  val anEndedRevertHasNoWorker = recorded == NoRevert implies not(working)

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

  run aRestartWhileTheForgeRevertsEndsItTest =
    init
      .then(beginWith(false))
      .then(forgeReverts)
      .then(daemonRestarts)
      .expect(ending == Failed and forgeRevertRequests == 1 and not(working) and invariants)
}
