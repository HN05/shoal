// A workspace's Compose project, as `crates/shoal-leases/src/containers.rs`
// records and runs it, across daemon restarts, failed `compose` calls, an
// agent's end and the workspace's removal. Each operation holds the
// workspace's container gate from its read to its last write, so the model
// runs one at a time; a restart frees the gate. docs/design/leases.md
// (Containers) describes the project.
module containers {
  // ---- What the store records

  // The project's recorded state (`ContainerState`), or no record.
  type Recorded = NoRecord | Starting | Running | Failed | Stopping | Stopped

  // Who holds the project: the user, or the workspace's agent, whose end
  // releases it.
  type Holder = User | Agent

  // The workspace, as the removal path moves it. A removal that fails, or
  // that a restart cuts off, leaves it failed until a retry.
  type Workspace = Ready | Removing | Unready | Removed

  // ---- The operation that holds the gate

  // What the running operation does next. A release records the project
  // stopping, stops it and records it stopped; `stop_failed_containers`
  // does the same for a failed `up`'s services.
  type Op = Free | UpNext | UpSucceeded | UpFailed | ReleaseStopNext | ReleaseStopped
    | FailedStopNext | FailedStopped | DownNext | DownRan

  type State = {
    workspace: Workspace,
    recorded: Recorded,
    holder: Holder,
    op: Op,
    // The runtime holds the project's containers or volumes.
    exists: bool,
    // Some of its services run.
    runs: bool,
    // An acquisition returned the project as running while none of its
    // services ran.
    returnedDown: bool,
    // The user acquired the project, or took it over, since it last started.
    usersLease: bool,
    // A release decided for the agent stopped a project the user held.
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

  // `ContainerState::active`: the project may hold services that run.
  pure def active(r: Recorded): bool = r != NoRecord and r != Stopped

  // ---- Acquiring

  // `start_containers` under the gate, for `holder`: a running project is
  // renewed (`record_renewed`) and returned as it is. The user's
  // acquisition makes it the user's, and an agent's leaves it as it is
  // (`holder_after`). The model leaves out setup's start for the agent,
  // which hands the project to the agent once it starts.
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

  // Any other project is recorded starting before `compose up` runs
  // (`run_project`, `record_starting`).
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

  // `start_containers`, which decides between the two by the record.
  action acquire(holder: Holder): bool = any { renew(holder), recordStarting(holder) }

  // `compose up`, which succeeds when `ok` or fails after `some` services
  // started.
  action composeUp(ok: bool, some: bool): bool = all {
    st.op == UpNext,
    st' = { ...st,
      exists: true,
      runs: ok or some or st.runs,
      op: if (ok) UpSucceeded else UpFailed,
    },
  }

  // `record_started`: how `up` ended. A successful one returns the project.
  action recordStarted = all {
    st.op == UpSucceeded or st.op == UpFailed,
    val ok = st.op == UpSucceeded
    st' = { ...st,
      recorded: if (ok) Running else Failed,
      op: Free,
      returnedDown: st.returnedDown or (ok and not(st.runs)),
    },
  }

  // ---- Stopping

  // `release_containers_held_by`: a release the user asks for, or one for
  // the agent's end that finds the agent still holding the project. It
  // records an active project stopping (`record_stopping`) and leaves a
  // stopped one.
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

  // `stop_failed_containers`, after setup's start failed, records the
  // project stopping too.
  action stopFailedBegins = all {
    st.op == Free,
    st.recorded == Failed,
    st' = { ...st, recorded: Stopping, op: FailedStopNext },
  }

  // `compose stop`.
  action composeStop = all {
    st.op == ReleaseStopNext or st.op == FailedStopNext,
    st' = { ...st,
      runs: false,
      op: if (st.op == ReleaseStopNext) ReleaseStopped else FailedStopped,
    },
  }

  // `record_stopped`. A release leaves the project the user's.
  action recordStopped = all {
    st.op == ReleaseStopped or st.op == FailedStopped,
    st' = { ...st,
      recorded: Stopped,
      holder: if (st.op == ReleaseStopped) User else st.holder,
      op: Free,
    },
  }

  // ---- Removing the workspace

  // The removal path moves the workspace out of ready before it takes the
  // gate, so a start that waits for the gate then refuses it.
  action removalBegins = all {
    st.workspace == Ready or st.workspace == Unready,
    st' = { ...st, workspace: Removing },
  }

  // `remove_containers`: a recorded project goes down with its volumes.
  action removeBegins = all {
    st.op == Free,
    st.workspace == Removing,
    st.recorded != NoRecord,
    st' = { ...st, op: DownNext },
  }

  // `compose down`, with the file or by the project's name.
  action composeDown = all {
    st.op == DownNext,
    st' = { ...st, exists: false, runs: false, op: DownRan },
  }

  action forgetProject = all {
    st.op == DownRan,
    st' = { ...st, recorded: NoRecord, holder: User, usersLease: false, op: Free },
  }

  // The rest of the removal goes once `remove_containers` returned.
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

  // ---- What happens around it

  // A `compose stop` or `down` fails, and its operation returns the error
  // with the record unchanged.
  action callFails = all {
    st.op == ReleaseStopNext or st.op == FailedStopNext or st.op == DownNext,
    st' = { ...st, op: Free },
  }

  // `give_containers_to_user`, as when a demo or the user takes it over.
  action giveToUser = all {
    st.op == Free,
    st.recorded != NoRecord,
    st' = { ...st, holder: User, usersLease: true },
  }

  // The daemon stops and starts again: the gate is free, and quarantine
  // fails a removal it cut off.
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

  // ---- Invariants

  // Shoal records a project before any `compose` call, so it never leaves
  // containers or volumes it has no record of.
  val projectIsRecorded = st.exists implies st.recorded != NoRecord

  // Services that run keep the project active, and with it the workspace
  // from cleanup.
  val runningIsActive = st.runs implies active(st.recorded)

  // A removed workspace leaves no project, recorded or running.
  val removedLeavesNothing =
    st.workspace == Removed implies (st.recorded == NoRecord and not(st.exists))

  // An acquisition returns the project only while its services run.
  val acquireReturnsRunning = not(st.returnedDown)

  // A release for the agent's end leaves a project the user took over.
  val agentReleaseSparesTheUser = not(st.stoppedUsers)

  val invariants = and {
    projectIsRecorded,
    runningIsActive,
    removedLeavesNothing,
    acquireReturnsRunning,
    agentReleaseSparesTheUser,
  }

  // ---- Scenarios

  // A restart between a release's `compose stop` and its record leaves the
  // project stopped, and the next acquisition starts it again.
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

  // An agent's acquisition of a project the user took over leaves it the
  // user's, so the agent's end does not stop it.
  run anAgentRenewalKeepsTheUsersProjectTest =
    init
      .then(acquire(Agent))
      .then(composeUp(true, true))
      .then(recordStarted)
      .then(giveToUser)
      .then(acquire(Agent))
      .expect(st.holder == User and invariants)

  // A removal that waits for the gate while the project starts takes it
  // down once the start returns.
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
