module lifecycle {
  import presence as P from "../../shoal-protocol/specs/presence"

  // Models `WorkspaceState::passes`.
  type Passing = Stopping | Reconciling | Restoring | Updating

  // Models `WorkspaceState`.
  type Life =
    | Preparing(P::PrepStage)
    | Ready
    | Failed
    | Held(Passing)
    | Removing(P::Prior)
    | Gone

  // Models `stop_workspace_executions`, `stop_space_untracked_after`,
  // `restore_checkpoint`, `reserve_kept_worktree`.
  type Kind = Stop | Departure | Restore | Update | Repair | BranchChange | Removal

  // Models `Reservation`.
  type Op = Idle | Holding({ kind: Kind, previous: Life })

  type Outcome = Succeeded | Errored | EndedEarly

  type Creation = NoCreation | GitWork | Seeding

  // WaitingForCreation carries whether the waiter kept the Git gate.
  type Waiter = Outside | QueuedForGit | CheckingCreation | WaitingForCreation(bool)

  type State = {
    waiter: Waiter,
    life: Life,
    creation: Creation,
    pendingWorktree: bool,
    ops: int -> Op,
    setupRuns: bool,
    // Models `PreparedExecution::lifetime_guard`.
    executionHoldsGit: bool,
    moveRecorded: bool,
    moveReturnsTo: Life,
    // Models `WorkspaceRow::returns_to`, with `Failed` for none.
    interruptedTo: Life,
    restarted: bool,
  }

  var s: State

  pure val OPS = Set(1, 2)

  pure def holding(op: Op): bool = match op { | Holding(_) => true | _ => false }

  pure def kindOf(op: Op): Kind = match op { | Holding(h) => h.kind | _ => Stop }

  pure def previousOf(op: Op): Life = match op { | Holding(h) => h.previous | _ => Ready }

  pure def heldFor(kind: Kind, from: Life): Life = match kind {
    | Stop => Held(Stopping)
    | Departure => Held(Stopping)
    | Restore => Held(Restoring)
    | Update => Held(Updating)
    | Repair => Held(Reconciling)
    | BranchChange => Held(Reconciling)
    | Removal => Removing(priorOf(from))
  }

  // Models `OnInterrupt`.
  pure def interruptedFrom(kind: Kind, from: Life): Life =
    if (kind == Departure) from else Failed

  pure def priorOf(l: Life): P::Prior =
    if (l == Failed) P::WasFailed
    else if (l == Preparing(P::AwaitingBlockers)) P::WasAwaitingBlockers
    else P::WasReady

  pure def isTransient(l: Life): bool = match l {
    | Preparing(_) => true
    | Held(_) => true
    | Removing(_) => true
    | _ => false
  }

