// A workspace's lifecycle on one machine, as docs/design/spaces.md
// describes it: the transient states its operations hold it in, the
// reservations that keep those operations apart, and what a failed step,
// work that ends early or a daemon restart between two steps leaves. Each
// action names the code whose decision it models.
module lifecycle {
  import presence as P from "../../shoal-protocol/specs/presence"

  // The transient states an operation leaves once it ends, which a
  // command's start waits out (`WorkspaceState::passes`).
  type Passing = Stopping | Reconciling | Restoring | Updating

  // The workspace's lifecycle (`WorkspaceState`). A preparation waits for
  // its blockers or runs its setup, as presence names its stages; a
  // removal carries the state it replaced. `Gone` stands for a workspace
  // a removal deleted.
  type Life =
    | Preparing(P::PrepStage)
    | Ready
    | Failed
    | Held(Passing)
    | Removing(P::Prior)
    | Gone

  // The operations that reserve the workspace: a stop
  // (`stop_workspace_executions`, `stop_workspace_untracked_after`), a
  // return to a checkpoint (`restore_checkpoint`), an update (fast-forward,
  // refresh, revert, a PR's or a CI job's new head, an absorb), a repair
  // (`shoal reconcile`, the startup audit's recheck), a branch change, and
  // a removal.
  type Kind = Stop | Restore | Update | Repair | BranchChange | Removal

  // An operation of this daemon run, from its reservation to its finish:
  // idle, or holding the workspace with the state it reserved it from
  // (`Reservation`).
  type Op = Idle | Holding({ kind: Kind, previous: Life })

  // How an operation's work ends: its result, or a task that ends without
  // it, as when its work panics.
  type Outcome = Succeeded | Errored | EndedEarly

  type Creation = NoCreation | GitWork | Seeding

  type State = {
    life: Life,
    creation: Creation,
    pendingWorktree: bool,
    ops: int -> Op,
    // The setup's execution is recorded and has not ended. Its wrapper is
    // a process of its own, which outlives the daemon.
    setupRuns: bool,
    // The merge or unmerge connection holds the repository's Git gate
    // (`PreparedExecution::lifetime_guard`).
    executionHoldsGit: bool,
    // A repository move holds the workspace, recorded in the repository's
    // operations, and the state it returns the workspace to.
    moveRecorded: bool,
    moveReturnsTo: Life,
    // The daemon has just started and nothing has run since.
    restarted: bool,
  }

  var s: State

  pure val OPS = Set(1, 2)

  pure def holding(op: Op): bool = match op { | Holding(_) => true | _ => false }

  pure def kindOf(op: Op): Kind = match op { | Holding(h) => h.kind | _ => Stop }

  pure def previousOf(op: Op): Life = match op { | Holding(h) => h.previous | _ => Ready }

  // The transient state an operation of `kind` holds a workspace in that
  // was `from`.
  pure def heldFor(kind: Kind, from: Life): Life = match kind {
    | Stop => Held(Stopping)
    | Restore => Held(Restoring)
    | Update => Held(Updating)
    | Repair => Held(Reconciling)
    | BranchChange => Held(Reconciling)
    | Removal => Removing(priorOf(from))
  }

