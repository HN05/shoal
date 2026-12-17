// A workspace's preparation, as its operation records it and its decisions
// in `preparations/decide.rs` carry it on, across its worker's reports,
// cancels, lost workers and daemon restarts. docs/design/spaces.md (Recorded
// steps) describes the preparation.
module preparations {
  // ---- What the store records

  type Recorded =
    | NoPreparation
    | Starting
    | Creating
    | SettingUp
    | Linking
    | RunningHook
    | Queuing
    | Deferring

  type Ending = NotEnded | Prepared | Failed

  // The steps a preparation was asked for.
  type Plan = {
    setup: bool,
    links: bool,
    hook: bool,
    // The preparation queues the agent.
    queues: bool,
    // The caller starts the agent itself once the workspace is prepared.
    waits: bool,
  }

  var recorded: Recorded
  var plan: Plan
  var cancelled: bool
  // The worktree or setup did not finish, so the agent is left waiting.
  var failure: bool
  // A restarted daemon carries the preparation on.
  var resumed: bool
  var ending: Ending

  // ---- What the worker holds

  // What the worker has yet to report: that it began, or how a step went.
  type Report = NoReport | Began | Did | StepFailed

  // A worker carries the preparation out. A restart ends it, and the
  // daemon replaces one it loses.
  var working: bool
  var report: Report
  // The state whose step the report is about.
  var reportedAt: Recorded
  // What a worker that no longer carries the preparation out still holds.
  var stale: Report

  // ---- The workspace and the agent queue

  // The worktree has yet to be created.
  var pending: bool
  var ready: bool
  var linked: bool
  // The times the post-setup hook ran to its end.
  var hooks: int
  // The agents the preparation queued to start.
  var queued: int
  // The agent waits in the queue for a retried setup.
  var deferred: bool
  // The space is no longer a workspace, as after its conversion to a chat.
  var gone: bool

  // ---- The model's own bound

  // The failures, cancels, restarts and other disruptions the model may
  // still bring on this preparation. The bound lets most traces follow a
  // preparation to its later steps.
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

  // ---- The preparation's start

  // `start_preparation`: the preparation is recorded before its worker
  // starts, which first reports that it began. A workspace whose worktree
  // is yet to be created is not ready.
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

  // ---- The worker's steps

  // The worker takes the step the preparation stands at, once the daemon
  // answered its last report, and holds the step's report.
  val mayReportStep =
    working and report == NoReport and recorded != NoPreparation and recorded != Starting

  // A step has its effect only in a workspace.
  val mayTakeStep = mayReportStep and not(gone)

  action took(world: bool): bool = all {
    report' = Did,
    reportedAt' = recorded,
    stale' = stale,
    unchangedRecord,
    working' = working,
    gone' = gone,
    faults' = faults,
    world,
  }

  // The worker creates the worktree unless one before it did. A new
  // worktree without setup to run is ready at once.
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

  // A link the forge refuses only warns, so the step counts as done.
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

  // A step fails before its effect, as a cancel's interrupt makes it. A
  // step in a space that is no workspace fails on its own.
  action stepFails = all {
    mayReportStep,
    faults > 0 or gone,
    faults' = if (gone) faults else faults - 1,
    report' = StepFailed,
    reportedAt' = recorded,
    stale' = stale,
    unchangedRecord,
    working' = working,
    gone' = gone,
    unchangedWorld,
  }

  // The space stops being a workspace, which the preparation's next
  // decision ends it for.
  action workspaceGoes = all {
    recorded != NoPreparation,
    not(gone),
    faults > 0,
    faults' = faults - 1,
    gone' = true,
    unchangedRecord,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    stale' = stale,
    unchangedWorld,
  }

  // ---- The decisions

  pure def rank(at: Recorded): int =
    if (at == Creating) 0
    else if (at == SettingUp) 1
    else if (at == Linking) 2
    else if (at == RunningHook) 3
    else 4

  // The first step at or after `from` that `asked` takes, as
  // `decide::takes` picks it; `NoPreparation` when none is left.
  pure def nextFrom(from: int, asked: Plan, isPending: bool, createdReady: bool): Recorded =
    if (from <= 0 and isPending) Creating
    else if (from <= 1 and asked.setup and not(createdReady)) SettingUp
    else if (from <= 2 and asked.links) Linking
    else if (from <= 3 and asked.hook) RunningHook
    else if (from <= 4 and asked.queues) Queuing
    else NoPreparation

  // `decide::stopped`: a worktree or setup that did not finish leaves the
  // agent that was to start there waiting.
  pure def stoppedAt(at: Recorded, asked: Plan): (Recorded, Ending) =
    if ((at == Creating or at == SettingUp) and (asked.queues or asked.waits))
      (Deferring, NotEnded)
    else (NoPreparation, Failed)

  // `decide::advanced`: the preparation goes on to the step of `onto`,
  // unless a cancel came first.
  pure def advancedTo(onto: Recorded, asked: Plan, isCancelled: bool): (Recorded, Ending) =
    if (onto == NoPreparation) (NoPreparation, Prepared)
    else if (isCancelled) stoppedAt(onto, asked)
    else (onto, NotEnded)

  // What the report `said` of the step of `at` moves the preparation to, as
  // `decide::reported` decides it.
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

