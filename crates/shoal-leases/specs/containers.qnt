// A workspace's Compose project, as `crates/shoal-leases/src/containers.rs`
// records and runs it, across daemon restarts, failed `compose` calls, an
// agent's end and the workspace's removal. Each operation holds the
// workspace's container gate from its read to its last write, so the model
// runs one at a time; a restart frees the gate. docs/design/leases.md
// (Containers) describes the project.
module containers {
  // ---- What the store records

  // The project's recorded state (`ContainerState`), or no record.
  type Recorded = NoRecord | Starting | Running | Failed | Stopped

  // Who holds the project: the user, or the workspace's agent, whose end
  // releases it.
  type Holder = User | Agent

  // The workspace, as the removal path moves it. A removal that fails, or
  // that a restart cuts off, leaves it failed until a retry.
  type Workspace = Ready | Removing | Unready | Removed

  // ---- The operation that holds the gate

  // What the running operation does next. A release stops the project and
  // records it stopped; `stop_failed_containers` does the same for a failed
  // `up`'s services.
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
    stoppedUsers: false,
  }

  // `ContainerState::active`: the project may hold services that run.
  pure def active(r: Recorded): bool = r == Starting or r == Running or r == Failed

  // ---- Acquiring

  // `start_containers` under the gate, for `holder`: a running project is
  // renewed (`record_renewed`) and returned as it is.
  action renew(holder: Holder): bool = all {
    st.op == Free,
    st.workspace == Ready,
    st.recorded == Running,
    st' = { ...st, holder: holder },
  }

  // Any other project is recorded starting before `compose up` runs
  // (`run_project`, `record_starting`).
  action recordStarting(holder: Holder): bool = all {
    st.op == Free,
    st.workspace == Ready,
    st.recorded != Running,
    st' = { ...st, recorded: Starting, holder: holder, op: UpNext },
  }

  // `start_containers`, which decides between the two by the record.
  action acquire(holder: Holder): bool = any { renew(holder), recordStarting(holder) }

  // `compose up`, which may fail after some services started.
  action composeUp = all {
    st.op == UpNext,
    nondet ok = Set(true, false).oneOf()
    nondet some = Set(true, false).oneOf()
    st' = { ...st,
      exists: true,
      runs: ok or some or st.runs,
      op: if (ok) UpSucceeded else UpFailed,
    },
  }

  // `record_started`: how `up` ended. A successful one returns the project.
  action recordStarted = all {
    st.op == UpSucceeded or st.op == UpFailed,
    st' = { ...st, recorded: if (st.op == UpSucceeded) Running else Failed, op: Free },
  }

  // ---- Stopping

  // `release_containers_held_by`: a release the user asks for, or one for
  // the agent's end that finds the agent still holding the project. It
  // stops an active project and leaves a stopped one.
  action releaseBegins(forAgent: bool): bool = all {
    st.op == Free,
    st.workspace == Ready,
    active(st.recorded),
    not(forAgent) or st.holder == Agent,
    st' = { ...st,
      op: ReleaseStopNext,
      stoppedUsers: st.stoppedUsers or (forAgent and st.holder == User),
    },
  }

  // `stop_failed_containers`, after setup's start failed.
  action stopFailedBegins = all {
    st.op == Free,
    st.recorded == Failed,
    st' = { ...st, op: FailedStopNext },
  }

  // `compose stop`.
  action composeStop = all {
    st.op == ReleaseStopNext or st.op == FailedStopNext,
    st' = { ...st,
      runs: false,
      op: if (st.op == ReleaseStopNext) ReleaseStopped else FailedStopped,
    },
  }

  // `record_released`, or `record_failed_stopped` for a failed `up`'s
  // services. A release leaves the project the user's.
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
    st' = { ...st, recorded: NoRecord, holder: User, op: Free },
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
    st' = { ...st, holder: User },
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
    composeUp,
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

  // A release for the agent's end leaves a project the user took over.
  val agentReleaseSparesTheUser = not(st.stoppedUsers)

  val invariants = and {
    projectIsRecorded,
    runningIsActive,
    removedLeavesNothing,
    agentReleaseSparesTheUser,
  }

  // ---- Scenarios

  // A removal that waits for the gate while the project starts takes it
  // down once the start returns.
  run aRemovalTakesDownAProjectThatStartedMeanwhileTest =
    init
      .then(acquire(Agent))
      .then(removalBegins)
      .then(composeUp)
      .then(recordStarted)
      .then(removeBegins)
      .then(composeDown)
      .then(forgetProject)
      .then(removalEnds)
      .expect(st.workspace == Removed and invariants)
}
