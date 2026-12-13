// The actions model `containers.rs`, `containers/records.rs` and
// `containers/compose.rs` in `crates/shoal-leases/src`.
module containers {

  // Models `ContainerState`.
  type Recorded = NoRecord | Starting | Running | Failed | Stopping | Stopped

  type Holder = User | Agent

  type Workspace = Ready | Removing | Unready | Removed

  type Op = Free | UpNext | UpSucceeded | UpFailed | ReleaseStopNext | ReleaseStopped
    | FailedStopNext | FailedStopped | DownNext | DownRan

  type State = {
    workspace: Workspace,
    recorded: Recorded,
    holder: Holder,
    op: Op,
    exists: bool,
    runs: bool,
    returnedDown: bool,
    usersLease: bool,
    stoppedUsers: bool,
  }

  var st: State

  action init = st' = {
    workspace: Ready,
    recorded: NoRecord,
    holder: User,
    op: Free,
    exists: false,
    runs: false,
    returnedDown: false,
    usersLease: false,
    stoppedUsers: false,
  }

  // Models `ContainerState::active`.
  pure def active(r: Recorded): bool = r != NoRecord and r != Stopped

  // Models `start_containers`, `record_renewed`, `holder_after`.
  action renew(holder: Holder): bool = all {
    st.op == Free,
    st.workspace == Ready,
    st.recorded == Running,
    st' = { ...st,
      holder: if (holder == User) User else st.holder,
      usersLease: st.usersLease or holder == User,
      returnedDown: st.returnedDown or not(st.runs),
    },
  }

  // Models `run_project`, `record_starting`.
  action recordStarting(holder: Holder): bool = all {
    st.op == Free,
    st.workspace == Ready,
    st.recorded != Running,
    st' = { ...st,
      recorded: Starting,
      holder: holder,
      usersLease: holder == User,
      op: UpNext,
    },
  }

  // Models `start_containers`.
  action acquire(holder: Holder): bool = any { renew(holder), recordStarting(holder) }

  // Models `Compose::up`.
  action composeUp(ok: bool, some: bool): bool = all {
    st.op == UpNext,
    st' = { ...st,
      exists: true,
      runs: ok or some or st.runs,
      op: if (ok) UpSucceeded else UpFailed,
    },
  }

  // Models `record_started`.
  action recordStarted = all {
    st.op == UpSucceeded or st.op == UpFailed,
    val ok = st.op == UpSucceeded
    st' = { ...st,
      recorded: if (ok) Running else Failed,
      op: Free,
      returnedDown: st.returnedDown or (ok and not(st.runs)),
    },
  }

  // Models `release_containers_held_by`, `record_stopping`.
  action releaseBegins(forAgent: bool): bool = all {
    st.op == Free,
    st.workspace == Ready,
    active(st.recorded),
    not(forAgent) or st.holder == Agent,
    st' = { ...st,
      recorded: Stopping,
      op: ReleaseStopNext,
      stoppedUsers: st.stoppedUsers or (forAgent and st.usersLease),
    },
  }

  // Models `stop_failed_containers`.
  action stopFailedBegins = all {
    st.op == Free,
    st.recorded == Failed,
    st' = { ...st, recorded: Stopping, op: FailedStopNext },
  }

  // Models `Compose::stop`.
  action composeStop = all {
    st.op == ReleaseStopNext or st.op == FailedStopNext,
    st' = { ...st,
      runs: false,
      op: if (st.op == ReleaseStopNext) ReleaseStopped else FailedStopped,
    },
  }

  // Models `record_stopped`.
  action recordStopped = all {
    st.op == ReleaseStopped or st.op == FailedStopped,
    st' = { ...st,
      recorded: Stopped,
      holder: if (st.op == ReleaseStopped) User else st.holder,
      op: Free,
    },
  }

  action removalBegins = all {
    st.workspace == Ready or st.workspace == Unready,
    st' = { ...st, workspace: Removing },
  }

  // Models `remove_containers`.
  action removeBegins = all {
    st.op == Free,
    st.workspace == Removing,
    st.recorded != NoRecord,
    st' = { ...st, op: DownNext },
  }

  // Models `Compose::down`.
  action composeDown = all {
    st.op == DownNext,
    st' = { ...st, exists: false, runs: false, op: DownRan },
  }

  // Models `records::delete`.
  action forgetProject = all {
    st.op == DownRan,
    st' = { ...st, recorded: NoRecord, holder: User, usersLease: false, op: Free },
  }

  action removalEnds = all {
    st.op == Free,
    st.workspace == Removing,
    st.recorded == NoRecord,
    st' = { ...st, workspace: Removed },
  }

  action removalFails = all {
    st.op == Free,
    st.workspace == Removing,
    st' = { ...st, workspace: Unready },
  }

  action callFails = all {
    st.op == ReleaseStopNext or st.op == FailedStopNext or st.op == DownNext,
    st' = { ...st, op: Free },
  }

  // Models `give_containers_to_user`.
  action giveToUser = all {
    st.op == Free,
    st.recorded != NoRecord,
    st' = { ...st, holder: User, usersLease: true },
  }

  action daemonRestarts = all {
    st' = { ...st,
      op: Free,
      workspace: if (st.workspace == Removing) Unready else st.workspace,
    },
  }

  action step = any {
    nondet holder = Set(User, Agent).oneOf()
    acquire(holder),
    nondet ok = Set(true, false).oneOf()
    nondet some = Set(true, false).oneOf()
    composeUp(ok, some),
    recordStarted,
    nondet forAgent = Set(true, false).oneOf()
    releaseBegins(forAgent),
    stopFailedBegins,
    composeStop,
    recordStopped,
    removalBegins,
    removeBegins,
    composeDown,
    forgetProject,
    removalEnds,
    removalFails,
    callFails,
    giveToUser,
    daemonRestarts,
  }

  val projectIsRecorded = st.exists implies st.recorded != NoRecord

  val runningIsActive = st.runs implies active(st.recorded)

  val removedLeavesNothing =
    st.workspace == Removed implies (st.recorded == NoRecord and not(st.exists))

  val acquireReturnsRunning = not(st.returnedDown)

  val agentReleaseSparesTheUser = not(st.stoppedUsers)

  val invariants = and {
    projectIsRecorded,
    runningIsActive,
    removedLeavesNothing,
    acquireReturnsRunning,
    agentReleaseSparesTheUser,
  }

  run aReleaseCutOffByARestartStartsAgainTest =
    init
      .then(acquire(User))
      .then(composeUp(true, true))
      .then(recordStarted)
      .then(releaseBegins(false))
      .then(composeStop)
      .then(daemonRestarts)
      .then(acquire(User))
      .expect(st.op == UpNext and invariants)

  run anAgentRenewalKeepsTheUsersProjectTest =
    init
      .then(acquire(Agent))
      .then(composeUp(true, true))
      .then(recordStarted)
      .then(giveToUser)
      .then(acquire(Agent))
      .expect(st.holder == User and invariants)

  run aRemovalTakesDownAProjectThatStartedMeanwhileTest =
    init
      .then(acquire(Agent))
      .then(removalBegins)
      .then(composeUp(true, true))
      .then(recordStarted)
      .then(removeBegins)
      .then(composeDown)
      .then(forgetProject)
      .then(removalEnds)
      .expect(st.workspace == Removed and invariants)
}
