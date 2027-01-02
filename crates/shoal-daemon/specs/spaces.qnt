// `decide` is the one in `crates/shoal-agents/src/executions/decide.rs`.
module spaces {
  import presence.* from "../../shoal-protocol/specs/presence"
  import moveSteps.* from "../../shoal-spaces/specs/moves"


  type SleepReason =
    | SleptIdle
    | MakingRoom
    | TurnRetry
    | SleptBlocked
    | Protection
    | OutsideSignal
    | Shutdown

  type StopCause =
    | UserStop
    | OwnExit
    | CrashSignal
    | SpaceRemoved
    | MovedAway
    | WorkDone
    | RestartFailed
    | Lost

  // Models `exit::exit`.
  pure def leavesLastSession(c: StopCause): bool =
    c == UserStop or c == OwnExit or c == CrashSignal

  pure def isRecoveryRecord(a: Agent): bool = match a {
    | Stopped(c) => not(leavesLastSession(c)) and c != Lost
    | _ => false
  }

  // Models `keep_wrapper_restore`.
  pure def resumed(a: Agent): Agent = match a {
    | Stopped(c) => RestoreQueued(if (leavesLastSession(c)) LastSession else EndsWithAssignment)
    | Asleep(r) => RestoreQueued(lifetimeOf(r))
    | RestoreQueued(c) => a
    | _ => RestoreQueued(EndsWithAssignment)
  }

  // Models `adopt_orphaned_restores`.
  pure def sleepLifetime(r: SleepReason, wrapper: bool): RestoreLifetime =
    if (wrapper) lifetimeOf(r) else EndsWithAssignment

  // Models `Record::elsewhere`.
  pure def imported(a: Agent): Agent = match a {
    | RestoreStarting(c) => if (c == LastSession) Stopped(UserStop) else Stopped(MovedAway)
    | _ => if (isLaunch(a)) NoAgent else a
  }

  type RestoreLifetime = SurvivesDone | EndsWithAssignment | LastSession

  type Agent =
    | NoAgent
    | LaunchQueued
    | LaunchStarting
    | LaunchFailed
    | RestoreQueued(RestoreLifetime)
    | RestoreStarting(RestoreLifetime)
    | Working
    | Waiting
    | Idle
    | Restarting
    | Unknown
    | Asleep(SleepReason)
    | Stopped(StopCause)

  type Work = Open | Done(bool)

  // Models `Removal`.
  type Removal = NotRemoving | Manual | Completed | UnderCompleted | ByParent

  // Models `shoal_spaces::tasks`.
  type JobSpace = NoJobSpace | JobTask | JobWorkspace | JobTaskClaimed

  type State = {
    presence: str -> (str -> Presence),
    agent: str -> Agent,
    agentAt: str -> str,
    work: str -> Work,
    blocked: str -> bool,
    waitingThread: str -> bool,
    closedByDone: str -> bool,
    closedByRemoval: str -> bool,
    removal: str -> (str -> Removal),
    movePhase: str -> MovePhase,
    // Models `stopped_since`.
    savedBeforeMove: str -> bool,
    parent: str -> str,
    // Models `claim_waiting`.
    prepForAgent: str -> bool,
    // Models `admit_explicit_preparation`, `claim_waiting`.
    prepStopped: str -> bool,
    // Models `unready_base_space`, `unready_copy_source`.
    spaceWaits: str -> bool,
    // Models `return_recovery_starts`, `restores_on_recovery`.
    recoveryRestore: str -> bool,
    // Models `restore_wake`, `restore_due`.
    blockedRestore: str -> bool,
    wakingAlert: str -> bool,
    // Models `BlockedStop::WaitsForUser`.
    userWaits: str -> bool,
    // Models `end_failed_start`, `hub_waits`.
    hubWait: str -> bool,
    // Models `pause_agent_execution`.
    wrapperWaits: str -> bool,
    resumeOnReady: str -> bool,
    pooled: str -> bool,
    // Models `shoal_spaces::tasks`.
    seedBuild: str -> (str -> bool),
    taskSpaces: str -> int,
    jobEntry: str -> (str -> bool),
    jobSpace: str -> (str -> JobSpace),
    jobRuns: str -> (str -> bool),
  }


  pure val MACHINES = Set("m1", "m2")
  pure val REPOSITORIES = Set("r1", "r2")
  pure val JOBS = Set("j1", "j2")
  pure val SPACES = Set("lead", "work", "sub", "solo")
  pure val INITIAL_PARENT = Map("work" -> "lead", "sub" -> "work")
  pure val CHATS = Set("lead")

  pure def isChat(s: str): bool = CHATS.contains(s)

  var st: State


  def parentOf(s: str): str = st.parent.get(s)
  def attached(s: str): bool = parentOf(s) != ""
  def children(s: str): Set[str] = SPACES.filter(c => parentOf(c) == s)
  def above(s: str): Set[str] =
    1.to(SPACES.size()).fold((s, Set()), (walk, _) =>
      if (attached(walk._1)) (parentOf(walk._1), walk._2.union(Set(parentOf(walk._1))))
      else walk
    )._2
  def below(s: str): Set[str] = SPACES.filter(d => above(d).contains(s))


  pure def runs(a: Agent): bool =
    a == Working or a == Waiting or a == Idle or a == Restarting or a == Unknown
  pure def isLaunch(a: Agent): bool =
    a == LaunchQueued or a == LaunchStarting or a == LaunchFailed
  pure def isStarting(a: Agent): bool = match a {
    | LaunchStarting => true
    | RestoreStarting(_) => true
    | _ => false
  }
  pure def isQueuedRestore(a: Agent): bool = match a {
    | RestoreQueued(_) => true
    | _ => false
  }
  pure def isAsleep(a: Agent): bool = match a {
    | Asleep(_) => true
    | _ => false
  }
  pure def isStopped(a: Agent): bool = match a {
    | Stopped(_) => true
    | _ => false
  }
  pure def isDown(a: Agent): bool = a == NoAgent or isStopped(a)
  pure def isSaved(a: Agent): bool = isStopped(a) or isAsleep(a)
  // Models `ends_with_assignment`.
  pure def lifetimeOf(r: SleepReason): RestoreLifetime =
    if (r == SleptIdle or r == MakingRoom or r == TurnRetry) SurvivesDone else EndsWithAssignment
  pure def isDone(w: Work): bool = w != Open
  pure def unattended(r: Removal): bool = r == Completed or r == UnderCompleted

  def at(m: str, s: str): Presence = st.presence.get(m).get(s)
  def gone(s: str): bool = MACHINES.forall(m => not(isLive(at(m, s))))
  def agentOf(s: str): Agent = st.agent.get(s)
  def home(s: str): Presence = at(st.agentAt.get(s), s)
  def isHome(m: str, s: str): bool = st.agentAt.get(s) == m
  def removalAt(m: str, s: str): Removal = st.removal.get(m).get(s)


  def takesClaimsAnywhere(s: str): bool = home(s) == Ready
  // Models `require_ready_space`.
  def takesCompletion(m: str, s: str): bool =
    if (isChat(s)) isLive(at(m, s)) and not(isMoving(at(m, s))) and at(m, s) != Restoring
    else at(m, s) == Ready
  def takesCompletionAnywhere(s: str): bool = takesCompletion(st.agentAt.get(s), s)
  // Models `moving_spaces`.
  def takesAgents(s: str): bool = home(s) == Ready or isBusy(home(s))
  // Models `ExecutionKindExt::reserve`, `Home::reserve`.
  def takesRegistration(s: str): bool = home(s) == Ready
  // Models `ensure_parent`, `ready_parent`.
  def takesChildren(m: str, p: str): bool =
    if (isChat(p)) isLive(at(m, p)) and not(isRemoving(at(m, p))) and not(isMoving(at(m, p)))
    else at(m, p) == Ready

  // Models `keep_reason`, `end_start`.
  def ownKept(s: str): bool = or {
    st.waitingThread.get(s),
    agentOf(s) == LaunchQueued or agentOf(s) == LaunchStarting,
  }

  def completedAbove(m: str, s: str): bool =
    above(s).exists(a => isLive(at(m, a)) and st.work.get(a) == Done(true))


  def setPresence(m: str, s: str, p: Presence): str -> (str -> Presence) =
    st.presence.setBy(m, here => here.set(s, p))
  def setAgent(s: str, a: Agent): str -> Agent = st.agent.set(s, a)


  pure val initialState: State = {
    presence: MACHINES.mapBy(m => SPACES.mapBy(s => Absent)),
    agent: SPACES.mapBy(s => NoAgent),
    agentAt: SPACES.mapBy(s => "m1"),
    work: SPACES.mapBy(s => Open),
    blocked: SPACES.mapBy(s => false),
    waitingThread: SPACES.mapBy(s => false),
    closedByDone: SPACES.mapBy(s => false),
    closedByRemoval: SPACES.mapBy(s => false),
    removal: MACHINES.mapBy(m => SPACES.mapBy(s => NotRemoving)),
    movePhase: SPACES.mapBy(s => NoMove),
    savedBeforeMove: SPACES.mapBy(s => false),
    parent: SPACES.mapBy(s => if (INITIAL_PARENT.keys().contains(s)) INITIAL_PARENT.get(s) else ""),
    prepForAgent: SPACES.mapBy(s => false),
    prepStopped: SPACES.mapBy(s => false),
    spaceWaits: SPACES.mapBy(s => false),
    recoveryRestore: SPACES.mapBy(s => false),
    blockedRestore: SPACES.mapBy(s => false),
    wakingAlert: SPACES.mapBy(s => false),
    userWaits: SPACES.mapBy(s => false),
    hubWait: SPACES.mapBy(s => false),
    wrapperWaits: SPACES.mapBy(s => false),
    resumeOnReady: SPACES.mapBy(s => false),
    pooled: SPACES.mapBy(s => false),
    seedBuild: MACHINES.mapBy(m => REPOSITORIES.mapBy(r => false)),
    taskSpaces: MACHINES.mapBy(m => 0),
    jobEntry: MACHINES.mapBy(m => JOBS.mapBy(j => false)),
    jobSpace: MACHINES.mapBy(m => JOBS.mapBy(j => NoJobSpace)),
    jobRuns: MACHINES.mapBy(m => JOBS.mapBy(j => false)),
  }