  // `decide::recovered`: how the preparation goes on without the worker
  // that carried out the step of `at`, after a restart or the worker's
  // loss. A queuing whose agent is queued is done. A cancel recorded before
  // the queuing stops the preparation as the failure of the interrupted
  // step would. The next worker repeats any other step.
  pure def recoveredTo(
    at: Recorded, asked: Plan, isCancelled: bool, agentTaken: bool
  ): (Recorded, Ending) =
    if (at == Queuing and agentTaken) (NoPreparation, Prepared)
    else if (
      isCancelled and (at == Creating or at == SettingUp or at == Linking or at == RunningHook)
    ) stoppedAt(at, asked)
    else (at, NotEnded)

  // `step_preparation`: the daemon records what the worker reported, and
  // the worker ends with the preparation. A report of a step is of the
  // step the preparation stands at: only its end, a restart and the
  // worker's loss, which all take the report from the worker that carries
  // the preparation out, take it off that step.
  action reportArrives = {
    val decided =
      if (gone) (NoPreparation, Failed)
      else nextAfter(recorded, report, plan, cancelled, pending, ready)
    all {
      working,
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
      faults' = faults,
      unchangedWorld,
    }
  }

  // `operation::report`: the daemon refuses the report of a worker that no
  // longer carries the preparation out, which changes nothing.
  action staleReportArrives = all {
    stale != NoReport,
    stale' = NoReport,
    unchangedRecord,
    working' = working,
    report' = report,
    reportedAt' = reportedAt,
    gone' = gone,
    faults' = faults,
    unchangedWorld,
  }

  // `decide`: a preparation whose space is no workspace ends failed at
  // its next event, whichever it is, and its worker with it.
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

  // The preparation goes on from `recoveredTo` with a new worker, which
  // reports that it began, or ends where that decision ends it.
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

  // `cancel_preparation`: until the agent is queued, the cancel is
  // recorded for the next report to stop the preparation; from the queuing
  // on, and while the agent is left waiting, the preparation finishes.
  action cancel = all {
    recorded != NoPreparation,
    faults > 0,
    faults' = faults - 1,
    stale' = stale,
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

  // The daemon restarts, which takes the preparation from its worker, if
  // the daemon had not lost it already. `resume_preparations` recovers the
  // preparation in a new operation.
  action daemonRestarts = all {
    recorded != NoPreparation,
    faults > 0,
    faults' = faults - 1,
    stale' = if (working) report else stale,
    if (gone) endsGone else recoversAs(true),
  }

  // The worker exits without ending the preparation, as a killed one does,
  // while the daemon stays up.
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
    unchangedWorld,
  }

  // `PreparationOwner::recover`: the daemon recovers the preparation whose
  // worker it lost, in the same operation. A cancel that came since the
  // loss counts.
  action workerReplaced = all {
    recorded != NoPreparation,
    not(working),
    faults' = faults,
    stale' = stale,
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
    reportArrives,
    staleReportArrives,
    cancel,
    daemonRestarts,
    workerLost,
    workerReplaced,
  }

  // ---- Invariants

  val ended = recorded == NoPreparation and ending != NotEnded

  // It queues one agent, however often its queuing runs.
  val oneAgent = queued <= 1

  // A cancel that is recorded came before the queuing, and queues nothing.
  val aRecordedCancelQueuesNothing = cancelled implies queued == 0

  // An agent left waiting for a retried setup is not queued to start too.
  val aDeferredAgentIsNotQueued = deferred implies queued == 0

  // The steps after setup run in a worktree that exists.
  val laterStepsHaveAWorktree =
    (recorded == Linking or recorded == RunningHook or recorded == Queuing)
      implies not(pending)

  // A prepared workspace has every step its preparation was asked for.
  val aPreparedWorkspaceHasItsSteps =
    (ended and ending == Prepared) implies and {
      not(pending),
      plan.setup implies ready,
      plan.links implies linked,
      plan.hook implies hooks > 0,
      plan.queues implies queued == 1,
    }

  // The agent is left waiting only for a worktree or setup that did not
  // finish, which the record keeps the reason of.
  val deferringKeepsItsFailure =
    (recorded == Deferring or deferred) implies (failure and (plan.queues or plan.waits))

  val anEndedPreparationHasNoWorker = recorded == NoPreparation implies not(working)

  // Only the worker that carries the preparation out holds a report the
  // daemon takes.
  val aLostWorkerHoldsNoReport = not(working) implies report == NoReport

  // A step's report is of the step the preparation stands at.
  val aReportIsOfTheCurrentStep =
    (report == Did or report == StepFailed) implies reportedAt == recorded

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
  }

  // ---- Scenarios

  val everyStep = { setup: true, links: true, hook: true, queues: true, waits: false }

  // A restart after the worktree was created, before the worker reported
  // it, repeats the step without a second creation and goes on.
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

  // A cancel during setup stops the preparation and leaves its agent
  // waiting for a retried setup.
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

  // A cancel once the agent's queuing is recorded changes nothing: the
  // preparation finishes.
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

  // A restart after the agent was queued, before the worker reported it,
  // ends the preparation prepared without a second agent.
  run aCutOffQueuingQueuesOnceTest =
    init
      .then(beginWith({ ...everyStep, setup: false, links: false, hook: false }, false, true))
      .then(reportArrives)
      .then(agentQueued)
      .then(daemonRestarts)
      .expect(ending == Prepared and not(working) and queued == 1 and invariants)

  // The daemon replaces a worker it loses during setup. The new worker
  // repeats the setup, and the lost worker's report changes nothing.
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

  // A worker lost before it queued the agent is replaced by one that
  // queues it; one lost after it queued the agent leaves the preparation
  // prepared.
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

  // A cancel that comes while the daemon has lost the worker stops the
  // preparation before the next worker repeats the setup.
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

  // A workspace that becomes a chat between two steps ends its
  // preparation at the worker's next report.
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
}