  action init = all {
    nondet life = Set(Ready, Preparing(P::AwaitingBlockers)).oneOf()
    s' = {
      life: life,
      waiter: Outside,
      creation: NoCreation,
      pendingWorktree: false,
      ops: OPS.mapBy(_ => Idle),
      setupRuns: false,
      executionHoldsGit: false,
      moveRecorded: false,
      moveReturnsTo: Ready,
      interruptedTo: Failed,
      restarted: false,
    },
  }

  def ran(after: State): State = { ...after, restarted: false }

  def waiterHoldsGit: bool = match s.waiter {
    | CheckingCreation => true
    | WaitingForCreation(held) => held
    | _ => false
  }

  def gitFree: bool = not(s.executionHoldsGit or waiterHoldsGit or s.creation == GitWork)

  // Models `reservable_from`, `branch_change::reserve`,
  // `RemovalRules::awaiting_setup`.
  def reservable(kind: Kind): bool = and {
    s.creation == NoCreation,
    not(s.moveRecorded),
    match kind {
      | BranchChange => s.life == Ready
      | Removal => not(s.pendingWorktree and not(gitFree)) and (
          s.life == Ready or s.life == Failed
          or s.life == Preparing(P::AwaitingBlockers) and not(s.setupRuns))
      | _ => s.life == Ready or s.life == Failed
    },
  }

  // Models `lifecycle::hold`, `Reservation`.
  action reserve(o: int, kind: Kind): bool = all {
    s.ops.get(o) == Idle,
    reservable(kind),
    s' = ran({ ...s,
      life: heldFor(kind, s.life),
      interruptedTo: interruptedFrom(kind, s.life),
      ops: s.ops.set(o, Holding({ kind: kind, previous: s.life })),
    }),
  }

  // Models `release_lifecycle`, `finalize_repair`, `finish_pending_change`,
  // `release_space`.
  pure def finishedAt(op: Op, succeeds: bool, failsAfter: bool): Life = match kindOf(op) {
    | Repair => if (not(succeeds)) previousOf(op) else if (failsAfter) Failed else Ready
    | BranchChange => if (succeeds) Ready else Failed
    | Removal => if (succeeds) Gone else previousOf(op)
    | _ => previousOf(op)
  }

  // Models `lifecycle::finish`.
  pure def finished(life: Life, held: Life, target: Life): Life =
    if (life == held) target else life

  // Models `Abandoned`.
  def endedEarly(op: Op): Life =
    if (s.life == heldFor(kindOf(op), previousOf(op))) s.interruptedTo else s.life

  action operationEnds(o: int, outcome: Outcome, failsAfter: bool): bool = all {
    holding(s.ops.get(o)),
    not(kindOf(s.ops.get(o)) == Removal and outcome == Succeeded and not(gitFree)),
    val op = s.ops.get(o)
    val held = heldFor(kindOf(op), previousOf(op))
    s' = ran({ ...s,
      life: match outcome {
        | Succeeded => finished(s.life, held, finishedAt(op, true, failsAfter))
        | Errored => finished(s.life, held, finishedAt(op, false, failsAfter))
        | EndedEarly => endedEarly(op)
      },
      interruptedTo: Failed,
      ops: s.ops.set(o, Idle),
    }),
  }

  // Models `ExecutionKindExt::reserve`, `setup::reserve`.
  action setupStarts = all {
    gitFree,
    s.creation == NoCreation,
    not(s.pendingWorktree),
    not(s.setupRuns),
    not(s.moveRecorded),
    s.life == Ready or s.life == Failed or s.life == Preparing(P::AwaitingBlockers),
    s' = ran({ ...s, life: Preparing(P::SettingUp), setupRuns: true }),
  }

  // Models `setup::end`.
  action setupEnds(fails: bool): bool = all {
    s.setupRuns,
    s' = ran({ ...s,
      life: match s.life {
        | Preparing(_) => if (fails) Failed else Ready
        | _ => s.life
      },
      setupRuns: false,
    }),
  }

  action workspaceRestored = all {
    s.life == Gone,
    s' = ran({ ...s, life: Preparing(P::AwaitingBlockers), pendingWorktree: true }),
  }

  // Models `insert_workspace_as`.
  action workspaceRecorded(immediate: bool): bool = all {
    gitFree,
    s.life == Gone,
    not(s.setupRuns),
    s' = ran({ ...s,
      life: Preparing(P::AwaitingBlockers),
      pendingWorktree: true,
      creation: if (immediate) GitWork else NoCreation,
    }),
  }

  // Models `claim_pending_worktree`.
  action creationStarts = all {
    gitFree,
    s.pendingWorktree,
    s.creation == NoCreation,
    not(s.setupRuns),
    not(s.moveRecorded),
    s.life == Failed or s.life == Preparing(P::AwaitingBlockers),
    s' = ran({ ...s, life: Preparing(P::AwaitingBlockers), creation: GitWork }),
  }

  // Models `settle_creation`, `settle_copy`.
  action creationSeeds = all {
    s.creation == GitWork,
    s' = ran({ ...s, creation: Seeding }),
  }

  // Setup or removal can find no claim before a deferred creator starts.
  action queueForGit = all {
    s.waiter == Outside or s.waiter == WaitingForCreation(false),
    s.creation == NoCreation,
    s' = ran({ ...s, waiter: QueuedForGit }),
  }

  action waiterTakesGit = all {
    s.waiter == QueuedForGit,
    gitFree,
    s' = ran({ ...s, waiter: CheckingCreation }),
  }

  action recheckCreation = all {
    s.waiter == CheckingCreation,
    s' = ran({ ...s, waiter: if (s.creation == Seeding) WaitingForCreation(false) else Outside }),
  }

  def seedCanTakeGit: bool = s.creation == Seeding and gitFree

  action creationEnds(outcome: Outcome): bool = all {
    s.creation != NoCreation,
    (s.creation == Seeding and outcome == Succeeded) implies seedCanTakeGit,
    s' = ran({ ...s,
      creation: NoCreation,
      pendingWorktree: outcome != Succeeded,
      life: match outcome {
        | Succeeded => Ready
        | Errored => Failed
        | EndedEarly => s.life
      },
    }),
  }

  // Models `prepare_execution_kind`, `StartedExecution`.
  action executionTakesGit = all {
    s.life == Ready,
    not(s.pendingWorktree),
    s.creation == NoCreation,
    gitFree,
    not(s.setupRuns),
    not(s.moveRecorded),
    s' = ran({ ...s, executionHoldsGit: true }),
  }

  action executionReleasesGit = all {
    s.executionHoldsGit,
    s' = ran({ ...s, executionHoldsGit: false }),
  }

  // Models `reserve_worktree`, `stop_for_removal`.
  action removalStopsExecution(o: int): bool = all {
    holding(s.ops.get(o)),
    kindOf(s.ops.get(o)) == Removal,
    s.executionHoldsGit,
    s' = ran({ ...s, executionHoldsGit: false }),
  }

  // Models `record_move`, `movable_records`, `repository_move::reconcile`.
  action repositoryMoveStarts = all {
    gitFree,
    s.creation == NoCreation,
    not(s.moveRecorded),
    not(s.setupRuns),
    s.life == Ready or s.life == Failed,
    s' = ran({ ...s, life: Held(Reconciling), moveRecorded: true, moveReturnsTo: s.life }),
  }

  // Models `repository_move::restore`.
  def moveFinished: State = { ...s,
    life: if (s.life == Held(Reconciling) or s.life == Failed) s.moveReturnsTo else s.life,
    moveRecorded: false,
  }

  action repositoryMoveEnds = all {
    s.moveRecorded,
    s' = ran(moveFinished),
  }

  // Models `interrupted_operations`, `finish_moves`.
  pure def quarantined(l: Life, interruptedTo: Life): Life = match l {
    | Preparing(stage) => if (stage == P::AwaitingBlockers) l else Failed
    | Held(_) => interruptedTo
    | Removing(_) => Failed
    | _ => l
  }

  action daemonRestarts(moveFinishes: bool): bool = all {
    val quarantine = { ...s, waiter: Outside, life: quarantined(s.life, s.interruptedTo), interruptedTo: Failed, ops: OPS.mapBy(_ => Idle), creation: NoCreation, executionHoldsGit: false }
    val started = if (s.moveRecorded and moveFinishes)
      { ...quarantine, life: if (quarantine.life == Failed) s.moveReturnsTo else quarantine.life, moveRecorded: false }
      else quarantine
    s' = { ...started, restarted: true },
  }

  action step = any {
    nondet o = OPS.oneOf()
    nondet kind = Set(Stop, Departure, Restore, Update, Repair, BranchChange, Removal).oneOf()
    nondet outcome = Set(Succeeded, Errored, EndedEarly).oneOf()
    nondet flag = Bool.oneOf()
    any {
      reserve(o, kind),
      operationEnds(o, outcome, flag),
      setupStarts,
      setupEnds(flag),
      workspaceRestored,
      workspaceRecorded(flag),
      queueForGit,
      waiterTakesGit,
      recheckCreation,
      creationStarts,
      creationSeeds,
      creationEnds(outcome),
      executionTakesGit,
      executionReleasesGit,
      removalStopsExecution(o),
      repositoryMoveStarts,
      repositoryMoveEnds,
      daemonRestarts(flag),
    },
  }

  def holders: int =
    OPS.filter(o => holding(s.ops.get(o))).size()
      + (if (s.setupRuns and s.life == Preparing(P::SettingUp)) 1 else 0)
      + (if (s.moveRecorded) 1 else 0)

  val oneHolderAtATime = holders <= 1

  val anOperationKeepsWhatItHolds = and {
    OPS.forall(o => holding(s.ops.get(o)) implies
      s.life == heldFor(kindOf(s.ops.get(o)), previousOf(s.ops.get(o)))),
    s.moveRecorded implies (s.life == Held(Reconciling) or s.life == Failed),
  }

  val aTransientStateHasItsHolder =
    (isTransient(s.life) and s.life != Preparing(P::AwaitingBlockers)) implies holders == 1

  val onlyADepartureReturns = s.interruptedTo != Failed implies
    OPS.exists(o => holding(s.ops.get(o)) and kindOf(s.ops.get(o)) == Departure)

  val aRestartLeavesNoneHeld =
    s.restarted implies (not(isTransient(s.life)) or s.life == Preparing(P::AwaitingBlockers))

  val aCreationKeepsItsWorkspace =
    s.creation != NoCreation implies and {
      s.pendingWorktree,
      s.life == Preparing(P::AwaitingBlockers),
      not(s.setupRuns),
      OPS.forall(o => not(holding(s.ops.get(o)))),
    }

  val aGitHolderHasACreatedWorktree = s.executionHoldsGit implies and {
    not(s.pendingWorktree),
    s.creation == NoCreation,
    not(s.setupRuns),
    s.life != Gone,
  }

  val waitingLeavesGitFree = s.waiter != WaitingForCreation(true)

  val invariants = and {
    waitingLeavesGitFree,
    aGitHolderHasACreatedWorktree,
    aCreationKeepsItsWorkspace,
    oneHolderAtATime,
    anOperationKeepsWhatItHolds,
    aTransientStateHasItsHolder,
    aRestartLeavesNoneHeld,
    onlyADepartureReturns,
  }

  run anOperationExcludesAnotherTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(reserve(1, Update))
      .then(all { not(reservable(Stop)), not(reservable(Removal)), s' = s })
      .then(operationEnds(1, Succeeded, false))
      .then(all { assert(s.life == Ready), s' = s })

  run aRestartFailsAHeldWorkspaceTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(reserve(1, Update))
      .then(daemonRestarts(false))
      .then(all { assert(s.life == Failed), s' = s })
      .then(reserve(2, Stop))
      .then(operationEnds(2, Succeeded, false))
      .then(all { assert(s.life == Failed), s' = s })

  run anInterruptedDepartureReturnsTheStateTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(reserve(1, Departure))
      .then(daemonRestarts(false))
      .then(all { assert(s.life == Ready), s' = s })
      .then(reserve(1, Departure))
      .then(operationEnds(1, EndedEarly, false))
      .then(all { assert(s.life == Ready), s' = s })
      .then(reserve(1, Update))
      .then(daemonRestarts(false))
      .then(reserve(1, Departure))
      .then(daemonRestarts(false))
      .then(all { assert(s.life == Failed), s' = s })

  run aRestartedRepositoryMoveReturnsTheStateTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(repositoryMoveStarts)
      .then(daemonRestarts(false))
      .then(all { assert(s.life == Failed), not(reservable(Repair)), s' = s })
      .then(repositoryMoveEnds)
      .then(all { assert(s.life == Ready), s' = s })

  run aSetupsLateEndLeavesTheRemovalItsWorkspaceTest =
    init
      .then(s' = { ...s, life: Preparing(P::AwaitingBlockers) })
      .then(setupStarts)
      .then(all { not(reservable(Removal)), s' = s })
      .then(daemonRestarts(false))
      .then(reserve(1, Removal))
      .then(setupEnds(false))
      .then(all { assert(s.life == Removing(P::WasFailed)), s' = s })
      .then(operationEnds(1, Succeeded, false))
      .then(all { assert(s.life == Gone), s' = s })

  run anOperationThatEndsEarlyFailsTheWorkspaceTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(reserve(1, Update))
      .then(operationEnds(1, EndedEarly, false))
      .then(all { assert(s.life == Failed), s' = s })
      .then(reserve(1, Removal))
      .then(operationEnds(1, EndedEarly, false))
      .then(all { assert(s.life == Failed), s' = s })
  run creationExcludesSetupAndRemovalThroughSeedingTest =
    init
      .then(s' = { ...s, life: Gone })
      .then(workspaceRecorded(true))
      .then(creationSeeds)
      .then(all { assert(not(reservable(Removal))), assert(s.creation == Seeding), s' = s })
      .then(creationEnds(Succeeded))
      .then(setupStarts)
      .then(setupEnds(false))
      .then(reserve(1, Removal))
      .then(operationEnds(1, Succeeded, false))

  run deferredCreationClaimsBeforeItRunsAndRetriesAfterCancellationTest =
    init
      .then(s' = { ...s, life: Gone })
      .then(workspaceRecorded(false))
      .then(all { assert(reservable(Removal)), s' = s })
      .then(creationStarts)
      .then(creationSeeds)
      .then(creationEnds(EndedEarly))
      .then(all { assert(reservable(Removal)), s' = s })
      .then(creationStarts)
      .then(daemonRestarts(false))
      .then(creationStarts)
      .then(creationEnds(Succeeded))

  run theBuildCanTakeGitAfterADeferredCreationWinsTheRaceTest =
    init
      .then(s' = { ...s, life: Gone })
      .then(workspaceRecorded(false))
      .then(queueForGit)
      .then(creationStarts)
      .then(creationSeeds)
      .then(waiterTakesGit)
      .then(recheckCreation)
      .expect(s.waiter == WaitingForCreation(false) and seedCanTakeGit)
      .then(creationEnds(Succeeded))
      .then(queueForGit)
      .then(waiterTakesGit)
      .then(recheckCreation)
      .then(setupStarts)

  run keepingGitWhileWaitingWouldBlockTheBuildTest =
    init
      .then(s' = { ...s, life: Gone })
      .then(workspaceRecorded(true))
      .then(creationSeeds)
      .then(s' = { ...s, waiter: WaitingForCreation(true) })
      .expect(not(waitingLeavesGitFree) and not(seedCanTakeGit))

  run removalStopsTheExecutionThatHoldsGitTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(executionTakesGit)
      .then(reserve(1, Removal))
      .then(removalStopsExecution(1))
      .then(operationEnds(1, Succeeded, false))
      .then(all { assert(s.life == Gone), not(s.executionHoldsGit), s' = s })

}