  action init = st' = initialState


  def mayCreate(m: str, s: str): bool = and {
    at(m, s) == Absent,
    gone(s),
    not(st.pooled.get(s)),
    not(attached(s)) or takesChildren(m, parentOf(s)),
  }

  def created(m: str, s: str, withAgent: bool, waits: bool): State = { ...st,
    presence: setPresence(m, s,
      if (isChat(s)) Ready else Preparing(if (waits) AwaitingBlockers else SettingUp)),
    agent: setAgent(s, if (withAgent) LaunchQueued else NoAgent),
    agentAt: st.agentAt.set(s, m),
    prepForAgent: st.prepForAgent.set(s, withAgent),
    prepStopped: st.prepStopped.set(s, false),
    spaceWaits: st.spaceWaits.set(s, false),
  }

  action create(m: str, s: str, withAgent: bool, waits: bool): bool = all {
    mayCreate(m, s),
    st' = created(m, s, withAgent, waits),
  }

  def mayClaimPreparation(m: str, s: str): bool = and {
    isHome(m, s),
    at(m, s) == Preparing(AwaitingBlockers),
    not(st.prepStopped.get(s)),
    not(st.spaceWaits.get(s)),
    not(st.blocked.get(s)),
    not(st.prepForAgent.get(s)) or agentOf(s) == LaunchQueued,
  }

  action blockersLetPreparationGo(m: str, s: str): bool = all {
    mayClaimPreparation(m, s),
    st' = { ...st, presence: setPresence(m, s, Preparing(SettingUp)) },
  }

  action waitedSpaceUnready(m: str, s: str): bool = all {
    at(m, s) == Preparing(AwaitingBlockers),
    not(st.spaceWaits.get(s)),
    st' = { ...st, spaceWaits: st.spaceWaits.set(s, true) },
  }

  action waitedSpaceSettles(s: str): bool = all {
    st.spaceWaits.get(s),
    st' = { ...st, spaceWaits: st.spaceWaits.set(s, false) },
  }

  action setupEnds(m: str, s: str): bool = all {
    at(m, s) == Preparing(SettingUp),
    st' = { ...st, presence: setPresence(m, s, Ready) },
  }

