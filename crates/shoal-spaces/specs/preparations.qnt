module preparations {

  type Recorded =
    | NoPreparation
    | Starting
    | Creating
    | SettingUp
    | Linking
    | RunningHook
    | Queuing
    | Deferring

  type Ending = NotEnded | Prepared | Failed | Removed

  type Removal = NoRemoval | Reserved | Deleted

  type Plan = {
    setup: bool,
    links: bool,
    hook: bool,
    queues: bool,
    waits: bool,
  }

  var recorded: Recorded
  var plan: Plan
  var cancelled: bool
  var failure: bool
  var resumed: bool
  var ending: Ending

  type Report = NoReport | Began | Did | StepFailed

  var working: bool
  var report: Report
  var reportedAt: Recorded
  var stale: Report

  var pending: bool
  var ready: bool
  var linked: bool
  var hooks: int
  var queued: int
  var deferred: bool
  var gone: bool
  var removal: Removal

  var faults: int

  action init = all {
    recorded' = NoPreparation,
    plan' = { setup: false, links: false, hook: false, queues: false, waits: false },
    cancelled' = false,
    failure' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = false,
    report' = NoReport,
    reportedAt' = NoPreparation,
    stale' = NoReport,
    pending' = false,
    ready' = false,
    linked' = false,
    hooks' = 0,
    queued' = 0,
    deferred' = false,
    gone' = false,
    removal' = NoRemoval,
    faults' = 0,
  }

  action unchangedRecord = all {
    recorded' = recorded,
    plan' = plan,
    cancelled' = cancelled,
    failure' = failure,
    resumed' = resumed,
    ending' = ending,
  }

  action unchangedWorld = all {
    pending' = pending,
    ready' = ready,
    linked' = linked,
    hooks' = hooks,
    queued' = queued,
    deferred' = deferred,
  }

  // Models `start_preparation`.
  action beginWith(asked: Plan, isPending: bool, isReady: bool): bool = all {
    recorded == NoPreparation,
    not(isPending and isReady),
    recorded' = Starting,
    plan' = asked,
    cancelled' = false,
    failure' = false,
    resumed' = false,
    ending' = NotEnded,
    working' = true,
    report' = Began,
    reportedAt' = NoPreparation,
    stale' = NoReport,
    pending' = isPending,
    ready' = isReady,
    linked' = false,
    hooks' = 0,
    queued' = 0,
    deferred' = false,
    gone' = false,
    removal' = NoRemoval,
    faults' = 3,
  }

  action begin = {
    nondet setup = oneOf(Set(true, false))
    nondet links = oneOf(Set(true, false))
    nondet hook = oneOf(Set(true, false))
    nondet queues = oneOf(Set(true, false))
    nondet waits = oneOf(Set(true, false))
    nondet isPending = oneOf(Set(true, false))
    nondet isReady = oneOf(Set(true, false))
    beginWith(
      { setup: setup, links: links, hook: hook, queues: queues, waits: waits },
      isPending,
      isReady
    )
  }

  val mayReportStep =
    working and report == NoReport and recorded != NoPreparation and recorded != Starting

  val mayTakeStep = mayReportStep and not(gone)

  action took(world: bool): bool = all {
    report' = Did,
    reportedAt' = recorded,
    stale' = stale,
    unchangedRecord,
    working' = working,
    gone' = gone,
    removal' = removal,
    faults' = faults,
    world,
  }

  action worktreeCreatedBeing(readyAtOnce: bool): bool = all {
    mayTakeStep,
    recorded == Creating,
    took(all {
      pending' = false,
      ready' = if (pending) readyAtOnce else ready,
      linked' = linked,
      hooks' = hooks,
      queued' = queued,
      deferred' = deferred,
    }),
  }

  action worktreeCreated = {
    nondet readyAtOnce = oneOf(Set(true, false))
    worktreeCreatedBeing(readyAtOnce)
  }

  action workspaceSetUp = all {
    mayTakeStep,
    recorded == SettingUp,
    took(all {
      ready' = true,
      pending' = pending,
      linked' = linked,
      hooks' = hooks,
      queued' = queued,
      deferred' = deferred,
    }),
  }

  action prLinked = all {
    mayTakeStep,
    recorded == Linking,
    took(all {
      linked' = true,
      pending' = pending,
      ready' = ready,
      hooks' = hooks,
      queued' = queued,
      deferred' = deferred,
    }),
  }

  action hookRan = all {
    mayTakeStep,
    recorded == RunningHook,
    took(all {
      hooks' = hooks + 1,
      pending' = pending,
      ready' = ready,
      linked' = linked,
      queued' = queued,
      deferred' = deferred,
    }),
  }

  action agentQueued = all {
    mayTakeStep,
    recorded == Queuing,
    took(all {
      queued' = queued + 1,
      pending' = pending,
      ready' = ready,
      linked' = linked,
      hooks' = hooks,
      deferred' = deferred,
    }),
  }

  action agentDeferred = all {
    mayTakeStep,
    recorded == Deferring,
    took(all {
      deferred' = true,
      pending' = pending,
      ready' = ready,
      linked' = linked,
      hooks' = hooks,
      queued' = queued,
    }),
  }

  action stepFails = all {
    mayReportStep,
    faults > 0 or gone or removal != NoRemoval,
    faults' = if (gone or removal != NoRemoval) faults else faults - 1,
    report' = StepFailed,
    reportedAt' = recorded,
    stale' = stale,
    unchangedRecord,
    working' = working,
    gone' = gone,
    removal' = removal,
    unchangedWorld,
  }

  action workspaceGoes = all {
    recorded != NoPreparation,
    not(gone),
    faults > 0,
    faults' = faults - 1,
    gone' = true,
    removal' = removal,
    unchangedRecord,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    stale' = stale,
    unchangedWorld,
  }

  // Models `reserve_space`, which a removal's later checks can still refuse.
  action removalReserves = all {
    recorded != NoPreparation,
    removal == NoRemoval,
    faults > 0,
    faults' = faults - 1,
    removal' = Reserved,
    unchangedRecord,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    stale' = stale,
    gone' = gone,
    unchangedWorld,
  }

  action removalGivesUp = all {
    removal == Reserved,
    removal' = NoRemoval,
    unchangedRecord,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    stale' = stale,
    gone' = gone,
    faults' = faults,
    unchangedWorld,
  }

  // The preparation's record goes with the space's. Its worker's next report
  // is refused, and the recovery of the worker, models `decide::unrecorded`,
  // ends the preparation.
  action removalDeletes = all {
    removal == Reserved,
    removal' = Deleted,
    recorded' = NoPreparation,
    ending' = if (recorded != NoPreparation) Removed else ending,
    working' = false,
    report' = NoReport,
    reportedAt' = NoPreparation,
    stale' = stale,
    plan' = plan,
    cancelled' = cancelled,
    failure' = failure,
    resumed' = resumed,
    gone' = gone,
    faults' = faults,
    unchangedWorld,
  }

  pure def rank(at: Recorded): int =
    if (at == Creating) 0
    else if (at == SettingUp) 1
    else if (at == Linking) 2
    else if (at == RunningHook) 3
    else 4

  // Models `decide::takes`.
  pure def nextFrom(from: int, asked: Plan, isPending: bool, createdReady: bool): Recorded =
    if (from <= 0 and isPending) Creating
    else if (from <= 1 and asked.setup and not(createdReady)) SettingUp
    else if (from <= 2 and asked.links) Linking
    else if (from <= 3 and asked.hook) RunningHook
    else if (from <= 4 and asked.queues) Queuing
    else NoPreparation

  // Models `decide::stopped`.
  pure def stoppedAt(at: Recorded, asked: Plan): (Recorded, Ending) =
    if ((at == Creating or at == SettingUp) and (asked.queues or asked.waits))
      (Deferring, NotEnded)
    else (NoPreparation, Failed)

  // Models `decide::advanced`.
  pure def advancedTo(onto: Recorded, asked: Plan, isCancelled: bool): (Recorded, Ending) =
    if (onto == NoPreparation) (NoPreparation, Prepared)
    else if (isCancelled) stoppedAt(onto, asked)
    else (onto, NotEnded)

  // Models `decide::reported`.
  pure def nextAfter(
    at: Recorded, said: Report, asked: Plan, isCancelled: bool, isPending: bool, isReady: bool
  ): (Recorded, Ending) =
    if (said == Began)
      (if (at == Starting) advancedTo(nextFrom(0, asked, isPending, false), asked, isCancelled)
      else (at, NotEnded))
    else if (at == Deferring) (NoPreparation, Failed)
    else if (said == StepFailed) stoppedAt(at, asked)
    else if (at == Queuing) (NoPreparation, Prepared)
    else advancedTo(
      nextFrom(rank(at) + 1, asked, false, at == Creating and isReady), asked, isCancelled
    )

  // Models `decide::recovered`.
  pure def recoveredTo(
    at: Recorded, asked: Plan, isCancelled: bool, agentTaken: bool
  ): (Recorded, Ending) =
    if (at == Queuing and agentTaken) (NoPreparation, Prepared)
    else if (
      isCancelled and (at == Creating or at == SettingUp or at == Linking or at == RunningHook)
    ) stoppedAt(at, asked)
    else (at, NotEnded)

  // Models `step_preparation`.
  action reportArrives = {
    val decided =
      if (gone) (NoPreparation, Failed)
      else nextAfter(recorded, report, plan, cancelled, pending, ready)
    all {
      working,
      removal != Reserved,
      report != NoReport,
      report == Began or reportedAt == recorded,
      recorded' = decided._1,
      ending' = decided._2,
      failure' = (failure or (decided._1 == Deferring and recorded != Deferring)),
      working' = (decided._1 != NoPreparation),
      report' = NoReport,
      reportedAt' = NoPreparation,
      stale' = stale,
      plan' = plan,
      cancelled' = cancelled,
      resumed' = resumed,
      gone' = gone,
      removal' = removal,
      faults' = faults,
      unchangedWorld,
    }
  }

  // Models `operation::report`.
  action staleReportArrives = all {
    stale != NoReport,
    stale' = NoReport,
    unchangedRecord,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    gone' = gone,
    removal' = removal,
    faults' = faults,
    unchangedWorld,
  }

  // Models `decide`.
  action endsGone = all {
    recorded' = NoPreparation,
    ending' = Failed,
    working' = false,
    report' = NoReport,
    reportedAt' = NoPreparation,
    plan' = plan,
    cancelled' = cancelled,
    failure' = failure,
    resumed' = resumed,
    gone' = gone,
    unchangedWorld,
  }

  action recoversAs(isResumed: bool): bool = {
    val decided = recoveredTo(recorded, plan, cancelled, queued > 0)
    all {
      recorded' = decided._1,
      ending' = decided._2,
      failure' = (failure or (decided._1 == Deferring and recorded != Deferring)),
      resumed' = isResumed,
      working' = (decided._1 != NoPreparation),
      report' = if (decided._1 != NoPreparation) Began else NoReport,
      reportedAt' = NoPreparation,
      plan' = plan,
      cancelled' = cancelled,
      gone' = gone,
      unchangedWorld,
    }
  }

  // Models `cancel_preparation`, which waits for no removal.
  action cancel = all {
    recorded != NoPreparation,
    faults > 0,
    faults' = faults - 1,
    stale' = stale,
    removal' = removal,
    if (gone) endsGone else all {
      cancelled' = (cancelled or (recorded != Queuing and recorded != Deferring)),
      recorded' = recorded,
      plan' = plan,
      failure' = failure,
      resumed' = resumed,
      ending' = ending,
      working' = working,
      report' = report,
      reportedAt' = reportedAt,
      gone' = gone,
      unchangedWorld,
    },
  }

  // Models `resume_preparations`.
  action daemonRestarts = all {
    recorded != NoPreparation,
    faults > 0,
    faults' = faults - 1,
    stale' = if (working) report else stale,
    // The removal goes with the daemon, which recovers it on its own.
    removal' = if (removal == Reserved) NoRemoval else removal,
    if (gone) endsGone else recoversAs(true),
  }

  action workerLost = all {
    recorded != NoPreparation,
    working,
    faults > 0,
    faults' = faults - 1,
    working' = false,
    stale' = report,
    report' = NoReport,
    reportedAt' = NoPreparation,
    unchangedRecord,
    gone' = gone,
    removal' = removal,
    unchangedWorld,
  }

  // Models `PreparationOwner::recover`.
  action workerReplaced = all {
    recorded != NoPreparation,
    not(working),
    removal != Reserved,
    faults' = faults,
    stale' = stale,
    removal' = removal,
    if (gone) endsGone else recoversAs(resumed),
  }

  action step = any {
    begin,
    worktreeCreated,
    workspaceSetUp,
    prLinked,
    hookRan,
    agentQueued,
    agentDeferred,
    stepFails,
    workspaceGoes,
    removalReserves,
    removalGivesUp,
    removalDeletes,
    reportArrives,
    staleReportArrives,
    cancel,
    daemonRestarts,
    workerLost,
    workerReplaced,
  }

  val ended = recorded == NoPreparation and ending != NotEnded

  val oneAgent = queued <= 1

  val aRecordedCancelQueuesNothing = cancelled implies queued == 0

  val aDeferredAgentIsNotQueued = deferred implies queued == 0

  val laterStepsHaveAWorktree =
    (recorded == Linking or recorded == RunningHook or recorded == Queuing)
      implies not(pending)

  val aPreparedWorkspaceHasItsSteps =
    (ended and ending == Prepared) implies and {
      not(pending),
      plan.setup implies ready,
      plan.links implies linked,
      plan.hook implies hooks > 0,
      plan.queues implies queued == 1,
    }

  val deferringKeepsItsFailure =
    (recorded == Deferring or deferred) implies (failure and (plan.queues or plan.waits))

  val anEndedPreparationHasNoWorker = recorded == NoPreparation implies not(working)

  val aLostWorkerHoldsNoReport = not(working) implies report == NoReport

  val aReportIsOfTheCurrentStep =
    (report == Did or report == StepFailed) implies reportedAt == recorded

  val onlyADeletingRemovalEndsAsRemoved = ending == Removed implies removal == Deleted

  val aDeletedWorkspaceHasNoPreparation = removal == Deleted implies recorded == NoPreparation

  val invariants = and {
    oneAgent,
    aRecordedCancelQueuesNothing,
    aDeferredAgentIsNotQueued,
    laterStepsHaveAWorktree,
    aPreparedWorkspaceHasItsSteps,
    deferringKeepsItsFailure,
    anEndedPreparationHasNoWorker,
    aLostWorkerHoldsNoReport,
    aReportIsOfTheCurrentStep,
    onlyADeletingRemovalEndsAsRemoved,
    aDeletedWorkspaceHasNoPreparation,
  }

  val everyStep = { setup: true, links: true, hook: true, queues: true, waits: false }

  // The upgrade restores the hook step before preparation resumes.
  run aReviewerCreatedAfterRestartReportsItsSkippedSetupTest =
    init
      .then(beginWith({ ...everyStep, links: false, queues: false }, true, false))
      .then(reportArrives)
      .then(daemonRestarts)
      .expect(recorded == Creating and pending and resumed)
      .then(reportArrives)
      .then(worktreeCreatedBeing(true))
      .then(reportArrives)
      .expect(recorded == RunningHook)
      .then(hookRan)
      .then(reportArrives)
      .expect(ending == Prepared and hooks == 1 and invariants)

  run aCutOffCreationGoesOnTest =
    init
      .then(beginWith(everyStep, true, false))
      .then(reportArrives)
      .expect(recorded == Creating)
      .then(worktreeCreatedBeing(false))
      .then(daemonRestarts)
      .expect(recorded == Creating and resumed and not(pending))
      .then(reportArrives)
      .then(worktreeCreatedBeing(true))
      .then(reportArrives)
      .expect(recorded == SettingUp and not(ready))
      .then(workspaceSetUp)
      .then(reportArrives)
      .then(prLinked)
      .then(reportArrives)
      .then(hookRan)
      .then(reportArrives)
      .then(agentQueued)
      .then(reportArrives)
      .expect(ending == Prepared and queued == 1 and invariants)

  run aCancelDuringSetupLeavesTheAgentWaitingTest =
    init
      .then(beginWith(everyStep, false, false))
      .then(reportArrives)
      .expect(recorded == SettingUp)
      .then(cancel)
      .then(stepFails)
      .then(reportArrives)
      .expect(recorded == Deferring and failure)
      .then(agentDeferred)
      .then(reportArrives)
      .expect(ending == Failed and deferred and queued == 0 and invariants)

  run aCancelAfterTheQueuingFinishesTest =
    init
      .then(beginWith({ ...everyStep, setup: false, links: false, hook: false }, false, true))
      .then(reportArrives)
      .expect(recorded == Queuing)
      .then(cancel)
      .expect(not(cancelled))
      .then(agentQueued)
      .then(reportArrives)
      .expect(ending == Prepared and queued == 1 and invariants)

  run aCutOffQueuingQueuesOnceTest =
    init
      .then(beginWith({ ...everyStep, setup: false, links: false, hook: false }, false, true))
      .then(reportArrives)
      .then(agentQueued)
      .then(daemonRestarts)
      .expect(ending == Prepared and not(working) and queued == 1 and invariants)

  run aLostWorkerIsReplacedAtItsStepTest =
    init
      .then(beginWith(everyStep, false, false))
      .then(reportArrives)
      .expect(recorded == SettingUp)
      .then(workspaceSetUp)
      .then(workerLost)
      .expect(not(working) and stale == Did)
      .then(workerReplaced)
      .expect(working and recorded == SettingUp and report == Began and not(resumed))
      .then(staleReportArrives)
      .expect(recorded == SettingUp and report == Began)
      .then(reportArrives)
      .then(workspaceSetUp)
      .then(reportArrives)
      .expect(recorded == Linking and invariants)

  run aLostWorkerQueuesOneAgentTest =
    init
      .then(beginWith({ ...everyStep, setup: false, links: false, hook: false }, false, true))
      .then(reportArrives)
      .expect(recorded == Queuing)
      .then(workerLost)
      .then(workerReplaced)
      .expect(working and recorded == Queuing and queued == 0)
      .then(reportArrives)
      .then(agentQueued)
      .then(workerLost)
      .then(workerReplaced)
      .expect(ending == Prepared and not(working) and queued == 1 and invariants)

  run aCancelDuringALossStopsThePreparationTest =
    init
      .then(beginWith(everyStep, false, false))
      .then(reportArrives)
      .expect(recorded == SettingUp)
      .then(workerLost)
      .then(cancel)
      .expect(cancelled)
      .then(workerReplaced)
      .expect(recorded == Deferring and failure and working)
      .then(reportArrives)
      .then(agentDeferred)
      .then(reportArrives)
      .expect(ending == Failed and deferred and queued == 0 and not(ready) and invariants)

  run aGoneWorkspaceEndsThePreparationTest =
    init
      .then(beginWith(everyStep, false, true))
      .then(reportArrives)
      .then(workspaceSetUp)
      .then(reportArrives)
      .expect(recorded == Linking)
      .then(workspaceGoes)
      .then(stepFails)
      .then(reportArrives)
      .expect(ending == Failed and not(working) and queued == 0 and invariants)

  run aRemovalThatDeletesTheWorkspaceEndsItsPreparationTest =
    init
      .then(beginWith(everyStep, false, false))
      .then(reportArrives)
      .expect(recorded == SettingUp)
      .then(removalReserves)
      .then(stepFails)
      .then(removalDeletes)
      .expect(ending == Removed and not(deferred) and not(working) and queued == 0 and invariants)

  run aRemovalThatGivesUpLeavesTheFailureToItsDecisionTest =
    init
      .then(beginWith(everyStep, false, false))
      .then(reportArrives)
      .expect(recorded == SettingUp)
      .then(removalReserves)
      .then(stepFails)
      .then(removalGivesUp)
      .then(reportArrives)
      .expect(recorded == Deferring and failure and invariants)
}