  // The state a removal replaced, which a failed removal returns to.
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
      creation: NoCreation,
      pendingWorktree: false,
      ops: OPS.mapBy(_ => Idle),
      setupRuns: false,
      executionHoldsGit: false,
      moveRecorded: false,
      moveReturnsTo: Ready,
      restarted: false,
    },
  }

  def ran(after: State): State = { ...after, restarted: false }

  // ---- Reservations

  // The states an operation of `kind` reserves the workspace from, which a
  // pending repository move refuses (`reservable_from`): a branch change
  // only a ready one (`branch_change::reserve`), a removal also a
  // preparation whose setup never started (`RemovalRules::awaiting_setup`).
  def reservable(kind: Kind): bool = and {
    s.creation == NoCreation,
    not(s.moveRecorded),
    match kind {
      | BranchChange => s.life == Ready
      | Removal => not(s.pendingWorktree and s.executionHoldsGit) and (
          s.life == Ready or s.life == Failed
          or s.life == Preparing(P::AwaitingBlockers) and not(s.setupRuns))
      | _ => s.life == Ready or s.life == Failed
    },
  }

  // Operation `o` holds the workspace in its transient state, in one
  // transaction that checks the state it moves from (`lifecycle::hold`).
  // A hold whose transaction rolls back is no step: its reservation only
  // fails the workspace once that transaction committed (`Reservation`).
  action reserve(o: int, kind: Kind): bool = all {
    s.ops.get(o) == Idle,
    reservable(kind),
    s' = ran({ ...s,
      life: heldFor(kind, s.life),
      ops: s.ops.set(o, Holding({ kind: kind, previous: s.life })),
    }),
  }

  // Where an operation's finish moves the workspace: a stop, a return to a
  // checkpoint and an update return it to its state, a repair and a branch
  // change leave it ready or failed, an error returns a repair to its
  // state, and a removal deletes it or returns it to the state it replaced
  // (`release_lifecycle`, `finalize_repair`, `finish_pending_change`,
  // `release_space`). `failsAfter` is a repair's verdict on a worktree it
  // could not verify.
  pure def finishedAt(op: Op, succeeds: bool, failsAfter: bool): Life = match kindOf(op) {
    | Repair => if (not(succeeds)) previousOf(op) else if (failsAfter) Failed else Ready
    | BranchChange => if (succeeds) Ready else Failed
    | Removal => if (succeeds) Gone else previousOf(op)
    | _ => previousOf(op)
  }

  // The finish moves the workspace only out of the state its operation
  // holds it in. One another path moved where it would go, or deleted,
  // needs nothing more; one moved elsewhere fails the operation and stays
  // (`lifecycle::finish`).
  pure def finished(life: Life, held: Life, target: Life): Life =
    if (life == held) target else life

  // Work that ends early drops its reservation, which fails the workspace
  // it still holds (`Abandoned`).
  def endedEarly(op: Op): Life =
    if (s.life == heldFor(kindOf(op), previousOf(op))) Failed else s.life

  // Operation `o`'s work ends, and its finish moves the workspace on.
  action operationEnds(o: int, outcome: Outcome, failsAfter: bool): bool = all {
    holding(s.ops.get(o)),
    not(kindOf(s.ops.get(o)) == Removal and outcome == Succeeded and s.executionHoldsGit),
    val op = s.ops.get(o)
    val held = heldFor(kindOf(op), previousOf(op))
    s' = ran({ ...s,
      life: match outcome {
        | Succeeded => finished(s.life, held, finishedAt(op, true, failsAfter))
        | Errored => finished(s.life, held, finishedAt(op, false, failsAfter))
        | EndedEarly => endedEarly(op)
      },
      ops: s.ops.set(o, Idle),
    }),
  }

  // ---- Setup

  // Setup registers its execution as it reserves the workspace, ready,
  // failed or preparing, while no other execution runs there and no
  // repository move is pending (`ExecutionKindExt::reserve`,
  // `setup::reserve`).
  action setupStarts = all {
    not(s.executionHoldsGit),
    s.creation == NoCreation,
    not(s.pendingWorktree),
    not(s.setupRuns),
    not(s.moveRecorded),
    s.life == Ready or s.life == Failed or s.life == Preparing(P::AwaitingBlockers),
    s' = ran({ ...s, life: Preparing(P::SettingUp), setupRuns: true }),
  }

  // The setup's execution ends, readying or failing the workspace while it
  // prepares; one another operation took meanwhile, such as a removal, is
  // that operation's (`setup::end`).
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

  // `shoal restore` records a removed workspace again, its preparation
  // waiting to run.
  action workspaceRestored = all {
    s.life == Gone,
    s' = ran({ ...s, life: Preparing(P::AwaitingBlockers), pendingWorktree: true }),
  }

  // Workspace insertion records an immediate attempt and its claim together
  // (`insert_workspace_as`); a deferred plan has no active claim.
  action workspaceRecorded(immediate: bool): bool = all {
    s.life == Gone,
    not(s.setupRuns),
    s' = ran({ ...s,
      life: Preparing(P::AwaitingBlockers),
      pendingWorktree: true,
      creation: if (immediate) GitWork else NoCreation,
    }),
  }

  // Taking the claim and moving to preparing share a transaction
  // (`claim_pending_worktree`).
  action creationStarts = all {
    s.pendingWorktree,
    s.creation == NoCreation,
    not(s.setupRuns),
    not(s.moveRecorded),
    s.life == Failed or s.life == Preparing(P::AwaitingBlockers),
    s' = ran({ ...s, life: Preparing(P::AwaitingBlockers), creation: GitWork }),
  }

  // Seeding releases the Git gate while retaining the claim
  // (`settle_creation`, `settle_copy`).
  action creationSeeds = all {
    s.creation == GitWork,
    s' = ran({ ...s, creation: Seeding }),
  }

  action creationEnds(outcome: Outcome): bool = all {
    s.creation != NoCreation,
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

  // A merge or unmerge keeps the Git gate until its connection ends
  // (`prepare_execution_kind`, `StartedExecution`).
  action executionTakesGit = all {
    s.life == Ready,
    not(s.pendingWorktree),
    s.creation == NoCreation,
    not(s.executionHoldsGit),
    not(s.setupRuns),
    not(s.moveRecorded),
    s' = ran({ ...s, executionHoldsGit: true }),
  }

  action executionReleasesGit = all {
    s.executionHoldsGit,
    s' = ran({ ...s, executionHoldsGit: false }),
  }

  // Removal reserves a created worktree before stopping its execution,
  // which releases the gate (`reserve_worktree`, `stop_for_removal`).
  action removalStopsExecution(o: int): bool = all {
    holding(s.ops.get(o)),
    kindOf(s.ops.get(o)) == Removal,
    s.executionHoldsGit,
    s' = ran({ ...s, executionHoldsGit: false }),
  }

  // ---- A repository move

  // The move records the state each workspace returns to and holds it as
  // reconciling, in one transaction that refuses a workspace another
  // operation holds or one that runs a command (`record_move`,
  // `movable_records`, `repository_move::reconcile`).
  action repositoryMoveStarts = all {
    not(s.executionHoldsGit),
    s.creation == NoCreation,
    not(s.moveRecorded),
    not(s.setupRuns),
    s.life == Ready or s.life == Failed,
    s' = ran({ ...s, life: Held(Reconciling), moveRecorded: true, moveReturnsTo: s.life }),
  }

  // The move finishes or rolls back, returning the workspace to its state
  // from reconciling, or from the failed state a restart's quarantine left
  // (`repository_move::restore`).
  def moveFinished: State = { ...s,
    life: if (s.life == Held(Reconciling) or s.life == Failed) s.moveReturnsTo else s.life,
    moveRecorded: false,
  }

  action repositoryMoveEnds = all {
    s.moveRecorded,
    s' = ran(moveFinished),
  }

  // ---- A daemon restart

  // The daemon stops, and every operation of its run with it. The next one
  // quarantines what they held before it serves anything: a removal and
  // every other transient state fail, except a preparation that waits,
  // which goes on waiting (`interrupted_operations`). It then finishes a
  // pending repository move, which may fail and stay pending
  // (`finish_moves`).
  pure def quarantined(l: Life): Life = match l {
    | Preparing(stage) => if (stage == P::AwaitingBlockers) l else Failed
    | Held(_) => Failed
    | Removing(_) => Failed
    | _ => l
  }

  action daemonRestarts(moveFinishes: bool): bool = all {
    val quarantine = { ...s, life: quarantined(s.life), ops: OPS.mapBy(_ => Idle), creation: NoCreation, executionHoldsGit: false }
    val started = if (s.moveRecorded and moveFinishes)
      { ...quarantine, life: if (quarantine.life == Failed) s.moveReturnsTo else quarantine.life, moveRecorded: false }
      else quarantine
    s' = { ...started, restarted: true },
  }

  action step = any {
    nondet o = OPS.oneOf()
    nondet kind = Set(Stop, Restore, Update, Repair, BranchChange, Removal).oneOf()
    nondet outcome = Set(Succeeded, Errored, EndedEarly).oneOf()
    nondet flag = Bool.oneOf()
    any {
      reserve(o, kind),
      operationEnds(o, outcome, flag),
      setupStarts,
      setupEnds(flag),
      workspaceRestored,
      workspaceRecorded(flag),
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

  // ---- Invariants

  // What holds the workspace in a transient state: this daemon run's
  // operations, the setup's execution while the workspace prepares, and a
  // pending repository move.
  def holders: int =
    OPS.filter(o => holding(s.ops.get(o))).size()
      + (if (s.setupRuns and s.life == Preparing(P::SettingUp)) 1 else 0)
      + (if (s.moveRecorded) 1 else 0)

  // At most one operation holds the workspace at a time.
  val oneHolderAtATime = holders <= 1

  // Each operation holds the workspace in the state it reserved, which no
  // other path moves it out of; a pending repository move finds it
  // reconciling, or failed by a restart.
  val anOperationKeepsWhatItHolds = and {
    OPS.forall(o => holding(s.ops.get(o)) implies
      s.life == heldFor(kindOf(s.ops.get(o)), previousOf(s.ops.get(o)))),
    s.moveRecorded implies (s.life == Held(Reconciling) or s.life == Failed),
  }

  // A transient state has the holder that leaves it, except a preparation
  // that waits for its blockers, which the agent queue starts.
  val aTransientStateHasItsHolder =
    (isTransient(s.life) and s.life != Preparing(P::AwaitingBlockers)) implies holders == 1

  // A daemon restart leaves no workspace in a transient state but a
  // waiting preparation.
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

  val invariants = and {
    aGitHolderHasACreatedWorktree,
    aCreationKeepsItsWorkspace,
    oneHolderAtATime,
    anOperationKeepsWhatItHolds,
    aTransientStateHasItsHolder,
    aRestartLeavesNoneHeld,
  }

  // ---- Scenarios

  // A second operation is refused while the first holds the workspace.
  run anOperationExcludesAnotherTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(reserve(1, Update))
      .then(all { not(reservable(Stop)), not(reservable(Removal)), s' = s })
      .then(operationEnds(1, Succeeded, false))
      .then(all { assert(s.life == Ready), s' = s })

  // A restart fails a workspace an update held, which a stop may then
  // reserve.
  run aRestartFailsAHeldWorkspaceTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(reserve(1, Update))
      .then(daemonRestarts(false))
      .then(all { assert(s.life == Failed), s' = s })
      .then(reserve(2, Stop))
      .then(operationEnds(2, Succeeded, false))
      .then(all { assert(s.life == Failed), s' = s })

  // A restart during a repository move fails its workspace, and finishing
  // the move at startup returns it to the state the move recorded.
  run aRestartedRepositoryMoveReturnsTheStateTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(repositoryMoveStarts)
      .then(daemonRestarts(false))
      .then(all { assert(s.life == Failed), not(reservable(Repair)), s' = s })
      .then(repositoryMoveEnds)
      .then(all { assert(s.life == Ready), s' = s })

  // A removal refuses a preparation whose setup runs. Once a restart
  // failed it, the removal takes it, and the setup's late end leaves it to
  // the removal.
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

  // Each operation whose work ends early fails the workspace, instead of
  // leaving it held with no operation running, which a command's start
  // would wait out until the daemon restarts.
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

  run removalStopsTheExecutionThatHoldsGitTest =
    init
      .then(s' = { ...s, life: Ready })
      .then(executionTakesGit)
      .then(reserve(1, Removal))
      .then(removalStopsExecution(1))
      .then(operationEnds(1, Succeeded, false))
      .then(all { assert(s.life == Gone), not(s.executionHoldsGit), s' = s })

}