  action setupFails(m: str, s: str): bool = all {
    at(m, s) == Preparing(SettingUp),
    st' = { ...st,
      presence: setPresence(m, s, Failed),
      resumeOnReady: if (isHome(m, s)) st.resumeOnReady.set(s, false) else st.resumeOnReady,
    },
  }

  def hasExecution(s: str): bool = or {
    runs(agentOf(s)),
    st.wrapperWaits.get(s) and (isAsleep(agentOf(s)) or isQueuedRestore(agentOf(s))
      or agentOf(s) == RestoreStarting(EndsWithAssignment) or agentOf(s) == RestoreStarting(SurvivesDone)),
  }

  // Models `SetupWorkspace`, `ExecutionKindExt::reserve`.
  def acceptsSetup(m: str, s: str): bool = and {
    not(isChat(s)),
    at(m, s) == Ready or at(m, s) == Failed
      or at(m, s) == Preparing(AwaitingBlockers) and st.prepStopped.get(s),
  }

  def maySetUp(m: str, s: str): bool = and {
    acceptsSetup(m, s),
    at(m, s) != Preparing(AwaitingBlockers) or not(st.spaceWaits.get(s)),
    not(hasExecution(s)),
  }

  action runSetup(m: str, s: str): bool = all {
    maySetUp(m, s),
    st' = { ...st, presence: setPresence(m, s, Preparing(SettingUp)) },
  }

  def mayReserve(m: str, s: str): bool = and {
    not(isChat(s)),
    at(m, s) == Ready or at(m, s) == Failed,
  }

  action reserve(m: str, s: str): bool = all {
    mayReserve(m, s),
    st' = { ...st, presence: setPresence(m, s, Busy({ returnsToFailed: at(m, s) == Failed })) },
  }

  action operationEnds(m: str, s: str): bool = all {
    isBusy(at(m, s)),
    st' = { ...st,
      presence: setPresence(m, s, if (at(m, s) == Busy({ returnsToFailed: true })) Failed else Ready),
    },
  }


  def startRemoval(m: str, s: str, why: Removal): State = { ...st,
    presence: setPresence(m, s, Removing(priorOf(at(m, s)))),
    removal: st.removal.setBy(m, here => here.set(s, why)),
    resumeOnReady: if (isHome(m, s)) st.resumeOnReady.set(s, false) else st.resumeOnReady,
  }

  def mayRemove(m: str, s: str): bool = and {
    Set(Ready, Failed, Preparing(AwaitingBlockers)).contains(at(m, s)),
  }

  action remove(m: str, s: str): bool = all {
    mayRemove(m, s),
    st' = startRemoval(m, s, Manual),
  }

  // Models `cleanup_completed`.
  def cleanupEligible(m: str, s: str): bool = and {
    isHome(m, s),
    at(m, s) == Ready,
    st.work.get(s) == Done(true),
    not(ownKept(s)),
  }

  action cleanupDue(m: str, s: str): bool = all {
    cleanupEligible(m, s),
    st' = startRemoval(m, s, Completed),
  }

  // Models `sweep_under_completed`.
  def maySweepUnder(m: str, s: str): bool = and {
    isHome(m, s),
    at(m, s) == Ready,
    completedAbove(m, s),
    not(ownKept(s)),
    children(s).forall(c => gone(c)),
  }

  action underCompletedDue(m: str, s: str): bool = all {
    maySweepUnder(m, s),
    st' = startRemoval(m, s, UnderCompleted),
  }

  // Models `check_space_removal`.
  def removalStillHolds(m: str, s: str): bool = and {
    not(unattended(removalAt(m, s))) or not(ownKept(s)),
    removalAt(m, s) != Completed or st.work.get(s) == Done(true),
    removalAt(m, s) != UnderCompleted or completedAbove(m, s),
  }

  // Models `Removal::Parent`.
  def mayCascade(m: str, c: str): bool = and {
    attached(c),
    isRemoving(at(m, parentOf(c))),
    stoppedForRemoval(parentOf(c)),
    removalStillHolds(m, parentOf(c)),
    at(m, c) == Ready or at(m, c) == Failed,
  }

  action cascade(m: str, c: str): bool = all {
    mayCascade(m, c),
    st' = startRemoval(m, c, ByParent),
  }

  // Models `stop_executions`, `Protected::Stop`.
  pure def keptUntilRecordGoes(a: Agent): bool = or {
    a == LaunchQueued,
    a == LaunchStarting,
    a == LaunchFailed,
    a == RestoreQueued(EndsWithAssignment),
    a == RestoreQueued(LastSession),
    a == RestoreStarting(EndsWithAssignment),
    a == RestoreStarting(LastSession),
    isAsleep(a),
  }
  def stoppedForRemoval(s: str): bool =
    isDown(agentOf(s)) or keptUntilRecordGoes(agentOf(s)) and not(hasExecution(s))

  action removalStopsAgent(m: str, s: str): bool = all {
    isRemoving(at(m, s)),
    st.agentAt.get(s) == m,
    not(stoppedForRemoval(s)),
    val a = agentOf(s)
    st' = { ...st,
      agent: setAgent(s,
        if (isLaunch(a)) NoAgent
        else if (a == RestoreStarting(LastSession)) Stopped(UserStop)
        else Stopped(SpaceRemoved)),
    },
  }

  def mayEndRemoval(m: str, s: str): bool = and {
    isRemoving(at(m, s)),
    st.agentAt.get(s) != m or stoppedForRemoval(s),
    below(s).forall(c => gone(c)),
    removalStillHolds(m, s),
  }

  def removedHome(s: str): State = { ...st,
    work: st.work.set(s, Open),
    blocked: st.blocked.set(s, false),
    waitingThread: st.waitingThread.set(s, false),
    closedByRemoval: st.closedByRemoval.set(s,
      st.closedByRemoval.get(s) or st.waitingThread.get(s)),
    closedByDone: st.closedByDone.set(s, false),
  }

  // Models `saved_agents`.
  pure def afterRecordGoes(a: Agent): Agent =
    if (isLaunch(a)) NoAgent
    else if (a == RestoreQueued(LastSession) or a == RestoreStarting(LastSession)) Stopped(UserStop)
    else if (keptUntilRecordGoes(a)) Stopped(SpaceRemoved)
    else a

  action removalEnds(m: str, s: str): bool = all {
    mayEndRemoval(m, s),
    val dropped = if (isHome(m, s))
      { ...removedHome(s), agent: setAgent(s, afterRecordGoes(agentOf(s))) } else st
    st' = { ...dropped,
      presence: setPresence(m, s, Removed),
      removal: st.removal.setBy(m, here => here.set(s, NotRemoving)),
    },
  }

  pure def releasedTo(p: Presence, toFailed: bool): Presence =
    if (toFailed) Failed
    else match p {
      | Removing(r) => restoredFrom(r)
      | _ => p
    }

  action removalFails(m: str, s: str, toFailed: bool): bool = all {
    isRemoving(at(m, s)),
    not(isChat(s)) or not(toFailed),
    st' = { ...st,
      presence: setPresence(m, s, releasedTo(at(m, s), toFailed)),
      removal: st.removal.setBy(m, here => here.set(s, NotRemoving)),
    },
  }

  def removedHere(m: str, s: str): bool = at(m, s) == Removed

  action restore(m: str, s: str, resume: bool): bool =
    restoreBelow(m, s, if (attached(s) and takesChildren(m, parentOf(s))) parentOf(s) else "", resume)

  def mayPlace(m: str, s: str, p: str): bool = p == "" or and {
    p != s,
    not(below(s).contains(p)),
    takesChildren(m, p),
  }

  action restoreBelow(m: str, s: str, p: str, resume: bool): bool = all {
    mayPlace(m, s, p),
    removedHere(m, s),
    gone(s),
    st' = { ...st,
      presence: setPresence(m, s, Restoring),
      agentAt: st.agentAt.set(s, m),
      resumeOnReady: st.resumeOnReady.set(s, resume),
      parent: st.parent.set(s, p),
    },
  }

  action restoreEnds(m: str, s: str): bool = all {
    at(m, s) == Restoring,
    st' = { ...st,
      presence: setPresence(m, s, if (isChat(s)) Ready else Preparing(SettingUp)),
      waitingThread: st.waitingThread.set(s,
        st.waitingThread.get(s) or st.closedByRemoval.get(s)),
      closedByRemoval: st.closedByRemoval.set(s, false),
    },
  }

  // Models `stopped::insert`.
  action reopenedResumes(m: str, s: str): bool = all {
    st.resumeOnReady.get(s),
    st.agentAt.get(s) == m,
    at(m, s) == Ready,
    val resumedHere = if (isSaved(agentOf(s))) queueSaved(s, resumed(agentOf(s))) else st
    st' = { ...resumedHere, resumeOnReady: st.resumeOnReady.set(s, false) },
  }


  def heldOn(m: str, s: str): bool = isRemoving(at(m, s)) or isMoving(at(m, s))

  // Models `tree::reparent`.
  def mayReparent(m: str, s: str, p: str): bool = and {
    isHome(m, s),
    isLive(at(m, s)),
    not(heldOn(m, s)),
    not(attached(s)) or not(heldOn(m, parentOf(s))),
    p != parentOf(s),
    mayPlace(m, s, p),
  }

  action reparent(m: str, s: str, p: str): bool = all {
    mayReparent(m, s, p),
    st' = { ...st, parent: st.parent.set(s, p) },
  }


  def moveSource(m: str, s: str): bool = Set(Ready, Failed).contains(at(m, s))

  action moveStarts(s: str, src: str, dst: str): bool = all {
    src != dst,
    not(attached(s)),
    below(s).forall(c => gone(c)),
    moveSource(src, s),
    st.agentAt.get(s) == src,
    canOpen(at(dst, s)),
    st' = { ...st,
      presence: setPresence(src, s, Moving({ destination: dst })),
      movePhase: st.movePhase.set(s, Packing),
      savedBeforeMove: st.savedBeforeMove.set(s, not(runs(agentOf(s)))),
    },
  }

  // Models `stop_space`, `Protected::Stop`, `Keep::Records`, `cancel_launches`.
  def unregisteredStart(s: str): bool =
    agentOf(s) == RestoreStarting(EndsWithAssignment) or agentOf(s) == RestoreStarting(LastSession)
      or agentOf(s) == RestoreStarting(SurvivesDone) and not(st.wrapperWaits.get(s))

  def mayStopForMove(src: str, s: str): bool = and {
    isMoving(at(src, s)),
    not(mayHaveLeft(st.movePhase.get(s))),
    not(isDown(agentOf(s))),
    not(isLaunch(agentOf(s))),
    not(unregisteredStart(s)) or hasExecution(s),
  }

  pure def cancelledRestore(a: Agent): Agent = match a {
    | RestoreQueued(c) => if (c == LastSession) Stopped(UserStop) else Stopped(MovedAway)
    | RestoreStarting(c) => if (c == LastSession) Stopped(UserStop) else Stopped(MovedAway)
    | Asleep(_) => Stopped(MovedAway)
    | _ => a
  }

  action moveStopsAgent(src: str, s: str): bool = all {
    mayStopForMove(src, s),
    st' = { ...st,
      agent: setAgent(s, if (runs(agentOf(s))) Stopped(MovedAway) else cancelledRestore(agentOf(s))),
    },
  }

  def mayImport(s: str, src: str, dst: str): bool = and {
    at(src, s) == Moving({ destination: dst }),
    not(mayHaveLeft(st.movePhase.get(s))),
    isDown(agentOf(s)) or isLaunch(agentOf(s)) or unregisteredStart(s) and not(hasExecution(s)),
    canOpen(at(dst, s)),
  }

  action importArrives(s: str, src: str, dst: str, resume: bool): bool = all {
    mayImport(s, src, dst),
    st' = { ...st,
      presence: setPresence(dst, s, Restoring),
      agent: setAgent(s, imported(agentOf(s))),
      resumeOnReady: st.resumeOnReady.set(s, resume),
      agentAt: st.agentAt.set(s, dst),
      work: st.work.set(s, Open),
      blocked: st.blocked.set(s, false),
      movePhase: st.movePhase.set(s,
        afterEvent(afterEvent(st.movePhase.get(s), PackageWritten), DestinationHas)),
    },
  }

  action sourceEnds(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    st.movePhase.get(s) == Delivered,
    st' = { ...st, presence: setPresence(src, s, Removed) },
  }

  action sourceStays(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    st.movePhase.get(s) == Delivered,
    st' = { ...st, presence: setPresence(src, s, Ready) },
  }

  // Models `stays_here`, `stopped_since`.
  action moveAborts(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    not(mayHaveLeft(st.movePhase.get(s))),
    val savedSince = isStopped(agentOf(s)) and not(st.savedBeforeMove.get(s))
    val restored = if (savedSince) queueSaved(s, resumed(agentOf(s))) else st
    st' = { ...restored, presence: setPresence(src, s, Ready) },
  }


  // Models `pool_start`.
  action poolStart(s: str): bool = all {
    not(st.pooled.get(s)),
    MACHINES.forall(m => at(m, s) == Absent),
    st' = { ...st, pooled: st.pooled.set(s, true) },
  }

  action editPooledBlockers(s: str, waits: bool): bool = all {
    st.pooled.get(s),
    st' = { ...st, blocked: st.blocked.set(s, waits) },
  }

  action poolCancelled(s: str): bool = all {
    st.pooled.get(s),
    st' = { ...st, pooled: st.pooled.set(s, false), blocked: st.blocked.set(s, false) },
  }

  // Models `record_granted`.
  action poolClaimed(s: str, dst: str): bool = all {
    st.pooled.get(s),
    gone(s),
    canOpen(at(dst, s)),
    not(attached(s)) or takesChildren(dst, parentOf(s)),
    st' = { ...created(dst, s, true, st.blocked.get(s)), pooled: st.pooled.set(s, false) },
  }


  pure def admitted(a: Agent): Agent = match a {
    | RestoreQueued(c) => RestoreStarting(c)
    | _ => LaunchStarting
  }

  def mayAdmit(s: str): bool = and {
    takesAgents(s),
    agentOf(s) == LaunchQueued or isQueuedRestore(agentOf(s)),
    agentOf(s) != LaunchQueued or not(st.blocked.get(s)),
    not(isQueuedRestore(agentOf(s)) and st.blockedRestore.get(s) and st.blocked.get(s)
      and not(st.wakingAlert.get(s))),
    not(isQueuedRestore(agentOf(s)) and st.hubWait.get(s)),
  }

  action admit(s: str): bool = all {
    mayAdmit(s),
    st' = { ...st,
      agent: setAgent(s, admitted(agentOf(s))),
    },
  }

  // Models `decide` of `Started` while `Starting`.
  action registers(s: str): bool = all {
    takesRegistration(s),
    isStarting(agentOf(s)),
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  action startFails(s: str): bool = all {
    agentOf(s) == LaunchStarting,
    st' = { ...st, agent: setAgent(s, LaunchFailed) },
  }

  // Models `after_failure`.
  action restoreFindsHubOutOfReach(s: str): bool = all {
    agentOf(s) == RestoreStarting(EndsWithAssignment),
    st' = { ...st,
      agent: setAgent(s, RestoreQueued(EndsWithAssignment)),
      hubWait: st.hubWait.set(s, true),
    },
  }

  action reachesHub(m: str): bool = all {
    SPACES.exists(s => st.hubWait.get(s) and st.agentAt.get(s) == m),
    st' = { ...st,
      hubWait: st.hubWait.keys().mapBy(s => st.hubWait.get(s) and st.agentAt.get(s) != m),
    },
  }

  // Models `fail_unadmittable`.
  action neverAdmitted(s: str): bool = all {
    takesAgents(s),
    agentOf(s) == LaunchQueued,
    st' = { ...st, agent: setAgent(s, LaunchFailed) },
  }

  action turnStarts(s: str): bool = all {
    agentOf(s) == Idle,
    st' = { ...st,
      agent: setAgent(s, Working),
      wakingAlert: st.wakingAlert.set(s, false),
    },
  }

  action alertArrives(s: str): bool = all {
    not(gone(s)),
    st' = { ...st, wakingAlert: st.wakingAlert.set(s, true) },
  }

  action userEngages(s: str): bool = all {
    not(gone(s)),
    st' = { ...st, userWaits: st.userWaits.set(s, true) },
  }

  action userWaitPasses(s: str): bool = all {
    agentOf(s) == Idle,
    st.userWaits.get(s),
    st' = { ...st, userWaits: st.userWaits.set(s, false) },
  }

  action turnEnds(s: str): bool = all {
    agentOf(s) == Working,
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  action asksUser(s: str): bool = all {
    agentOf(s) == Working,
    st' = { ...st, agent: setAgent(s, Waiting) },
  }

  action userAnswers(s: str): bool = all {
    agentOf(s) == Waiting,
    st' = { ...st, agent: setAgent(s, Working) },
  }

  // Models `BlockedStop`.
  def maySleepBlocked(s: str): bool = and {
    agentOf(s) == Idle,
    st.blocked.get(s),
    not(st.wakingAlert.get(s)),
    not(st.userWaits.get(s)),
  }

  // Models `decide` of `StopAsked` while `Running`.
  def maySleep(s: str, reason: SleepReason): bool = and {
    or {
      agentOf(s) == Idle and (reason == SleptIdle or reason == MakingRoom),
      reason == SleptBlocked and maySleepBlocked(s),
      agentOf(s) == Working and reason == TurnRetry,
    },
  }

  action sleeps(s: str, reason: SleepReason): bool = all {
    maySleep(s, reason),
    st' = { ...st,
      agent: setAgent(s, Asleep(reason)),
      wrapperWaits: st.wrapperWaits.set(s, true),
    },
  }

  // Models `decide` of `StopAsked` and `Paused` while `Running`.
  action stopsFromOutside(s: str, reason: SleepReason): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    reason == Protection or reason == OutsideSignal,
    st' = { ...st,
      agent: setAgent(s, Asleep(reason)),
      wrapperWaits: st.wrapperWaits.set(s, true),
    },
  }

  // Models `queue_requested_restores`, `stopped::insert`.
  def mayWake(s: str): bool = and {
    takesAgents(s),
    st.wrapperWaits.get(s) or home(s) == Ready,
    match agentOf(s) {
      | Asleep(r) => and {
          r != SleptBlocked or not(st.blocked.get(s)) or st.wakingAlert.get(s),
          sleepLifetime(r, st.wrapperWaits.get(s)) == SurvivesDone or not(isDone(st.work.get(s))),
        }
      | _ => false
    },
  }

  pure def woken(a: Agent, wrapper: bool): Agent = match a {
    | Asleep(r) => RestoreQueued(sleepLifetime(r, wrapper))
    | _ => a
  }

  // Models `decide` of `Admitted` and `Wake` while `Waiting`.
  action wakes(s: str): bool = all {
    mayWake(s),
    st' = { ...st,
      agent: setAgent(s, woken(agentOf(s), st.wrapperWaits.get(s))),
      recoveryRestore: st.recoveryRestore.set(s, agentOf(s) == Asleep(Protection)),
      blockedRestore: st.blockedRestore.set(s, true),
      hubWait: st.hubWait.set(s, false),
    },
  }

  // Models `cancel_stopped_restores`, `exit::exit`.
  def ended(s: str, cause: StopCause): Agent =
    if (leavesLastSession(cause) and isDone(st.work.get(s))) NoAgent else Stopped(cause)

  // Models `check_stop`.
  def takesStop(s: str): bool =
    if (isChat(s)) isLive(home(s))
    else home(s) == Ready or home(s) == Failed or home(s) == Preparing(AwaitingBlockers)
      or isMoving(home(s))

  // Models `decide` of `StopAsked` while `Running` or `Waiting`.
  def mayStop(s: str): bool = and {
    takesStop(s),
    or {
      runs(agentOf(s)),
      isAsleep(agentOf(s)),
      agentOf(s) == LaunchQueued,
      isQueuedRestore(agentOf(s)),
      isStarting(agentOf(s)) and not(isLaunch(agentOf(s))),
      isRecoveryRecord(agentOf(s)),
      // Models `cancel_launches_while_preparation_waits`.
      home(s) == Preparing(AwaitingBlockers),
    },
  }

  action userStops(s: str): bool = all {
    mayStop(s),
    st' = { ...st,
      // Models `keep_stopped_as_last_sessions`.
      agent: setAgent(s,
        if (agentOf(s) == LaunchQueued or agentOf(s) == NoAgent) NoAgent else Stopped(UserStop)),
      prepStopped: if (home(s) == Preparing(AwaitingBlockers)) st.prepStopped.set(s, true)
        else st.prepStopped,
    },
  }

  // Models `decide` of `Finished` while `Running` or `Stopping`,
  // `ends_for_stop` and `exit::exit`.
  action exits(s: str, cause: StopCause): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    leavesLastSession(cause),
    st' = { ...st, agent: setAgent(s, ended(s, cause)) },
  }

  def withdrawCompletion(s: str): State = { ...st,
    work: st.work.set(s, Open),
    waitingThread: st.waitingThread.set(s, st.waitingThread.get(s) or st.closedByDone.get(s)),
    closedByDone: st.closedByDone.set(s, false),
  }

  // Models `reopen_for_resume`.
  def resumable(p: Presence): bool = and {
    isLive(p),
    p != Failed,
    p != Restoring,
    not(isPreparing(p)),
    not(isRemoving(p)),
    not(isMoving(p)),
  }

  // Models `ensure_recordable`, `stopped::insert`.
  def mayResume(s: str): bool = and {
    resumable(home(s)),
    home(s) == Ready,
    or {
      agentOf(s) == LaunchFailed,
      isSaved(agentOf(s)),
      isQueuedRestore(agentOf(s)),
      // Models `stopped::insert`, `keep_wrapper_restore`.
      isStarting(agentOf(s)) and not(isLaunch(agentOf(s))),
    },
  }

  // Models `add_stopped_restore`, `reopening::reopen`, `queue_stopped_restore`,
  // `keep_wrapper_restore`.
  def resumedIn(s: str): Agent = match agentOf(s) {
    | Asleep(r) => RestoreQueued(sleepLifetime(r, st.wrapperWaits.get(s)))
    | RestoreStarting(_) => agentOf(s)
    | _ => resumed(agentOf(s))
  }

  def queueSaved(s: str, restore: Agent): State = {
    val withdrawn = if (isDone(st.work.get(s))) withdrawCompletion(s) else st
    { ...withdrawn,
      agent: setAgent(s, restore),
      recoveryRestore: st.recoveryRestore.set(s, false),
      blockedRestore: st.blockedRestore.set(s, false),
      hubWait: st.hubWait.set(s, false),
      wrapperWaits: st.wrapperWaits.set(s,
        (isAsleep(agentOf(s)) or isQueuedRestore(agentOf(s))
          or isStarting(agentOf(s)) and not(isLaunch(agentOf(s)))) and st.wrapperWaits.get(s)),
    }
  }

  action userResumes(s: str): bool = all {
    mayResume(s),
    val resumed = if (agentOf(s) == LaunchFailed) { ...st, agent: setAgent(s, LaunchQueued) }
      else queueSaved(s, resumedIn(s))
    st' = { ...resumed, userWaits: st.userWaits.set(s, true) },
  }

  // Models `decide` of `StopAsked` while `Running`.
  def mayRestart(s: str): bool = and {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
  }

  action restartBegins(s: str): bool = all {
    mayRestart(s),
    st' = { ...st, agent: setAgent(s, Restarting) },
  }

  // Models `decide` of `Settled` while `Waiting`.
  action restartEnds(s: str): bool = all {
    agentOf(s) == Restarting,
    takesRegistration(s),
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  // Models `decide` of a failed step while `Waiting`.
  action restartFails(s: str): bool = all {
    agentOf(s) == Restarting,
    st' = { ...st, agent: setAgent(s, Stopped(RestartFailed)) },
  }

  // Models `restarts::record`.
  pure def quarantined(chat: bool, p: Presence): Presence =
    if (chat) (if (isRemoving(p) or p == Restoring) Ready else p)
    else match p {
    | Preparing(stage) => if (stage == SettingUp) Failed else p
    | Busy(_) => Failed
    | Removing(_) => Failed
    | Restoring => Failed
    | _ => p
  }

  action daemonCrashes(m: str): bool = all {
    SPACES.exists(s => isLive(at(m, s))),
    st' = { ...st,
      presence: st.presence.setBy(m, here => here.keys().mapBy(s => quarantined(isChat(s), here.get(s)))),
      removal: st.removal.setBy(m, here => here.keys().mapBy(s =>
        if (isRemoving(at(m, s))) NotRemoving else here.get(s))),
      // Models `remove_leftover_tasks`.
      seedBuild: st.seedBuild.set(m, REPOSITORIES.mapBy(r => false)),
      taskSpaces: st.taskSpaces.set(m, 0),
      jobEntry: st.jobEntry.set(m, JOBS.mapBy(j =>
        st.jobEntry.get(m).get(j)
          and st.jobSpace.get(m).get(j) == JobTask)),
      jobSpace: st.jobSpace.set(m, JOBS.mapBy(j =>
        if (Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j))
            and not(st.jobRuns.get(m).get(j)))
          NoJobSpace
        else st.jobSpace.get(m).get(j))),
      agent: st.agent.keys().mapBy(s =>
        if (st.agentAt.get(s) != m) agentOf(s)
        else if (agentOf(s) == Restarting) Restarting
        else if (runs(agentOf(s))) Unknown
        else if (agentOf(s) == RestoreStarting(EndsWithAssignment) and st.recoveryRestore.get(s))
          RestoreQueued(EndsWithAssignment)
        else agentOf(s)),
      hubWait: st.hubWait.keys().mapBy(s => st.hubWait.get(s) and st.agentAt.get(s) != m),
    },
  }

  // Models `record_waiting_restore`, and `decide` of `ReattachedWaiting`.
  action waitingWrapperReattaches(s: str): bool = all {
    st.wrapperWaits.get(s),
    match agentOf(s) {
      | RestoreStarting(_) => true
      | _ => false
    },
    st' = { ...st, agent: setAgent(s, match agentOf(s) {
      | RestoreStarting(c) => RestoreQueued(c)
      | _ => agentOf(s)
    }) },
  }

  // Models `decide` of a reattachment, which returns `Running`.
  action wrapperReattaches(s: str, turn: Agent): bool = all {
    agentOf(s) == Unknown,
    Set(Working, Waiting, Idle).contains(turn),
    st' = { ...st, agent: setAgent(s, turn) },
  }

  // Models `save_ended_agent`.
  def wrapperOutlivedByBoot(s: str): bool = and {
    st.wrapperWaits.get(s),
    isAsleep(agentOf(s)) or isQueuedRestore(agentOf(s)) or agentOf(s) == RestoreStarting(SurvivesDone)
      or agentOf(s) == RestoreStarting(EndsWithAssignment),
  }

  // Models `adopt`.
  pure def adopted(a: Agent): Agent = match a {
    | RestoreQueued(_) => RestoreQueued(EndsWithAssignment)
    | RestoreStarting(_) => RestoreQueued(EndsWithAssignment)
    | _ => a
  }

  action rebootEndsAWaitingWrapper(s: str): bool = all {
    wrapperOutlivedByBoot(s),
    st' = { ...st,
      agent: setAgent(s, adopted(agentOf(s))),
      wrapperWaits: st.wrapperWaits.set(s, false),
    },
  }

  action earlierBoot(s: str, hasSession: bool): bool = all {
    agentOf(s) == Unknown,
    st' = { ...st,
      agent: setAgent(s, if (hasSession) Asleep(Shutdown) else Stopped(Lost)),
      wrapperWaits: st.wrapperWaits.set(s, false),
    },
  }

  // Models `save_for_resume`.
  action wrapperEndsUnreported(s: str): bool = all {
    agentOf(s) == Unknown,
    st' = { ...st,
      agent: setAgent(s, Stopped(UserStop)),
      wrapperWaits: st.wrapperWaits.set(s, false),
    },
  }


  action observeBlockers(s: str, local: bool, implements: bool, assigned: Set[int], held: Set[int]): bool = all {
    not(gone(s)),
    val waiting = implements and assigned.size() > 0 and assigned.forall(i => held.contains(i))
    st' = { ...st, blocked: st.blocked.set(s, local or waiting) },
  }

  action blockerAdded(s: str): bool = all {
    not(gone(s)),
    not(st.blocked.get(s)),
    st' = { ...st, blocked: st.blocked.set(s, true) },
  }

  action blockersClear(s: str): bool = all {
    st.blocked.get(s),
    st' = { ...st, blocked: st.blocked.set(s, false) },
  }

  // Models `persist_completion`, `finish_work`, `decide::done`.
  def mayMarkDone(s: str, cleanup: bool): bool = and {
    takesCompletionAnywhere(s),
    or {
      st.work.get(s) != Done(cleanup),
      st.waitingThread.get(s),
      st.blocked.get(s),
    },
  }

  pure def cancelledByDone(a: Agent, wrapper: bool): bool = match a {
    | RestoreQueued(c) => c == EndsWithAssignment
    | RestoreStarting(c) => c == EndsWithAssignment
    | Restarting => true
    | Asleep(r) => sleepLifetime(r, wrapper) == EndsWithAssignment
    | _ => false
  }

  pure def afterDone(a: Agent, wrapper: bool): Agent = match a {
    | RestoreQueued(c) => if (c == LastSession) NoAgent else if (c == EndsWithAssignment) Stopped(WorkDone) else a
    | RestoreStarting(c) => if (c == LastSession) NoAgent else if (c == EndsWithAssignment) Stopped(WorkDone) else a
    | Stopped(c) => if (leavesLastSession(c)) NoAgent else a
    | _ => if (cancelledByDone(a, wrapper)) Stopped(WorkDone) else a
  }

  action done(s: str, cleanup: bool): bool = all {
    mayMarkDone(s, cleanup),
    st' = { ...st,
      work: st.work.set(s, Done(cleanup)),
      blocked: st.blocked.set(s, false),
      agent: setAgent(s, afterDone(agentOf(s), st.wrapperWaits.get(s))),
      waitingThread: st.waitingThread.set(s, false),
      closedByDone: st.closedByDone.set(s,
        st.closedByDone.get(s) or st.waitingThread.get(s)),
    },
  }

  def mayUndoDone(s: str): bool = and {
    takesCompletionAnywhere(s),
    isDone(st.work.get(s)),
  }

  action undoDone(s: str): bool = all {
    mayUndoDone(s),
    st' = withdrawCompletion(s),
  }


  action threadOpens(s: str): bool = all {
    takesClaimsAnywhere(s),
    not(st.waitingThread.get(s)),
    st' = { ...st, waitingThread: st.waitingThread.set(s, true) },
  }


  def seedBuilds(m: str): int =
    REPOSITORIES.filter(r => st.seedBuild.get(m).get(r)).size()

  // Models `admit_seed_build`.
  action seedBuildQueues(m: str, r: str): bool = all {
    not(st.seedBuild.get(m).get(r)),
    st' = { ...st,
      seedBuild: st.seedBuild.setBy(m, builds => builds.set(r, true)),
      taskSpaces: st.taskSpaces.set(m, st.taskSpaces.get(m) + 1),
    },
  }

  action seedBuildEnds(m: str, r: str): bool = all {
    st.seedBuild.get(m).get(r),
    st' = { ...st, seedBuild: st.seedBuild.setBy(m, builds => builds.set(r, false)) },
  }

  // Models `TaskSpace`.
  def mayRemoveTaskSpace(m: str): bool =
    st.taskSpaces.get(m) > seedBuilds(m)

  action taskSpaceGoes(m: str): bool = all {
    mayRemoveTaskSpace(m),
    st' = { ...st, taskSpaces: st.taskSpaces.set(m, st.taskSpaces.get(m) - 1) },
  }


  def setJob(m: str, j: str, entry: bool, space: JobSpace): State = { ...st,
    jobEntry: st.jobEntry.setBy(m, jobs => jobs.set(j, entry)),
    jobSpace: st.jobSpace.setBy(m, jobs => jobs.set(j, space)),
  }

  // Models `queue_job`.
  action jobQueues(m: str, j: str): bool = all {
    not(st.jobEntry.get(m).get(j)),
    st.jobSpace.get(m).get(j) == NoJobSpace,
    st' = setJob(m, j, true, JobTask),
  }

  action jobLeavesUnclaimed(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobTask,
    st' = setJob(m, j, false, NoJobSpace),
  }

  // Models `remove_job_spaces`.
  action jobsForgotten(m: str): bool = all {
    JOBS.exists(j => st.jobEntry.get(m).get(j)),
    st' = { ...st,
      jobEntry: st.jobEntry.set(m, JOBS.mapBy(j => false)),
      jobSpace: st.jobSpace.set(m, JOBS.mapBy(j =>
        if (st.jobSpace.get(m).get(j) == JobTask) NoJobSpace
        else st.jobSpace.get(m).get(j))),
    },
  }

  // Models `take_for_workspace`.
  action jobClaimed(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobTask,
    st' = setJob(m, j, true, JobWorkspace),
  }

  // Models `claim_task_space`.
  action jobTaskClaimed(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobTask,
    st' = setJob(m, j, true, JobTaskClaimed),
  }

  // Models `return_job_workspace`, `return_task_space`.
  action claimGivesWay(m: str, j: str): bool = all {
    Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j)),
    not(st.jobRuns.get(m).get(j)),
    val entry = st.jobEntry.get(m).get(j)
    st' = setJob(m, j, entry, if (entry) JobTask else NoJobSpace),
  }

  action claimFails(m: str, j: str): bool = all {
    Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j)),
    not(st.jobRuns.get(m).get(j)),
    st' = setJob(m, j, false, NoJobSpace),
  }

  action jobLaunches(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j)),
    st' = { ...setJob(m, j, false, st.jobSpace.get(m).get(j)),
      jobRuns: st.jobRuns.setBy(m, jobs => jobs.set(j, true)),
    },
  }

  action jobEnds(m: str, j: str): bool = all {
    st.jobRuns.get(m).get(j),
    st' = { ...setJob(m, j, false, NoJobSpace),
      jobRuns: st.jobRuns.setBy(m, jobs => jobs.set(j, false)),
    },
  }

  action threadAnswered(s: str): bool = all {
    st.waitingThread.get(s),
    st' = { ...st, waitingThread: st.waitingThread.set(s, false) },
  }


  action step = {
    nondet s = SPACES.oneOf()
    nondet m = MACHINES.oneOf()
    nondet d = MACHINES.oneOf()
    nondet r = REPOSITORIES.oneOf()
    nondet j = JOBS.oneOf()
    nondet flag = Set(true, false).oneOf()
    nondet other = Set(true, false).oneOf()
    nondet reason = Set(SleptIdle, MakingRoom, TurnRetry, SleptBlocked, Protection, OutsideSignal).oneOf()
    nondet cause = Set(OwnExit, CrashSignal, UserStop).oneOf()
    nondet turn = Set(Working, Waiting, Idle).oneOf()
    nondet p = SPACES.union(Set("")).oneOf()
    any {
      create(m, s, flag, other),
      reparent(m, s, p),
      blockersLetPreparationGo(m, s),
      waitedSpaceUnready(m, s),
      waitedSpaceSettles(s),
      setupEnds(m, s),
      setupFails(m, s),
      runSetup(m, s),
      reserve(m, s),
      operationEnds(m, s),
      remove(m, s),
      cleanupDue(m, s),
      underCompletedDue(m, s),
      cascade(m, s),
      removalStopsAgent(m, s),
      removalEnds(m, s),
      removalFails(m, s, flag),
      restore(m, s, flag),
      restoreBelow(m, s, p, flag),
      restoreEnds(m, s),
      reopenedResumes(m, s),
      moveStarts(s, m, d),
      moveStopsAgent(m, s),
      importArrives(s, m, d, flag),
      sourceEnds(s, m),
      sourceStays(s, m),
      moveAborts(s, m),
      poolStart(s),
      editPooledBlockers(s, flag),
      poolCancelled(s),
      poolClaimed(s, d),
      admit(s),
      registers(s),
      startFails(s),
      restoreFindsHubOutOfReach(s),
      reachesHub(m),
      neverAdmitted(s),
      turnStarts(s),
      turnEnds(s),
      asksUser(s),
      userAnswers(s),
      sleeps(s, reason),
      stopsFromOutside(s, reason),
      wakes(s),
      userStops(s),
      exits(s, cause),
      userResumes(s),
      restartBegins(s),
      restartEnds(s),
      restartFails(s),
      daemonCrashes(m),
      wrapperReattaches(s, turn),
      earlierBoot(s, flag),
      wrapperEndsUnreported(s),
      rebootEndsAWaitingWrapper(s),
      waitingWrapperReattaches(s),
      blockerAdded(s),
      blockersClear(s),
      alertArrives(s),
      userEngages(s),
      userWaitPasses(s),
      done(s, flag),
      undoDone(s),
      threadOpens(s),
      threadAnswered(s),
      seedBuildQueues(m, r),
      seedBuildEnds(m, r),
      taskSpaceGoes(m),
      jobQueues(m, j),
      jobLeavesUnclaimed(m, j),
      jobsForgotten(m),
      jobClaimed(m, j),
      jobTaskClaimed(m, j),
      claimGivesWay(m, j),
      claimFails(m, j),
      jobLaunches(m, j),
      jobEnds(m, j),
    }
  }


  val agentRunsWhereItsSpaceIs = SPACES.forall(s =>
    runs(agentOf(s)) implies
      (isLive(home(s)) and home(s) != Restoring and not(isPreparing(home(s)))))

  val noStartOutsideItsSpace = SPACES.forall(s =>
    isStarting(agentOf(s)) implies isLive(home(s)))

  val goneSpaceKeepsNothing = SPACES.forall(s =>
    gone(s) implies and {
      isDown(agentOf(s)),
      not(st.waitingThread.get(s)),
      not(isDone(st.work.get(s))),
    })

  val childNeverOutlivesParent = SPACES.forall(c =>
    (attached(c) and gone(parentOf(c))) implies gone(c))

  val chatHasNoWorktreeStates = CHATS.forall(s => MACHINES.forall(m =>
    not(isPreparing(at(m, s)) or at(m, s) == Failed or isBusy(at(m, s)))))

  val seedBuildHasATaskSpace = MACHINES.forall(m =>
    st.taskSpaces.get(m) >= seedBuilds(m))

  val jobEntryNamesItsSpace = MACHINES.forall(m => JOBS.forall(j =>
    st.jobEntry.get(m).get(j) implies st.jobSpace.get(m).get(j) != NoJobSpace))

  val jobTaskSpaceHasItsEntry = MACHINES.forall(m => JOBS.forall(j =>
    st.jobSpace.get(m).get(j) == JobTask implies st.jobEntry.get(m).get(j)))

  val runningJobKeepsItsSpace = MACHINES.forall(m => JOBS.forall(j =>
    st.jobRuns.get(m).get(j)
      implies Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j))))

  val pooledStartHasOneRecord = SPACES.forall(s => st.pooled.get(s) implies gone(s))

  val invariants = and {
    pooledStartHasOneRecord,
    agentRunsWhereItsSpaceIs,
    noStartOutsideItsSpace,
    goneSpaceKeepsNothing,
    childNeverOutlivesParent,
    chatHasNoWorktreeStates,
    seedBuildHasATaskSpace,
    jobEntryNamesItsSpace,
    jobTaskSpaceHasItsEntry,
    runningJobKeepsItsSpace,
  }


  action soloRuns = all {
    st' = { ...st,
      presence: setPresence("m1", "solo", Ready),
      agent: setAgent("solo", Idle),
      agentAt: st.agentAt.set("solo", "m1"),
    },
  }

  pure val leadAndWorkState: State = { ...initialState,
    presence: initialState.presence.setBy("m1", here => here.set("lead", Ready).set("work", Ready)),
  }

  action leadAndWork = st' = leadAndWorkState

  run aClaimedChatWaitsForTheEditedBlockersTest =
    init
      .then(poolStart("lead"))
      .then(editPooledBlockers("lead", true))
      .then(poolClaimed("lead", "m2"))
      .expect(not(mayAdmit("lead")))
      .then(blockersClear("lead"))
      .expect(mayAdmit("lead"))

  run aClaimedWorkspaceWaitsBeforePreparationTest =
    init
      .then(poolStart("solo"))
      .then(editPooledBlockers("solo", true))
      .then(poolClaimed("solo", "m2"))
      .expect(not(mayClaimPreparation("m2", "solo")))
      .then(blockersClear("solo"))
      .then(blockersLetPreparationGo("m2", "solo"))
      .expect(at("m2", "solo") == Preparing(SettingUp))

  run aPooledStartRunsWhereItIsClaimedTest =
    init
      .then(poolStart("solo"))
      .expect(gone("solo") and not(mayAdmit("solo")))
      .then(poolClaimed("solo", "m2"))
      .then(setupEnds("m2", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .expect(at("m1", "solo") == Absent and at("m2", "solo") == Ready
        and agentOf("solo") == Idle)
  run aSeedBuildsEndFreesItsTaskSpaceTest =
    init
      .then(seedBuildQueues("m1", "r1"))
      .then(seedBuildEnds("m1", "r1"))
      .then(seedBuildQueues("m1", "r1"))
      .expect(st.taskSpaces.get("m1") == 2)
      .then(taskSpaceGoes("m1"))
      .expect(st.taskSpaces.get("m1") == 1 and not(mayRemoveTaskSpace("m1")))
  run eachRepositorysSeedBuildHasItsOwnTaskSpaceTest =
    init
      .then(seedBuildQueues("m1", "r1"))
      .then(seedBuildQueues("m1", "r2"))
      .expect(st.taskSpaces.get("m1") == 2 and not(mayRemoveTaskSpace("m1")))
      .then(seedBuildEnds("m1", "r2"))
      .then(taskSpaceGoes("m1"))
      .expect(st.taskSpaces.get("m1") == 1 and st.seedBuild.get("m1").get("r1")
        and not(mayRemoveTaskSpace("m1")))
  run aJobKeepsItsSpaceFromQueueToEndTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobClaimed("m1", "j1"))
      .then(claimGivesWay("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobTask and st.jobEntry.get("m1").get("j1"))
      .then(jobClaimed("m1", "j1"))
      .then(jobLaunches("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobWorkspace
        and not(st.jobEntry.get("m1").get("j1")))
      .then(jobEnds("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == NoJobSpace)
  run aRestartKeepsWaitingAndRunningJobsSpacesTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobQueues("m1", "j2"))
      .then(jobClaimed("m1", "j2"))
      .then(jobLaunches("m1", "j2"))
      .then(soloRuns)
      .then(daemonCrashes("m1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobTask
        and st.jobSpace.get("m1").get("j2") == JobWorkspace and invariants)
  run aJobWithoutAWorktreeRunsInItsTaskSpaceTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobTaskClaimed("m1", "j1"))
      .then(claimGivesWay("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobTask and st.jobEntry.get("m1").get("j1"))
      .then(jobTaskClaimed("m1", "j1"))
      .then(jobLaunches("m1", "j1"))
      .then(soloRuns)
      .then(daemonCrashes("m1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobTaskClaimed
        and st.jobRuns.get("m1").get("j1") and invariants)
      .then(jobEnds("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == NoJobSpace)
  run aClaimACrashCutOffFreesItsSpaceTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobClaimed("m1", "j1"))
      .then(soloRuns)
      .then(daemonCrashes("m1"))
      .expect(st.jobSpace.get("m1").get("j1") == NoJobSpace
        and not(st.jobEntry.get("m1").get("j1")) and invariants)
  run aClaimThatGivesWayWithoutItsEntryFreesItsSpaceTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobClaimed("m1", "j1"))
      .then(jobsForgotten("m1"))
      .then(claimGivesWay("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == NoJobSpace and invariants)
  run aRestartFreesTaskSpacesTest =
    init
      .then(seedBuildQueues("m1", "r1"))
      .then(soloRuns)
      .then(daemonCrashes("m1"))
      .expect(st.taskSpaces.get("m1") == 0 and seedBuilds("m1") == 0)
  run startRunsAnAgentTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .expect(agentOf("solo") == Idle and invariants)

  run resumeReopensDoneWorkTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(done("solo", false))
      .then(userResumes("solo"))
      .expect(st.work.get("solo") == Open and agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run exitAfterDoneLeavesNothingTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(exits("solo", OwnExit))
      .expect(agentOf("solo") == NoAgent and not(mayResume("solo")))

  run doneForgetsALastSessionTest =
    init.then(soloRuns)
      .then(exits("solo", OwnExit))
      .then(done("solo", false))
      .expect(agentOf("solo") == NoAgent)

  run resumeOfAFailedLaunchKeepsTheCompletionTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(startFails("solo"))
      .then(done("solo", false))
      .then(userResumes("solo"))
      .expect(st.work.get("solo") == Done(false) and agentOf("solo") == LaunchQueued)

  run unadmittableLaunchFailsAndResumesTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(neverAdmitted("solo"))
      .expect(agentOf("solo") == LaunchFailed and not(ownKept("solo")))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == LaunchQueued)

  run resumeDuringAnOperationIsRefusedTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(done("solo", false))
      .then(reserve("m1", "solo"))
      .expect(not(mayResume("solo")) and st.work.get("solo") == Done(false))

  run doneCancelsAQueuedRestoreTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(wakes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == Stopped(WorkDone))

  run doneCancelsTheBlockedRestoreTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(done("solo", false))
      .expect(agentOf("solo") == Stopped(WorkDone) and not(st.blocked.get("solo")))

  run blockedAfterDoneWaitsForAResumeTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(blockersClear("solo"))
      .expect(not(mayWake("solo")) and agentOf("solo") == Asleep(SleptBlocked))

  run doneHoldsBackAProtectionRestoreTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(stopsFromOutside("solo", Protection))
      .expect(not(mayWake("solo")))

  run doneLetsABetweenTurnsSleepWakeTest =
    init.then(soloRuns)
      .then(sleeps("solo", MakingRoom))
      .then(done("solo", false))
      .then(wakes("solo"))
      .expect(agentOf("solo") == RestoreQueued(SurvivesDone))

  run doneClosesWaitingThreadsTest =
    init.then(soloRuns)
      .then(threadOpens("solo"))
      .then(done("solo", true))
      .expect(not(st.waitingThread.get("solo")) and not(ownKept("solo")))
      .then(undoDone("solo"))
      .expect(st.waitingThread.get("solo"))

  run repeatedDoneClosesANewThreadTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(threadOpens("solo"))
      .then(done("solo", false))
      .expect(not(st.waitingThread.get("solo")))

  run doneChangesItsCleanupTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .expect(not(mayMarkDone("solo", false)))
      .then(done("solo", true))
      .expect(st.work.get("solo") == Done(true))

  run cleanupStopsARunningAgentTest =
    init.then(soloRuns)
      .then(done("solo", true))
      .then(cleanupDue("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .expect(gone("solo") and agentOf("solo") == Stopped(SpaceRemoved))

  run claimDuringCleanupRetainsTheSpaceTest =
    init.then(leadAndWork)
      .then(threadOpens("lead"))
      .then(done("lead", true))
      .then(cleanupDue("m1", "lead"))
      .then(undoDone("lead"))
      .expect(and {
        st.waitingThread.get("lead"),
        not(mayCascade("m1", "work")),
        not(mayEndRemoval("m1", "lead")),
      })


  run askingChildStaysUnderADoneParentTest =
    init.then(leadAndWork)
      .then(threadOpens("work"))
      .then(done("lead", true))
      .expect(not(maySweepUnder("m1", "work")))

  run parentCleanupTakesAnAskingChildTest =
    init.then(leadAndWork)
      .then(threadOpens("work"))
      .then(done("lead", true))
      .then(cleanupDue("m1", "lead"))
      .then(cascade("m1", "work"))
      .then(removalEnds("m1", "work"))
      .then(removalEnds("m1", "lead"))
      .expect(gone("lead") and gone("work"))

  run busyChildRetainsItsParentTest =
    init.then(leadAndWork)
      .then(reserve("m1", "work"))
      .then(remove("m1", "lead"))
      .expect(not(mayCascade("m1", "work")) and not(mayEndRemoval("m1", "lead")))
      .then(removalFails("m1", "lead", false))
      .expect(at("m1", "lead") == Ready)

  run restoreReopensWithoutTheCompletionTest =
    init.then(soloRuns)
      .then(threadOpens("solo"))
      .then(done("solo", false))
      .then(undoDone("solo"))
      .then(done("solo", true))
      .then(threadOpens("solo"))
      .then(remove("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .then(restore("m1", "solo", true))
      .then(restoreEnds("m1", "solo"))
      .expect(and {
        st.work.get("solo") == Open,
        st.waitingThread.get("solo"),
        at("m1", "solo") == Preparing(SettingUp),
        agentOf("solo") == Stopped(SpaceRemoved),
      })
      .then(setupEnds("m1", "solo"))
      .then(reopenedResumes("m1", "solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run failedSetupDropsTheReopensResumeTest =
    init.then(soloRuns)
      .then(remove("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .then(restore("m1", "solo", true))
      .then(restoreEnds("m1", "solo"))
      .then(setupFails("m1", "solo"))
      .expect(not(st.resumeOnReady.get("solo")) and agentOf("solo") == Stopped(SpaceRemoved))

  run crashFailsTheOperationTest =
    init.then(soloRuns)
      .then(reserve("m1", "solo"))
      .then(daemonCrashes("m1"))
      .expect(at("m1", "solo") == Failed and agentOf("solo") == Unknown and invariants)

  run stopCancelsAWaitingLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(userStops("solo"))
      .expect(agentOf("solo") == NoAgent)

  run moveEndsTheSourceTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .expect(not(mayImport("solo", "m1", "m2")))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2", true))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(reopenedResumes("m2", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .expect(isMoving(at("m1", "solo")) and agentOf("solo") == Idle
        and not(mayStopForMove("m1", "solo")))
      .then(sourceEnds("solo", "m1"))
      .expect(at("m1", "solo") == Removed and at("m2", "solo") == Ready)

  run importResumesAStoppedAgentTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", true))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(reopenedResumes("m2", "solo"))
      .expect(agentOf("solo") == RestoreQueued(LastSession))

  run abortedMoveRestoresTheAgentTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(at("m1", "solo") == Ready and agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run abortedMoveStopsAnAsleepAgentTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == Stopped(MovedAway) and not(mayWake("solo")))

  run abortedMoveStopsAQueuedWrapperRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == Stopped(MovedAway) and not(mayWake("solo")))

  run deliveredMoveEndsTheSourceTest =
    init
      .then(create("m1", "solo", false, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(remove("m2", "solo"))
      .then(removalEnds("m2", "solo"))
      .then(sourceEnds("solo", "m1"))
      .expect(gone("solo"))

  run changedSourceStaysAsASecondCopyTest =
    init
      .then(create("m1", "solo", false, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(sourceStays("solo", "m1"))
      .expect(at("m1", "solo") == Ready and at("m2", "solo") == Restoring)

  run operationHoldsBackRegistrationTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(reserve("m1", "solo"))
      .then(admit("solo"))
      .expect(not(takesRegistration("solo")))
      .then(operationEnds("m1", "solo"))
      .then(registers("solo"))
      .expect(agentOf("solo") == Idle)

  run topLevelSpaceStaysOutOfItsParentsTreeTest =
    init.then(leadAndWork)
      .then(remove("m1", "lead"))
      .then(cascade("m1", "work"))
      .then(removalEnds("m1", "work"))
      .then(removalEnds("m1", "lead"))
      .then(restore("m1", "work", false))
      .then(restoreEnds("m1", "work"))
      .then(setupEnds("m1", "work"))
      .then(restore("m1", "lead", false))
      .then(restoreEnds("m1", "lead"))
      .then(done("lead", true))
      .then(cleanupDue("m1", "lead"))
      .expect(not(mayCascade("m1", "work")) and not(maySweepUnder("m1", "work"))
        and mayEndRemoval("m1", "lead"))
      .then(removalEnds("m1", "lead"))
      .expect(at("m1", "work") == Ready and gone("lead") and invariants)

  run doneDropsAResumedLastSessionTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == NoAgent and not(mayResume("solo")))

  run resumeKeepsTheWrappersRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(userResumes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == RestoreQueued(SurvivesDone))

  run importWithoutResumeStopsAnAsleepAgentTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .expect(and {
        agentOf("solo") == Stopped(MovedAway),
        not(mayWake("solo")),
        not(st.resumeOnReady.get("solo")),
      })

  run reopenResumeWithdrawsTheCompletionTest =
    init.then(soloRuns)
      .then(remove("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .then(restore("m1", "solo", true))
      .then(restoreEnds("m1", "solo"))
      .then(setupEnds("m1", "solo"))
      .then(threadOpens("solo"))
      .then(done("solo", false))
      .then(reopenedResumes("m1", "solo"))
      .expect(st.work.get("solo") == Open and st.waitingThread.get("solo")
        and agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run abortedMoveWithdrawsTheCompletionTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(st.work.get("solo") == Open and agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run removingTheStayingSourceKeepsTheHomeClaimsTest =
    init
      .then(create("m1", "solo", false, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(done("solo", false))
      .then(threadOpens("solo"))
      .then(sourceStays("solo", "m1"))
      .then(remove("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .expect(and {
        st.waitingThread.get("solo"),
        st.work.get("solo") == Done(false),
        at("m2", "solo") == Ready,
        at("m1", "solo") == Removed,
      })

  run importedSleeperWaitsForTheReopenTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2", true))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .expect(not(mayWake("solo")) and agentOf("solo") == Stopped(MovedAway))
      .then(done("solo", false))
      .then(reopenedResumes("m2", "solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment) and st.work.get("solo") == Open)

  run removingTheSourceKeepsTheImportsResumeTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2", true))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(sourceStays("solo", "m1"))
      .then(remove("m1", "solo"))
      .expect(st.resumeOnReady.get("solo"))
      .then(reopenedResumes("m2", "solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run abortedMoveRestoresOnlyWhatItStoppedTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(sourceEnds("solo", "m1"))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(moveStarts("solo", "m2", "m1"))
      .then(moveAborts("solo", "m2"))
      .expect(agentOf("solo") == Stopped(MovedAway))

  run cleanupAfterAFailedLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(startFails("solo"))
      .then(done("solo", true))
      .then(cleanupDue("m1", "solo"))
      .expect(isRemoving(at("m1", "solo")))

  run failedRemovalKeepsAWaitingPreparationTest =
    init
      .then(create("m1", "solo", true, true))
      .then(remove("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(at("m1", "solo") == Preparing(AwaitingBlockers) and not(takesRegistration("solo")))

  run abortedMoveKeepsAQueuedLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .expect(not(mayStopForMove("m1", "solo")))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == LaunchQueued and at("m1", "solo") == Ready)

  run abortedMoveLeavesARestoreQueuedBeforeItTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == Stopped(UserStop) and st.savedBeforeMove.get("solo"))

  run abortedMoveRestoresARecordSavedSinceItStartedTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .then(stopsFromOutside("solo", Protection))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run failedRemovalKeepsAQueuedLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(remove("m1", "solo"))
      .expect(agentOf("solo") == LaunchQueued and mayEndRemoval("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == LaunchQueued and at("m1", "solo") == Ready)

  run removalDropsAQueuedLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(remove("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .expect(agentOf("solo") == NoAgent and gone("solo"))

  run stopDuringRemovalIsRefusedTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(remove("m1", "solo"))
      .expect(not(takesStop("solo")))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == LaunchQueued)

  run removalKeepsALastSessionTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(remove("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .then(restore("m1", "solo", false))
      .then(restoreEnds("m1", "solo"))
      .then(setupEnds("m1", "solo"))
      .expect(agentOf("solo") == Stopped(UserStop))
      .then(done("solo", false))
      .expect(agentOf("solo") == NoAgent)

  run unreadyParentTakesNoChildTest =
    init.then(leadAndWork)
      .then(create("m1", "sub", false, false))
      .then(setupEnds("m1", "sub"))
      .then(remove("m1", "sub"))
      .then(removalEnds("m1", "sub"))
      .then(reserve("m1", "work"))
      .expect(not(takesChildren("m1", "work")))
      .then(restore("m1", "sub", false))
      .expect(not(attached("sub")))

  run restoreBelowAnotherParentTest =
    init.then(leadAndWork)
      .then(create("m1", "sub", false, false))
      .then(setupEnds("m1", "sub"))
      .then(remove("m1", "sub"))
      .then(removalEnds("m1", "sub"))
      .then(reserve("m1", "work"))
      .expect(not(mayPlace("m1", "sub", "work")))
      .then(restoreBelow("m1", "sub", "lead", false))
      .expect(parentOf("sub") == "lead" and invariants)

  run reparentedChildOutlivesItsParentsRemovalTest =
    init.then(leadAndWork)
      .expect(not(mayReparent("m1", "lead", "work")) and not(mayReparent("m1", "work", "lead")))
      .then(reparent("m1", "work", ""))
      .then(remove("m1", "lead"))
      .expect(mayEndRemoval("m1", "lead"))
      .then(removalEnds("m1", "lead"))
      .expect(at("m1", "work") == Ready and invariants)
      .expect(not(mayReparent("m1", "work", "solo")))
      .then(remove("m1", "work"))
      .expect(not(mayReparent("m1", "work", "")))

  run removalHoldsTheTreeAgainstReparentsTest =
    init.then(leadAndWork)
      .then(remove("m1", "lead"))
      .expect(not(mayReparent("m1", "work", "")))
      .then(removalFails("m1", "lead", false))
      .then(reparent("m1", "work", ""))
      .then(remove("m1", "lead"))
      .expect(not(mayReparent("m1", "work", "lead")))

  run failedRemovalKeepsADaemonRestoreRequestTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(remove("m1", "solo"))
      .expect(mayEndRemoval("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == Asleep(Shutdown) and at("m1", "solo") == Ready)

  run waitingWrapperRefusesSetupTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .expect(hasExecution("solo"))
      .then(reserve("m1", "solo"))
      .then(operationEnds("m1", "solo"))
      .expect(at("m1", "solo") == Ready and hasExecution("solo"))

  run failedLaunchRetryWaitsOutAnOperationTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(startFails("solo"))
      .then(reserve("m1", "solo"))
      .expect(not(mayResume("solo")))
      .then(operationEnds("m1", "solo"))
      .expect(mayResume("solo"))

  run protectionStopKeepsTheWrapperTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .expect(hasExecution("solo"))
      .then(daemonCrashes("m1"))
      .expect(hasExecution("solo"))

  run unreportedEndWaitsForResumeTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(wrapperEndsUnreported("solo"))
      .expect(agentOf("solo") == Stopped(UserStop) and not(hasExecution("solo")))

  run earlierBootLeavesNoWrapperTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .expect(not(hasExecution("solo")))

  run crashRequeuesOnlyAnAutomaticRestoreTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run crashLeavesAResumesRestoreStartingTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", OutsideSignal))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .expect(agentOf("solo") == RestoreStarting(EndsWithAssignment))

  run wokenRestoreKeepsTheWrapperTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(wakes("solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment) and hasExecution("solo"))

  run restoreWaitsForTheHubTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(restoreFindsHubOutOfReach("solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment) and not(mayAdmit("solo")))
      .then(reachesHub("m1"))
      .then(admit("solo"))
      .expect(agentOf("solo") == RestoreStarting(EndsWithAssignment))

  run crashLeavesAShutdownRestoreStartingTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .expect(agentOf("solo") == RestoreStarting(EndsWithAssignment))

  run failedRemovalKeepsAnUnregisteredStartTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(remove("m1", "solo"))
      .expect(mayEndRemoval("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == LaunchStarting)

  run failedRemovalKeepsAStartingRestoreTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(remove("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == RestoreStarting(LastSession))

  run moveLeavesAnUnregisteredStartTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .expect(not(mayStopForMove("m1", "solo")))
      .then(importArrives("solo", "m1", "m2", true))
      .expect(agentOf("solo") == Stopped(UserStop))

  run restoreWithoutAWrapperWaitsOutAnOperationTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(reserve("m1", "solo"))
      .expect(not(mayWake("solo")))
      .then(operationEnds("m1", "solo"))
      .expect(mayWake("solo"))

  run rebootEndsASleepersWrapperTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == Asleep(SleptIdle) and not(hasExecution("solo")))
      .then(runSetup("m1", "solo"))
      .expect(at("m1", "solo") == Preparing(SettingUp))

  run rebootKeepsABlockedSleepTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == Asleep(SleptBlocked) and not(mayWake("solo")))

  run stopCancelsAnAdmittedRestoreTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(userStops("solo"))
      .expect(agentOf("solo") == Stopped(UserStop))

  run resumeReusesAQueuedRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == RestoreQueued(SurvivesDone))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreQueued(SurvivesDone) and st.work.get("solo") == Open
        and hasExecution("solo"))

  run doneCancelsAnAdoptedRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))
      .then(done("solo", false))
      .expect(agentOf("solo") == Stopped(WorkDone))

  run failedRemovalKeepsAnAdoptedRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .then(remove("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run adoptionRequeuesAStartingRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run adoptionRequeuesEveryWrapperRestoreTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", OutsideSignal))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == RestoreQueued(EndsWithAssignment))

  run resumeReusesAnAdmittedWrapperRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(done("solo", false))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreStarting(SurvivesDone) and st.work.get("solo") == Open
        and hasExecution("solo"))

  run stopAfterDoneKeepsALastSessionTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(userStops("solo"))
      .expect(agentOf("solo") == Stopped(UserStop) and mayResume("solo"))

  run resumeReusesAnAdmittedDaemonRestoreTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreStarting(EndsWithAssignment))

  run resumeReusesAnAdmittedLastSessionTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreStarting(LastSession))

  run issueWaitsRespectLocalBlockersTest =
    init.then(soloRuns)
      .then(observeBlockers("solo", false, false, Set(1), Set(1)))
      .expect(not(maySleepBlocked("solo")))
      .then(observeBlockers("solo", false, true, Set(1, 2), Set(1, 2)))
      .then(sleeps("solo", SleptBlocked))
      .then(observeBlockers("solo", true, true, Set(1, 2), Set(1)))
      .expect(not(mayWake("solo")))
      .then(observeBlockers("solo", false, true, Set(1, 2), Set(1)))
      .expect(mayWake("solo"))

  run admissionRechecksBlockersTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(blockersClear("solo"))
      .then(wakes("solo"))
      .then(blockerAdded("solo"))
      .expect(not(mayAdmit("solo")))
      .then(blockersClear("solo"))
      .expect(mayAdmit("solo"))

  run anAlertRestoresABlockedAgentTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .expect(not(mayWake("solo")))
      .then(alertArrives("solo"))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .expect(agentOf("solo") == Idle and st.blocked.get("solo") and not(maySleepBlocked("solo")))
      .then(turnStarts("solo"))
      .then(turnEnds("solo"))
      .then(sleeps("solo", SleptBlocked))
      .expect(agentOf("solo") == Asleep(SleptBlocked) and not(mayWake("solo")))

  run anEngagedUserHoldsBackABlockedStopTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(turnStarts("solo"))
      .then(turnEnds("solo"))
      .expect(st.blocked.get("solo") and not(maySleepBlocked("solo")))
      .then(userWaitPasses("solo"))
      .then(sleeps("solo", SleptBlocked))
      .expect(agentOf("solo") == Asleep(SleptBlocked))

  run anAlertAdmitsAQueuedBlockedRestoreTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(blockersClear("solo"))
      .then(wakes("solo"))
      .then(blockerAdded("solo"))
      .expect(not(mayAdmit("solo")))
      .then(alertArrives("solo"))
      .expect(mayAdmit("solo"))

  run stopKeepsASavedRecordAsALastSessionTest =
    init.then(soloRuns)
      .then(remove("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .then(userStops("solo"))
      .expect(agentOf("solo") == Stopped(UserStop))
      .then(done("solo", false))
      .expect(agentOf("solo") == NoAgent)

  run stoppedPreparationWaitsForSetupTest =
    init
      .then(create("m1", "solo", true, true))
      .expect(not(maySetUp("m1", "solo")))
      .then(userStops("solo"))
      .expect(agentOf("solo") == NoAgent and not(mayClaimPreparation("m1", "solo")))
      .then(runSetup("m1", "solo"))
      .expect(at("m1", "solo") == Preparing(SettingUp))

  run editingBlockersHoldsOnlyPendingWorkTest =
    init
      .then(create("m1", "solo", true, true))
      .then(blockerAdded("solo"))
      .expect(not(mayClaimPreparation("m1", "solo")))
      .then(blockersClear("solo"))
      .then(blockersLetPreparationGo("m1", "solo"))
      .then(blockerAdded("solo"))
      .expect(at("m1", "solo") == Preparing(SettingUp) and not(mayAdmit("solo")))

  run stopMarksAnAgentlessPreparationStoppedTest =
    init
      .then(create("m1", "solo", false, true))
      .then(userStops("solo"))
      .expect(agentOf("solo") == NoAgent and not(mayClaimPreparation("m1", "solo"))
        and maySetUp("m1", "solo"))

  run setupWaitsForTheSpaceItNeedsTest =
    init
      .then(create("m1", "solo", false, true))
      .then(userStops("solo"))
      .then(waitedSpaceUnready("m1", "solo"))
      .expect(not(maySetUp("m1", "solo")))
      .then(waitedSpaceSettles("solo"))
      .then(runSetup("m1", "solo"))
      .expect(at("m1", "solo") == Preparing(SettingUp))

  run reattachingWrapperRequeuesItsRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .then(waitingWrapperReattaches("solo"))
      .expect(agentOf("solo") == RestoreQueued(SurvivesDone) and hasExecution("solo"))
}
