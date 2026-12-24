// The state of spaces and their own agents, across a tree of spaces and the
// machines of a hub, as docs/design/states.md describes it. Each action
// names the code whose decision it models. An agent action that an event
// of its execution's connection makes names the event and phase that
// `decide` decides it from, in
// `crates/shoal-agents/src/executions/decide.rs`.
module spaces {
  import presence.* from "../../shoal-protocol/specs/presence"
  import moveSteps.* from "../../shoal-spaces/specs/moves"

  // ---- The regions of a space's state

  // What put an agent to sleep. Between-turn stops (being idle, making
  // room, a turn that waits for a retry) keep their restore through `done`;
  // the others end with the assignment (`ends_with_assignment`).
  type SleepReason =
    | SleptIdle
    | MakingRoom
    | TurnRetry
    | SleptBlocked
    | Protection
    | OutsideSignal
    | Shutdown

  // What left an agent stopped until `shoal resume`.
  type StopCause =
    // `shoal stop`, or a signal from the agent's own terminal.
    | UserStop
    | OwnExit
    | CrashSignal
    | SpaceRemoved
    | MovedAway
    // `shoal done` cancelled the restore Shoal would have carried out.
    | WorkDone
    | RestartFailed
    // An agent of an earlier boot with no session to resume.
    | Lost

  // Ends that leave a last session rather than a recovery record. A space
  // keeps last sessions only while its assignment is unfinished
  // (`exit::exit`), and `done` forgets them.
  pure def leavesLastSession(c: StopCause): bool =
    c == UserStop or c == OwnExit or c == CrashSignal

  // The restore a resume queues for a saved agent: it keeps whether it
  // restores a last session, and an asleep agent's resume keeps the restore
  // its waiting wrapper holds (`keep_wrapper_restore`).
  // A stopped agent's saved recovery record, which a manual stop keeps as
  // a last session instead; a last session, or an agent with no session,
  // is none.
  pure def isRecoveryRecord(a: Agent): bool = match a {
    | Stopped(c) => not(leavesLastSession(c)) and c != Lost
    | _ => false
  }

  pure def resumed(a: Agent): Agent = match a {
    | Stopped(c) => RestoreQueued(if (leavesLastSession(c)) LastSession else ByDaemon)
    | Asleep(r) => RestoreQueued(carrierOf(r))
    | RestoreQueued(c) => a
    | _ => RestoreQueued(ByDaemon)
  }

  // A sleep's restore survives `done` only while it is an idle stop's and
  // its wrapper still waits to carry it out; once the daemon has adopted it
  // (`adopt_orphaned_restores`), `done` cancels it as any daemon restore.
  pure def sleepCarrier(r: SleepReason, wrapper: bool): Carrier =
    if (wrapper) carrierOf(r) else ByDaemon

  // An import saves each agent's record here, stopped: the move stopped
  // them all, and their waiting wrappers stay on the source
  // (`Record::elsewhere`). A launch queued at the source stays with the
  // source copy, which the model leaves out.
  // A restore that was starting, which no execution had registered for,
  // arrives as the record it restores.
  pure def imported(a: Agent): Agent = match a {
    | RestoreStarting(c) => if (c == LastSession) Stopped(UserStop) else Stopped(MovedAway)
    | _ => if (isLaunch(a)) NoAgent else a
  }

  // Who carries out a restore, and of what: the agent's waiting wrapper,
  // the daemon from a recovery record (`env IS NOT NULL` in the queue), or
  // a resume of a last session. `done` cancels the daemon's; a cancelled
  // last session's restore leaves nothing, since `done` forgets the session.
  type Carrier = ByWrapper | ByDaemon | LastSession

  type Agent =
    | NoAgent
    | LaunchQueued
    | LaunchStarting
    | LaunchFailed
    | RestoreQueued(Carrier)
    | RestoreStarting(Carrier)
    | Working
    | Waiting
    | Idle
    | Restarting
    // A daemon restarted and its wrapper has not reattached.
    | Unknown
    | Asleep(SleepReason)
    | Stopped(StopCause)

  // Done carries whether its completion requested cleanup.
  type Work = Open | Done(bool)

  // What a running removal is for (`Removal` in lifecycle/policy.rs).
  // Completion cleanup and the sweep under a completed ancestor are
  // unattended; a parent's removal takes a child whatever keeps it.
  type Removal = NotRemoving | Manual | Completed | UnderCompleted | ByParent

  // What a CI job's own space is: none, the task space it waits in, the
  // workspace a claim recorded in that space before it recorded the claim,
  // the workspace of a recorded claim, or the task space a recorded claim
  // runs a job without a worktree in (`shoal_spaces::tasks`).
  type JobSpace = NoJobSpace | JobTask | JobRecorded | JobWorkspace | JobTaskClaimed

  type State = {
    presence: str -> (str -> Presence),
    agent: str -> Agent,
    // The machine whose copy of the space the agent belongs to.
    agentAt: str -> str,
    work: str -> Work,
    blocked: str -> bool,
    held: str -> bool,
    waitingThread: str -> bool,
    // Whether completion, or removal, closed a thread that waited, which
    // withdrawing the completion, or restoring the space, reopens.
    closedByDone: str -> bool,
    closedByRemoval: str -> bool,
    // Per machine, since a move can leave a copy on each.
    removal: str -> (str -> Removal),
    // How far the space's recorded move got, which the moves spec models
    // across its machines.
    movePhase: str -> MovePhase,
    // Whether the space's agent had a saved record when its recorded move
    // started (`saved_before`), which a move that takes nothing leaves as it
    // is; it restores only records saved since (`stopped_since`).
    savedBeforeMove: str -> bool,
    // Each space's parent, "" for the top level: a restore opens a space
    // at the top level once its parent cannot take it, and `shoal reparent`
    // moves a space below another (its parent link).
    parent: str -> str,
    // Whether a workspace's waiting preparation is for an agent's launch,
    // which it starts on its own only while that launch waits
    // (`claim_waiting`); a stopped agent leaves it for `shoal setup`.
    prepForAgent: str -> bool,
    // Whether a stop left the workspace's waiting preparation stopped, the
    // one state in which `shoal setup` starts it (`admit_explicit_preparation`)
    // and the queue no longer claims it (`claim_waiting`).
    prepStopped: str -> bool,
    // Whether a workspace's waiting preparation waits for another space:
    // the branch of the space its `--base` names (`unready_base_space`), or
    // the workspace it copies to be ready (`unready_copy_source`), which
    // neither the queue nor `shoal setup` starts it before. The base
    // space may lose its branch, as a workspace that becomes a chat does,
    // and the space getting what the preparation waits for, or going, ends
    // the wait.
    spaceWaits: str -> bool,
    // Whether the space's queued restore follows a load stop's recovery
    // readings, which a daemon crash sends back to the queue while it
    // starts (`return_recovery_starts`, `restores_on_recovery`); any other
    // stays starting.
    recoveryRestore: str -> bool,
    // Whether the space's queued restore is a blocked stop's, which
    // admission holds back while blockers stand (`restore_wake`,
    // `restore_due`).
    blockedRestore: str -> bool,
    // Whether an alert that wakes the space's agent is unread, such as a
    // thread post or a space below's ready mark, which restores a blocked
    // stop's agent while its space is still blocked (`blocked_restore`).
    // Activity on the agent's own items is no alert.
    wakingAlert: str -> bool,
    // Whether the user is engaged with the space's agent and their wait for
    // it still runs, which holds back a blocked stop
    // (`BlockedStop::WaitsForUser`). Asking for the agent, as `shoal resume`
    // or Enter on its sleep screen does, engages them.
    userWaits: str -> bool,
    // Whether the space's queued restore waits for its machine to reach the
    // hub, since its start found the hub out of reach (`end_failed_start`,
    // `hub_waits`). The daemon keeps it in memory.
    hubWait: str -> bool,
    // Whether the agent's wrapper waits, recorded as an execution: every
    // stop that puts an agent to sleep keeps it (`pause_agent_execution`),
    // through the restore it carries out, until the agent runs again or
    // stops.
    wrapperWaits: str -> bool,
    // Whether a restore or an import that reopened the space resumes its
    // saved agents once the space is ready, the one choice it took.
    resumeOnReady: str -> bool,
    // Whether the hub's pool holds the space's start, its only record
    // until a machine claims it.
    pooled: str -> bool,
    // Per machine: whether each repository's seed build waits or runs, and
    // how many task spaces it holds for seed builds (`shoal_spaces::tasks`).
    // Each repository's seed refreshes on its own task, so the builds of
    // several repositories wait at once. A task space has no worktree,
    // agent, work or children, so the model counts them apart from the
    // tree's spaces.
    seedBuild: str -> (str -> bool),
    taskSpaces: str -> int,
    // Per machine and forge job: whether its queue entry waits or its
    // claim runs, the space the entry names, and whether the forge's
    // runner runs the job, which its claim launched once the entry went.
    jobEntry: str -> (str -> bool),
    jobSpace: str -> (str -> JobSpace),
    jobRuns: str -> (str -> bool),
  }

  // ---- The world the model explores

  pure val MACHINES = Set("m1", "m2")
  // The repositories whose seeds the machines build.
  pure val REPOSITORIES = Set("r1", "r2")
  // The forge's waiting jobs that the machines poll.
  pure val JOBS = Set("j1", "j2")
  // A coordinating chat with a workspace below it and one below that, and a
  // top-level workspace that moves between machines.
  pure val SPACES = Set("lead", "work", "sub", "solo")
  pure val INITIAL_PARENT = Map("work" -> "lead", "sub" -> "work")
  pure val CHATS = Set("lead")

  pure def isChat(s: str): bool = CHATS.contains(s)

  var st: State

  // ---- The tree as it stands

  def parentOf(s: str): str = st.parent.get(s)
  def attached(s: str): bool = parentOf(s) != ""
  def children(s: str): Set[str] = SPACES.filter(c => parentOf(c) == s)
  // Every space above `s`: a walk up, which no tree of these spaces makes
  // longer than there are spaces.
  def above(s: str): Set[str] =
    1.to(SPACES.size()).fold((s, Set()), (walk, _) =>
      if (attached(walk._1)) (parentOf(walk._1), walk._2.union(Set(parentOf(walk._1))))
      else walk
    )._2
  // Every space below `s`.
  def below(s: str): Set[str] = SPACES.filter(d => above(d).contains(s))

  // ---- What each region's states mean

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
  // An agent that has nothing of the space left to run or start.
  pure def isDown(a: Agent): bool = a == NoAgent or isStopped(a)
  // A saved agent a resume or an import brings back.
  pure def isSaved(a: Agent): bool = isStopped(a) or isAsleep(a)
  // Whether a sleep's restore survives `done`: an idle stop's does, and
  // every other ends with the assignment (`ends_with_assignment`,
  // control.rs). The model names the first `ByWrapper` and the second
  // `ByDaemon`; it is not who holds the restore.
  pure def carrierOf(r: SleepReason): Carrier =
    if (r == SleptIdle or r == MakingRoom or r == TurnRetry) ByWrapper else ByDaemon
  pure def isDone(w: Work): bool = w != Open
  pure def unattended(r: Removal): bool = r == Completed or r == UnderCompleted

  def at(m: str, s: str): Presence = st.presence.get(m).get(s)
  def gone(s: str): bool = MACHINES.forall(m => not(isLive(at(m, s))))
  def agentOf(s: str): Agent = st.agent.get(s)
  def home(s: str): Presence = at(st.agentAt.get(s), s)
  def isHome(m: str, s: str): bool = st.agentAt.get(s) == m
  def removalAt(m: str, s: str): Removal = st.removal.get(m).get(s)

  // A space's claims, work and agent belong to its home copy: the one its
  // agent belongs to. The model keeps them once per space, so a second copy
  // that a move leaves behind carries only its presence, and goes only by
  // `shoal rm`.

  // Holds and threads take a ready workspace, or a chat no removal holds.
  def takesClaimsAnywhere(s: str): bool = home(s) == Ready
  // `done` and its undo take a ready workspace, or any chat whatever its
  // removal (`require_ready_space`).
  def takesCompletion(m: str, s: str): bool =
    if (isChat(s)) isLive(at(m, s)) and not(isMoving(at(m, s))) and at(m, s) != Restoring
    else at(m, s) == Ready
  def takesCompletionAnywhere(s: str): bool = takesCompletion(st.agentAt.get(s), s)
  // A space whose agent may be queued, admitted or woken: a removal
  // reserves it against these. So does a move here: admission holds the
  // entries of a space a recorded move takes (`moving_spaces`), so a kept
  // launch waits until the move ends.
  def takesAgents(s: str): bool = home(s) == Ready or isBusy(home(s))
  // An agent registers only into a ready workspace or a chat: a lifecycle
  // operation refuses registration too (`ExecutionKindExt::reserve`), and
  // so does a recorded move (`Home::reserve`).
  def takesRegistration(s: str): bool = home(s) == Ready
  // Where a parent takes a new or restored child (`ensure_parent`,
  // `ready_parent`): a ready workspace, or a chat no removal or move holds.
  def takesChildren(m: str, p: str): bool =
    if (isChat(p)) isLive(at(m, p)) and not(isRemoving(at(m, p))) and not(isMoving(at(m, p)))
    else at(m, p) == Ready

  // What keeps a space from unattended removal (`keep_reason`), as far as
  // the model goes: holds, threads that wait, and launches in the queue.
  // A failed launch leaves the queue for its own table (`end_start`), and a
  // queued restore keeps nothing; the removal cancels it. Proposals,
  // pushes, conversions and merge runs are left out.
  def ownKept(s: str): bool = or {
    st.held.get(s),
    st.waitingThread.get(s),
    agentOf(s) == LaunchQueued or agentOf(s) == LaunchStarting,
  }

  // A completion with cleanup that stands above `s` on machine `m`.
  def completedAbove(m: str, s: str): bool =
    above(s).exists(a => isLive(at(m, a)) and st.work.get(a) == Done(true))

  // ---- Updates of the state record

  def setPresence(m: str, s: str, p: Presence): str -> (str -> Presence) =
    st.presence.setBy(m, here => here.set(s, p))
  def setAgent(s: str, a: Agent): str -> Agent = st.agent.set(s, a)

  // ---- Initial state

  pure val initialState: State = {
    presence: MACHINES.mapBy(m => SPACES.mapBy(s => Absent)),
    agent: SPACES.mapBy(s => NoAgent),
    agentAt: SPACES.mapBy(s => "m1"),
    work: SPACES.mapBy(s => Open),
    blocked: SPACES.mapBy(s => false),
    held: SPACES.mapBy(s => false),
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

  // ---- Presence

  // `shoal start` makes the space and queues its launch. A new workspace's
  // preparation may first wait for blockers. The parent takes children as
  // `takesChildren` says.
  def mayCreate(m: str, s: str): bool = and {
    at(m, s) == Absent,
    gone(s),
    // The pool holds a waiting start's ID, which no other start takes.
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

  // A waiting preparation's base space has no branch, as a chat or a
  // workspace still preparing has none, or the workspace it copies still
  // prepares or stops, as one claimed from the hub's pool may.
  action waitedSpaceUnready(m: str, s: str): bool = all {
    at(m, s) == Preparing(AwaitingBlockers),
    not(st.spaceWaits.get(s)),
    st' = { ...st, spaceWaits: st.spaceWaits.set(s, true) },
  }

  // The space gets its branch or becomes ready, or goes, which fails the
  // creation.
  action waitedSpaceSettles(s: str): bool = all {
    st.spaceWaits.get(s),
    st' = { ...st, spaceWaits: st.spaceWaits.set(s, false) },
  }

  action setupEnds(m: str, s: str): bool = all {
    at(m, s) == Preparing(SettingUp),
    st' = { ...st, presence: setPresence(m, s, Ready) },
  }

  // A reopen's resume, refused in a failed workspace, leaves its agents
  // saved for `shoal resume`.
  action setupFails(m: str, s: str): bool = all {
    at(m, s) == Preparing(SettingUp),
    st' = { ...st,
      presence: setPresence(m, s, Failed),
      resumeOnReady: if (isHome(m, s)) st.resumeOnReady.set(s, false) else st.resumeOnReady,
    },
  }

  // An agent with an execution recorded in its space: a running agent, or
  // a waiting wrapper, while the agent sleeps or its restore waits or
  // starts.
  def hasExecution(s: str): bool = or {
    runs(agentOf(s)),
    st.wrapperWaits.get(s) and (isAsleep(agentOf(s)) or isQueuedRestore(agentOf(s))
      or agentOf(s) == RestoreStarting(ByDaemon) or agentOf(s) == RestoreStarting(ByWrapper)),
  }

  // `shoal setup` runs from ready, failed or a waiting preparation, with no other execution
  // recorded in its worktree, whichever space's (`SetupWorkspace`,
  // `ExecutionKindExt::reserve`). The model runs each execution in the worktree its space
  // works in, so an execution in the space's worktree is one of the space's.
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

  // A stop, reconcile, return to a checkpoint or update reserves a ready
  // or failed worktree, and returns it to that state (reservation.rs).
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

  // ---- Removal

  def startRemoval(m: str, s: str, why: Removal): State = { ...st,
    presence: setPresence(m, s, Removing(priorOf(at(m, s)))),
    removal: st.removal.setBy(m, here => here.set(s, why)),
    resumeOnReady: if (isHome(m, s)) st.resumeOnReady.set(s, false) else st.resumeOnReady,
  }

  // `shoal rm` takes a ready or failed space, or a workspace whose setup
  // never started.
  def mayRemove(m: str, s: str): bool = and {
    Set(Ready, Failed, Preparing(AwaitingBlockers)).contains(at(m, s)),
  }

  action remove(m: str, s: str): bool = all {
    mayRemove(m, s),
    st' = startRemoval(m, s, Manual),
  }

  // Completion cleanup checks only the space's own claims
  // (`cleanup_completed`), not those of the spaces below.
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

  // The sweep under a completed ancestor removes a space with nothing
  // below it and nothing that keeps it (`sweep_under_completed`).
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

  // What a removal checks again at each stage (`check_space_removal`):
  // an unattended removal's own claims, and that what it removes the space
  // for still stands — a completion with cleanup, or a completed ancestor.
  def removalStillHolds(m: str, s: str): bool = and {
    not(unattended(removalAt(m, s))) or not(ownKept(s)),
    removalAt(m, s) != Completed or st.work.get(s) == Done(true),
    removalAt(m, s) != UnderCompleted or completedAbove(m, s),
  }

  // Once a removal has stopped the space's own agent and checked itself
  // again, it takes each child as `Removal::Parent`, whatever keeps it. A
  // child in an operation or still preparing cannot go, which retains the
  // parent.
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

  // The removal path stops the space's executions (`stop_executions`, with
  // `Protected::Stop`), saving their sessions: running and starting agents,
  // asleep agents' waiting wrappers and the restores those wrappers queued.
  // Queued launches and the daemon's queued restores stay in the queue
  // until the space's record goes (`executions.rs`, deleting by space), so
  // a failed removal leaves them queued.
  // An asleep agent with no wrapper left keeps its restore request too
  // (`remove.rs`: the others go with the space); `stoppedForRemoval` leaves
  // out one whose wrapper waits.
  // So does a start no execution has registered for yet: the stop reaches
  // only registered executions.
  pure def keptUntilRecordGoes(a: Agent): bool = or {
    a == LaunchQueued,
    a == LaunchStarting,
    a == LaunchFailed,
    a == RestoreQueued(ByDaemon),
    a == RestoreQueued(LastSession),
    a == RestoreStarting(ByDaemon),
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

  // The space goes once its agent is down and every space below has gone.
  // The last stage checks the removal again. The removal record carries no
  // completion or blockers, and closes the threads that wait.
  def mayEndRemoval(m: str, s: str): bool = and {
    isRemoving(at(m, s)),
    st.agentAt.get(s) != m or stoppedForRemoval(s),
    below(s).forall(c => gone(c)),
    removalStillHolds(m, s),
  }

  // Removing the home copy drops the space's claims and work with it;
  // removing a second copy drops only that copy.
  def removedHome(s: str): State = { ...st,
    work: st.work.set(s, Open),
    blocked: st.blocked.set(s, false),
    held: st.held.set(s, false),
    waitingThread: st.waitingThread.set(s, false),
    closedByRemoval: st.closedByRemoval.set(s,
      st.closedByRemoval.get(s) or st.waitingThread.get(s)),
    closedByDone: st.closedByDone.set(s, false),
  }

  // The record's deletion drops the queued launches; the removal record
  // keeps the agents' records, a last session as a last session
  // (`saved_agents`).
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

  // A failed removal returns the worktree to the state it replaced, or to
  // Failed when it can no longer be ready. The agent it stopped stays so.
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

  // `shoal restore` reopens a removed space below its parent while the
  // parent takes it, and else at the top level. The model leaves out
  // scoped callers, whom a missing parent refuses. Its agents resume
  // unless `--no-resume`.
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

  // The reopened space gets its threads back. A workspace is set up again
  // before its agents resume.
  action restoreEnds(m: str, s: str): bool = all {
    at(m, s) == Restoring,
    st' = { ...st,
      presence: setPresence(m, s, if (isChat(s)) Ready else Preparing(SettingUp)),
      waitingThread: st.waitingThread.set(s,
        st.waitingThread.get(s) or st.closedByRemoval.get(s)),
      closedByRemoval: st.closedByRemoval.set(s, false),
    },
  }

  // Once the reopened space is ready, the restore or import resumes its
  // saved agents as it chose: a restore of a saved agent needs a ready
  // workspace (`insert` in queue/stopped.rs).

  action reopenedResumes(m: str, s: str): bool = all {
    st.resumeOnReady.get(s),
    st.agentAt.get(s) == m,
    at(m, s) == Ready,
    val resumedHere = if (isSaved(agentOf(s))) queueSaved(s, resumed(agentOf(s))) else st
    st' = { ...resumedHere, resumeOnReady: st.resumeOnReady.set(s, false) },
  }

  // ---- Places in the tree

  // Whether a removal or a move holds the space `s` on `m`.
  def heldOn(m: str, s: str): bool = isRemoving(at(m, s)) or isMoving(at(m, s))

  // `shoal reparent` moves a space, with the spaces below it, below a
  // parent that takes children, never itself or a space below it, or to
  // the top level (`tree::reparent`). A removal or move that holds the space
  // or either parent refuses it, and a space already there stays.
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

  // ---- Moves between joined machines, which the hub settles

  // The model moves only a top-level space with nothing below it.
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

  // A move stops the space before its package leaves (`stop_space`, with
  // `Protected::Stop` and `Keep::Records`): it ends every execution, the
  // waiting wrappers of asleep agents included, cancels their restores and
  // keeps their records. It cancels no queued launch (`cancel_launches`),
  // which stays with the source until it ends.
  // Like a removal's, it reaches only registered executions, so it leaves
  // a start no execution has registered for.
  def unregisteredStart(s: str): bool =
    agentOf(s) == RestoreStarting(ByDaemon) or agentOf(s) == RestoreStarting(LastSession)
      or agentOf(s) == RestoreStarting(ByWrapper) and not(st.wrapperWaits.get(s))

  def mayStopForMove(src: str, s: str): bool = and {
    isMoving(at(src, s)),
    not(mayHaveLeft(st.movePhase.get(s))),
    not(isDown(agentOf(s))),
    not(isLaunch(agentOf(s))),
    not(unregisteredStart(s)) or hasExecution(s),
  }

  // A running agent's record is saved by this stop. An asleep agent, or one
  // whose restore waits or starts, keeps the record it had, stopped.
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

  // The destination imports the package as a restore: the record carries
  // no completion, and the import resumes every saved agent unless
  // `--no-resume`.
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
      held: st.held.set(s, false),
      movePhase: st.movePhase.set(s,
        afterEvent(afterEvent(st.movePhase.get(s), PackageWritten), DestinationHas)),
    },
  }

  // Once the hub settles that the package arrived, the space ends where it
  // was, whatever became of it there since.
  action sourceEnds(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    st.movePhase.get(s) == Delivered,
    st' = { ...st, presence: setPresence(src, s, Removed) },
  }

  // A source that changed since its checkpoint stays rather than losing
  // the newer work, so the space exists on both machines.
  action sourceStays(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    st.movePhase.get(s) == Delivered,
    st' = { ...st, presence: setPresence(src, s, Ready) },
  }

  // A move of which nothing arrived reopens the space where it was, and
  // queues the restores of the stopped agents whose records were saved
  // since it started (`stays_here`, `stopped_since`).
  action moveAborts(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    not(mayHaveLeft(st.movePhase.get(s))),
    val savedSince = isStopped(agentOf(s)) and not(st.savedBeforeMove.get(s))
    val restored = if (savedSince) queueSaved(s, resumed(agentOf(s))) else st
    st' = { ...restored, presence: setPresence(src, s, Ready) },
  }

  // ---- The hub's pool

  // A heavy start that needs no particular machine waits in the hub's
  // pool, whatever room the machines have. The caller's machine numbers
  // the space and sends the start to the hub, whose row is its only
  // record: no machine records the space (`pool_start`).
  action poolStart(s: str): bool = all {
    not(st.pooled.get(s)),
    MACHINES.forall(m => at(m, s) == Absent),
    st' = { ...st, pooled: st.pooled.set(s, true) },
  }

  action editPooledBlockers(s: str, waits: bool): bool = all {
    st.pooled.get(s),
    st' = { ...st, blocked: st.blocked.set(s, waits) },
  }

  // `shoal rm` or `queue cancel` takes a waiting start out of the pool,
  // which answers them from its row.
  action poolCancelled(s: str): bool = all {
    st.pooled.get(s),
    st' = { ...st, pooled: st.pooled.set(s, false), blocked: st.blocked.set(s, false) },
  }

  // A machine claims the start in its admission: it bids, the hub grants
  // it the row, and the machine records the space under the start's ID,
  // prepares it and starts its launch in the slot its bid held, then
  // confirms, which drops the row (`record_granted`). Only a start no
  // machine records is claimed. From then on the space is its claimer's,
  // as a local start's is. `crates/shoal-hub/specs/pool.qnt` models the bid
  // and the slot it holds.
  action poolClaimed(s: str, dst: str): bool = all {
    st.pooled.get(s),
    gone(s),
    canOpen(at(dst, s)),
    not(attached(s)) or takesChildren(dst, parentOf(s)),
    st' = { ...created(dst, s, true, st.blocked.get(s)), pooled: st.pooled.set(s, false) },
  }

  // ---- Agent

  // The queue admits a launch or restore once the space takes agents. A
  // launch into a failed workspace waits for its setup to be retried.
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

  // `decide`: `Started` while `Starting`. The started agent reports itself
  // idle, and reads its alerts only once its first prompt starts a turn.
  action registers(s: str): bool = all {
    takesRegistration(s),
    isStarting(agentOf(s)),
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  action startFails(s: str): bool = all {
    agentOf(s) == LaunchStarting,
    st' = { ...st, agent: setAgent(s, LaunchFailed) },
  }

  // A restore the daemon starts that finds the hub out of reach, such as
  // one at boot before the link opens, returns to the queue and waits for
  // its machine to reach the hub (`after_failure`).
  action restoreFindsHubOutOfReach(s: str): bool = all {
    agentOf(s) == RestoreStarting(ByDaemon),
    st' = { ...st,
      agent: setAgent(s, RestoreQueued(ByDaemon)),
      hubWait: st.hubWait.set(s, true),
    },
  }

  // The machine `m` reaches the hub, which ends every wait for it there.
  action reachesHub(m: str): bool = all {
    SPACES.exists(s => st.hubWait.get(s) and st.agentAt.get(s) == m),
    st' = { ...st,
      hubWait: st.hubWait.keys().mapBy(s => st.hubWait.get(s) and st.agentAt.get(s) != m),
    },
  }

  // The queue fails a launch its machine's limits never admit, such as a
  // heavy agent's where `max_heavy_agents` is 0, instead of letting it wait
  // (`fail_unadmittable`). One that waits for its blockers or setup is out
  // of the pass that decides it.
  action neverAdmitted(s: str): bool = all {
    takesAgents(s),
    agentOf(s) == LaunchQueued,
    st' = { ...st, agent: setAgent(s, LaunchFailed) },
  }

  // A turn starts with the alerts that wait, which hooks deliver.
  action turnStarts(s: str): bool = all {
    agentOf(s) == Idle,
    st' = { ...st,
      agent: setAgent(s, Working),
      wakingAlert: st.wakingAlert.set(s, false),
    },
  }

  // An alert that wakes the agent arrives for the space, whatever its
  // agent's state: a thread post, a message from its coordinator or the
  // user, its timer, or a space below's ready mark, completion or blocked
  // notice.
  action alertArrives(s: str): bool = all {
    not(gone(s)),
    st' = { ...st, wakingAlert: st.wakingAlert.set(s, true) },
  }

  // The user interacts with the space's agent, such as by typing to it,
  // which engages them with it.
  action userEngages(s: str): bool = all {
    not(gone(s)),
    st' = { ...st, userWaits: st.userWaits.set(s, true) },
  }

  // The user's wait for the idle agent passes without them, which ends
  // their engagement.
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

  // An idle agent sleeps for its blocked space only once no alert that
  // wakes it is unread (`BlockedStop`): one that is starts its next turn,
  // as the first prompt of an agent an alert restored delivers it. Nor does
  // it sleep while a user engaged with it waits for it.
  def maySleepBlocked(s: str): bool = and {
    agentOf(s) == Idle,
    st.blocked.get(s),
    not(st.wakingAlert.get(s)),
    not(st.userWaits.get(s)),
  }

  // Shoal stops an idle agent between turns: for being idle, to make room,
  // or, for a blocked space, until its blockers clear. A turn that hit a
  // limit or an API error sleeps until Shoal retries it. `decide`:
  // `StopAsked` while `Running` sends the idle stop, and the agent it saves
  // for its wrapper to restore enters `Waiting`.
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

  // Protection and signals from outside end an agent mid-turn too.
  // `decide`: `StopAsked` while `Running` sends protection's stop, and
  // `Paused` reports a signal's; either agent then waits in `Waiting`.
  action stopsFromOutside(s: str, reason: SleepReason): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    reason == Protection or reason == OutsideSignal,
    st' = { ...st,
      agent: setAgent(s, Asleep(reason)),
      wrapperWaits: st.wrapperWaits.set(s, true),
    },
  }

  // What wakes an asleep agent arrives. The daemon queues its automatic
  // restores only for ready workspaces and chats whose assignment is not
  // done; a waiting wrapper's restore wakes on an update whatever the
  // assignment. A blocked agent waits for its blockers to clear, or for an
  // alert that wakes it.
  // A restore with no waiting wrapper is queued by the daemon, which needs
  // a ready workspace or a chat (`queue_requested_restores`, `insert`);
  // a waiting wrapper's carries on during an operation.
  def mayWake(s: str): bool = and {
    takesAgents(s),
    st.wrapperWaits.get(s) or home(s) == Ready,
    match agentOf(s) {
      | Asleep(r) => and {
          r != SleptBlocked or not(st.blocked.get(s)) or st.wakingAlert.get(s),
          sleepCarrier(r, st.wrapperWaits.get(s)) == ByWrapper or not(isDone(st.work.get(s))),
        }
      | _ => false
    },
  }

  pure def woken(a: Agent, wrapper: bool): Agent = match a {
    | Asleep(r) => RestoreQueued(sleepCarrier(r, wrapper))
    | _ => a
  }

  // `decide`: a waiting wrapper's restore wakes on `Admitted`, or on `Wake`
  // when the user wakes it, in `Waiting`.
  action wakes(s: str): bool = all {
    mayWake(s),
    st' = { ...st,
      agent: setAgent(s, woken(agentOf(s), st.wrapperWaits.get(s))),
      recoveryRestore: st.recoveryRestore.set(s, agentOf(s) == Asleep(Protection)),
      blockedRestore: st.blockedRestore.set(s, true),
      hubWait: st.hubWait.set(s, false),
    },
  }

  // `shoal stop` stops one space per request, refused while another
  // lifecycle operation holds the workspace. It cancels waiting launches,
  // and restores waiting or admitted (`cancel_stopped_restores`); a
  // starting launch belongs to its agent.
  // An agent that exits on its own, or crashes, keeps nothing to resume
  // once its assignment is done (`exit::exit`).
  def ended(s: str, cause: StopCause): Agent =
    if (leavesLastSession(cause) and isDone(st.work.get(s))) NoAgent else Stopped(cause)

  // A workspace's stop takes a lifecycle reservation, which another
  // operation, a removal or a reopen holding the workspace refuses
  // (`check_stop`, `reserve_lifecycle_inner`); a waiting preparation only
  // has its agent cancelled. A chat takes no reservation.
  def takesStop(s: str): bool =
    if (isChat(s)) isLive(home(s))
    else home(s) == Ready or home(s) == Failed or home(s) == Preparing(AwaitingBlockers)
      or isMoving(home(s))

  // `decide`: `StopAsked` sends the stop request while `Running`, and
  // cancels the restore while `Waiting`.
  def mayStop(s: str): bool = and {
    takesStop(s),
    or {
      runs(agentOf(s)),
      isAsleep(agentOf(s)),
      agentOf(s) == LaunchQueued,
      isQueuedRestore(agentOf(s)),
      isStarting(agentOf(s)) and not(isLaunch(agentOf(s))),
      // It also keeps a saved recovery record as a last session.
      isRecoveryRecord(agentOf(s)),
      // A waiting preparation is stopped even with no launch to cancel
      // (`cancel_launches_while_preparation_waits`).
      home(s) == Preparing(AwaitingBlockers),
    },
  }

  action userStops(s: str): bool = all {
    mayStop(s),
    st' = { ...st,
      // A manual stop keeps the agent's record as a last session whether or
      // not the work is done (`keep_stopped_as_last_sessions`).
      agent: setAgent(s,
        if (agentOf(s) == LaunchQueued or agentOf(s) == NoAgent) NoAgent else Stopped(UserStop)),
      prepStopped: if (home(s) == Preparing(AwaitingBlockers)) st.prepStopped.set(s, true)
        else st.prepStopped,
    },
  }

  // `decide`: `Finished` while `Running` or `Stopping`, which is the
  // agent's own exit unless its wrapper saved it for the stop
  // (`ends_for_stop`); `exit::exit` then keeps its last session only while
  // its assignment is unfinished.
  action exits(s: str, cause: StopCause): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    leavesLastSession(cause),
    st' = { ...st, agent: setAgent(s, ended(s, cause)) },
  }

  // Withdrawing a completion reopens the threads it closed.
  def withdrawCompletion(s: str): State = { ...st,
    work: st.work.set(s, Open),
    waitingThread: st.waitingThread.set(s, st.waitingThread.get(s) or st.closedByDone.get(s)),
    closedByDone: st.closedByDone.set(s, false),
  }

  // `shoal resume` refuses a failed workspace and one still preparing. It
  // restores a saved agent, which says the work is not finished: it
  // withdraws the completion where the space allows, and resumes anyway
  // where it does not (`reopen_for_resume`). A failed launch queues again
  // and keeps the completion.
  def resumable(p: Presence): bool = and {
    isLive(p),
    p != Failed,
    p != Restoring,
    not(isPreparing(p)),
    not(isRemoving(p)),
    not(isMoving(p)),
  }

  // Both a failed launch's retry (`ensure_recordable`) and a saved agent's
  // restore (`insert`) need a ready workspace, or a chat.
  def mayResume(s: str): bool = and {
    resumable(home(s)),
    home(s) == Ready,
    or {
      agentOf(s) == LaunchFailed,
      isSaved(agentOf(s)),
      isQueuedRestore(agentOf(s)),
      // Queueing a restore again keeps its entry whatever its state, an
      // admitted one included (`insert`, `keep_wrapper_restore`).
      isStarting(agentOf(s)) and not(isLaunch(agentOf(s))),
    },
  }

  // Queueing a saved agent's restore (`add_stopped_restore`) says the work
  // is not finished, so it withdraws a done space's completion, whoever
  // asks: a resume, a reopen's resume or a move that stays here. The
  // withdrawal commits with the restore (`reopening::reopen`), so this is
  // one step.
  // `queue_stopped_restore` reuses an entry already queued, and keeps an
  // asleep agent's waiting wrapper (`keep_wrapper_restore`).
  def resumedIn(s: str): Agent = match agentOf(s) {
    | Asleep(r) => RestoreQueued(sleepCarrier(r, st.wrapperWaits.get(s)))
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

  // `decide`: `StopAsked` while `Running` sends the restart's stop.
  def mayRestart(s: str): bool = and {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
  }

  action restartBegins(s: str): bool = all {
    mayRestart(s),
    st' = { ...st, agent: setAgent(s, Restarting) },
  }

  // `decide`: `Settled` while `Waiting` resumes the agent in place, or
  // hands it to a new wrapper, which then registers.
  action restartEnds(s: str): bool = all {
    agentOf(s) == Restarting,
    takesRegistration(s),
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  // A start that fails leaves the agent's record for `shoal resume`.
  // `decide`: a failed step of the restart's wait fails it as it cancels
  // the restore.
  action restartFails(s: str): bool = all {
    agentOf(s) == Restarting,
    st' = { ...st, agent: setAgent(s, Stopped(RestartFailed)) },
  }

  // A daemon that crashes loses track of running agents. On the next start,
  // every lifecycle operation it left in a workspace is failed, except a
  // preparation that waits with nothing started (quarantine.rs); a chat,
  // which has no worktree, stays. An automatic restore that was starting
  // goes back to the queue; a launch's start goes on, and so does a restart,
  // whose record keeps its steps (`restarts::record`).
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
      // The build ended with the daemon, and the next start removes every
      // task space but a waiting job's, whose entry stays in the store
      // (`remove_leftover_tasks`).
      seedBuild: st.seedBuild.set(m, REPOSITORIES.mapBy(r => false)),
      taskSpaces: st.taskSpaces.set(m, 0),
      // A claim the crash cut off before its job ran ends: its space goes
      // with its entry, and the next poll queues the job anew. One cut off
      // before it recorded the claim keeps its entry, whose next claim
      // takes the workspace again. A running job outlives the daemon, and
      // the next start keeps the task space a claim names.
      jobEntry: st.jobEntry.set(m, JOBS.mapBy(j =>
        st.jobEntry.get(m).get(j)
          and Set(JobTask, JobRecorded).contains(st.jobSpace.get(m).get(j)))),
      jobSpace: st.jobSpace.set(m, JOBS.mapBy(j =>
        if (Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j))
            and not(st.jobRuns.get(m).get(j)))
          NoJobSpace
        else st.jobSpace.get(m).get(j))),
      agent: st.agent.keys().mapBy(s =>
        if (st.agentAt.get(s) != m) agentOf(s)
        else if (agentOf(s) == Restarting) Restarting
        else if (runs(agentOf(s))) Unknown
        else if (agentOf(s) == RestoreStarting(ByDaemon) and st.recoveryRestore.get(s))
          RestoreQueued(ByDaemon)
        else agentOf(s)),
      // The next daemon's restores wait for the link as they start instead.
      hubWait: st.hubWait.keys().mapBy(s => st.hubWait.get(s) and st.agentAt.get(s) != m),
    },
  }

  // A waiting wrapper that reattaches after a daemon restart, to a restore
  // whose resume never arrived, queues it again for a fresh admission
  // (`record_waiting_restore`), keeping the wrapper. `decide`:
  // `ReattachedWaiting` continues the wait from its proof.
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

  // A reattaching wrapper keeps the turn its agent is in. `decide`: it
  // returns `Running`, with the stop the previous daemon asked.
  action wrapperReattaches(s: str, turn: Agent): bool = all {
    agentOf(s) == Unknown,
    Set(Working, Waiting, Idle).contains(turn),
    st' = { ...st, agent: setAgent(s, turn) },
  }

  // A reboot ends the waiting wrapper of an asleep agent or of its restore.
  // The daemon saves the agent's record as it was (`save_ended_agent`), with
  // its reason and load details, so only the wrapper goes.
  def wrapperOutlivedByBoot(s: str): bool = and {
    st.wrapperWaits.get(s),
    isAsleep(agentOf(s)) or isQueuedRestore(agentOf(s)) or agentOf(s) == RestoreStarting(ByWrapper)
      or agentOf(s) == RestoreStarting(ByDaemon),
  }

  // The daemon adopts a dead wrapper's restore and queues it again, so a
  // restore that was starting waits for a fresh admission (`adopt`).
  pure def adopted(a: Agent): Agent = match a {
    | RestoreQueued(_) => RestoreQueued(ByDaemon)
    | RestoreStarting(_) => RestoreQueued(ByDaemon)
    | _ => a
  }

  action rebootEndsAWaitingWrapper(s: str): bool = all {
    wrapperOutlivedByBoot(s),
    st' = { ...st,
      agent: setAgent(s, adopted(agentOf(s))),
      wrapperWaits: st.wrapperWaits.set(s, false),
    },
  }

  // An agent whose processes ended with an earlier boot comes back as after
  // a shutdown, or waits for `shoal resume` without a session.
  action earlierBoot(s: str, hasSession: bool): bool = all {
    agentOf(s) == Unknown,
    st' = { ...st,
      agent: setAgent(s, if (hasSession) Asleep(Shutdown) else Stopped(Lost)),
      wrapperWaits: st.wrapperWaits.set(s, false),
    },
  }

  // A same-boot agent whose wrapper ended without reporting its stop waits
  // for `shoal resume` once its processes are proven stopped, whatever
  // session it had: its user may have quit it (`save_for_resume`).
  action wrapperEndsUnreported(s: str): bool = all {
    agentOf(s) == Unknown,
    st' = { ...st,
      agent: setAgent(s, Stopped(UserStop)),
      wrapperWaits: st.wrapperWaits.set(s, false),
    },
  }

  // ---- Work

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

  // `shoal done` removes the blockers, closes the threads that wait, forgets
  // the last sessions, and cancels the restores the daemon would carry out,
  // with a restart under way; their recovery records stay for a resume. One
  // transaction makes every change (`persist_completion`, `finish_work`), so
  // this is one step. A repeat fails only when it would change nothing
  // (`decide::done`).
  def mayMarkDone(s: str, cleanup: bool): bool = and {
    takesCompletionAnywhere(s),
    or {
      st.work.get(s) != Done(cleanup),
      st.waitingThread.get(s),
      st.blocked.get(s),
    },
  }

  pure def cancelledByDone(a: Agent, wrapper: bool): bool = match a {
    | RestoreQueued(c) => c == ByDaemon
    | RestoreStarting(c) => c == ByDaemon
    | Restarting => true
    | Asleep(r) => sleepCarrier(r, wrapper) == ByDaemon
    | _ => false
  }

  pure def afterDone(a: Agent, wrapper: bool): Agent = match a {
    | RestoreQueued(c) => if (c == LastSession) NoAgent else if (c == ByDaemon) Stopped(WorkDone) else a
    | RestoreStarting(c) => if (c == LastSession) NoAgent else if (c == ByDaemon) Stopped(WorkDone) else a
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

  // ---- Claims that keep a space

  action hold(s: str): bool = all {
    takesClaimsAnywhere(s),
    not(st.held.get(s)),
    st' = { ...st, held: st.held.set(s, true) },
  }

  // Release is open in every state, so a hold never traps a space.
  action release(s: str): bool = all {
    st.held.get(s),
    st' = { ...st, held: st.held.set(s, false) },
  }

  action threadOpens(s: str): bool = all {
    takesClaimsAnywhere(s),
    not(st.waitingThread.get(s)),
    st' = { ...st, waitingThread: st.waitingThread.set(s, true) },
  }

  // ---- Task spaces

  def seedBuilds(m: str): int =
    REPOSITORIES.filter(r => st.seedBuild.get(m).get(r)).size()

  // The daemon records a seed build's task space before it queues the
  // build, whose entry names it (`admit_seed_build`). A repository's builds
  // wait one at a time, behind its slot's gate.
  action seedBuildQueues(m: str, r: str): bool = all {
    not(st.seedBuild.get(m).get(r)),
    st' = { ...st,
      seedBuild: st.seedBuild.setBy(m, builds => builds.set(r, true)),
      taskSpaces: st.taskSpaces.set(m, st.taskSpaces.get(m) + 1),
    },
  }

  // The build ends, fails, is stopped by protection, is cancelled, or gives
  // up its admission for a tip its snapshot holds.
  action seedBuildEnds(m: str, r: str): bool = all {
    st.seedBuild.get(m).get(r),
    st' = { ...st, seedBuild: st.seedBuild.setBy(m, builds => builds.set(r, false)) },
  }

  // An ended build's admission drops its task space, which a removal
  // takes after the build's end (`TaskSpace`'s drop); it never takes the
  // space of a build that waits or runs.
  def mayRemoveTaskSpace(m: str): bool =
    st.taskSpaces.get(m) > seedBuilds(m)

  action taskSpaceGoes(m: str): bool = all {
    mayRemoveTaskSpace(m),
    st' = { ...st, taskSpaces: st.taskSpaces.set(m, st.taskSpaces.get(m) - 1) },
  }

  // ---- CI jobs' spaces

  def setJob(m: str, j: str, entry: bool, space: JobSpace): State = { ...st,
    jobEntry: st.jobEntry.setBy(m, jobs => jobs.set(j, entry)),
    jobSpace: st.jobSpace.setBy(m, jobs => jobs.set(j, space)),
  }

  // A poll queues a waiting job in a task space recorded in the same
  // transaction, which its entry names (`queue_job`).
  action jobQueues(m: str, j: str): bool = all {
    not(st.jobEntry.get(m).get(j)),
    st.jobSpace.get(m).get(j) == NoJobSpace,
    st' = setJob(m, j, true, JobTask),
  }

  // A waiting job leaves the queue unclaimed: another runner took it, its
  // run was cancelled or superseded, or it was passed over or cancelled in
  // the queue. Its space goes with its entry, which frees its number.
  action jobLeavesUnclaimed(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobTask,
    st' = setJob(m, j, false, NoJobSpace),
  }

  // The repository's runner is turned off: every job entry goes, with the
  // task spaces they name. A claim under way keeps the space it made or
  // runs its job in, which its own end settles (`remove_job_spaces`).
  action jobsForgotten(m: str): bool = all {
    JOBS.exists(j => st.jobEntry.get(m).get(j)),
    st' = { ...st,
      jobEntry: st.jobEntry.set(m, JOBS.mapBy(j => false)),
      jobSpace: st.jobSpace.set(m, JOBS.mapBy(j =>
        if (st.jobSpace.get(m).get(j) == JobTask) NoJobSpace
        else st.jobSpace.get(m).get(j))),
    },
  }

  // Admission admits the job and its claim records the job's workspace in
  // its space, keeping its number (`take_for_workspace`).
  action jobWorkspaceRecorded(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobTask,
    st' = setJob(m, j, true, JobRecorded),
  }

  // The claim records itself in a transaction of its own. A claim made
  // again after a crash takes the workspace it recorded while it is still
  // pending (`pending_job_workspace`).
  action jobClaimed(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobRecorded,
    st' = setJob(m, j, true, JobWorkspace),
  }

  // A job whose containers check out their own code needs no worktree:
  // its claim records itself on the task space it waits in, keeping its
  // number, without a checkout (`claim_task_space`).
  action jobTaskClaimed(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    st.jobSpace.get(m).get(j) == JobTask,
    st' = setJob(m, j, true, JobTaskClaimed),
  }

  // The claim gives way before the job runs, as its permit pool is full or
  // the system shuts down: a worktree goes, and the space waits again as
  // the job's task space (`return_job_workspace`, `return_task_space`).
  // One whose entry went meanwhile goes too.
  action claimGivesWay(m: str, j: str): bool = all {
    Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j)),
    not(st.jobRuns.get(m).get(j)),
    val entry = st.jobEntry.get(m).get(j)
    st' = setJob(m, j, entry, if (entry) JobTask else NoJobSpace),
  }

  // The claim fails, as its record, its checkout or its launch does: the
  // space goes with its entry, and the job is passed over.
  action claimFails(m: str, j: str): bool = all {
    Set(JobRecorded, JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j)),
    not(st.jobRuns.get(m).get(j)),
    st' = setJob(m, j, false, NoJobSpace),
  }

  // The claim launches the forge's runner, whose job takes the entry's
  // slot over in the same space.
  action jobLaunches(m: str, j: str): bool = all {
    st.jobEntry.get(m).get(j),
    Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j)),
    st' = { ...setJob(m, j, false, st.jobSpace.get(m).get(j)),
      jobRuns: st.jobRuns.setBy(m, jobs => jobs.set(j, true)),
    },
  }

  // The forge ends the job, and its space goes.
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

  // ---- Every event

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
      hold(s),
      release(s),
      threadOpens(s),
      threadAnswered(s),
      seedBuildQueues(m, r),
      seedBuildEnds(m, r),
      taskSpaceGoes(m),
      jobQueues(m, j),
      jobLeavesUnclaimed(m, j),
      jobsForgotten(m),
      jobWorkspaceRecorded(m, j),
      jobClaimed(m, j),
      jobTaskClaimed(m, j),
      claimGivesWay(m, j),
      claimFails(m, j),
      jobLaunches(m, j),
      jobEnds(m, j),
    }
  }

  // ---- Rules that hold in every state

  // An agent runs only where its own copy of the space exists with its
  // worktree set up: never while it prepares or reopens, and never after
  // it is removed.
  val agentRunsWhereItsSpaceIs = SPACES.forall(s =>
    runs(agentOf(s)) implies
      (isLive(home(s)) and home(s) != Restoring and not(isPreparing(home(s)))))

  // An agent starts only in a live copy of its space.
  val noStartOutsideItsSpace = SPACES.forall(s =>
    isStarting(agentOf(s)) implies isLive(home(s)))

  // A removed space keeps no agent that runs or waits to start, no claim and
  // no completion.
  val goneSpaceKeepsNothing = SPACES.forall(s =>
    gone(s) implies and {
      isDown(agentOf(s)),
      not(st.held.get(s)),
      not(st.waitingThread.get(s)),
      not(isDone(st.work.get(s))),
    })

  // A child never outlives its parent: a removal takes the spaces below it,
  // and a restore or a reparent puts a space only below a parent that
  // takes it.
  val childNeverOutlivesParent = SPACES.forall(c =>
    (attached(c) and gone(parentOf(c))) implies gone(c))

  // A chat has no worktree, so it has no setup, failure or operation.
  val chatHasNoWorktreeStates = CHATS.forall(s => MACHINES.forall(m =>
    not(isPreparing(at(m, s)) or at(m, s) == Failed or isBusy(at(m, s)))))

  // Each seed build that waits or runs has a task space of its own, whose
  // number selects it.
  val seedBuildHasATaskSpace = MACHINES.forall(m =>
    st.taskSpaces.get(m) >= seedBuilds(m))

  // A job's entry names its space: the task space it waits in, or the
  // workspace its claim made of that space.
  val jobEntryNamesItsSpace = MACHINES.forall(m => JOBS.forall(j =>
    st.jobEntry.get(m).get(j) implies st.jobSpace.get(m).get(j) != NoJobSpace))

  // A job's task space lasts only while its entry waits, so its number
  // goes once the job leaves the queue.
  val jobTaskSpaceHasItsEntry = MACHINES.forall(m => JOBS.forall(j =>
    st.jobSpace.get(m).get(j) == JobTask implies st.jobEntry.get(m).get(j)))

  // A running job runs in the workspace its claim made of its space, or in
  // that space as it is for a job without a worktree.
  val runningJobKeepsItsSpace = MACHINES.forall(m => JOBS.forall(j =>
    st.jobRuns.get(m).get(j)
      implies Set(JobWorkspace, JobTaskClaimed).contains(st.jobSpace.get(m).get(j))))

  // A start that waits in the hub's pool has no record on any machine.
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

  // ---- Scenarios

  // A ready workspace on m1 with its agent idle.
  action soloRuns = all {
    st' = { ...st,
      presence: setPresence("m1", "solo", Ready),
      agent: setAgent("solo", Idle),
      agentAt: st.agentAt.set("solo", "m1"),
    },
  }

  // The lead chat and its workspace on m1, without agents.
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
  // A cancelled seed build frees its task space's number, and the next
  // build takes a space of its own.
  run aSeedBuildsEndFreesItsTaskSpaceTest =
    init
      .then(seedBuildQueues("m1", "r1"))
      .then(seedBuildEnds("m1", "r1"))
      .then(seedBuildQueues("m1", "r1"))
      .expect(st.taskSpaces.get("m1") == 2)
      .then(taskSpaceGoes("m1"))
      .expect(st.taskSpaces.get("m1") == 1 and not(mayRemoveTaskSpace("m1")))
  // Two repositories' builds wait at once, each in a task space of its own,
  // and one's end frees only its own.
  run eachRepositorysSeedBuildHasItsOwnTaskSpaceTest =
    init
      .then(seedBuildQueues("m1", "r1"))
      .then(seedBuildQueues("m1", "r2"))
      .expect(st.taskSpaces.get("m1") == 2 and not(mayRemoveTaskSpace("m1")))
      .then(seedBuildEnds("m1", "r2"))
      .then(taskSpaceGoes("m1"))
      .expect(st.taskSpaces.get("m1") == 1 and st.seedBuild.get("m1").get("r1")
        and not(mayRemoveTaskSpace("m1")))
  // A job keeps its space from queue to end, through a claim that gives
  // way and waits again, and its end frees the space.
  run aJobKeepsItsSpaceFromQueueToEndTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobWorkspaceRecorded("m1", "j1"))
      .then(jobClaimed("m1", "j1"))
      .then(claimGivesWay("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobTask and st.jobEntry.get("m1").get("j1"))
      .then(jobWorkspaceRecorded("m1", "j1"))
      .then(jobClaimed("m1", "j1"))
      .then(jobLaunches("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobWorkspace
        and not(st.jobEntry.get("m1").get("j1")))
      .then(jobEnds("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == NoJobSpace)
  // A restart keeps a waiting job's space with its entry, and a running
  // job's workspace.
  run aRestartKeepsWaitingAndRunningJobsSpacesTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobQueues("m1", "j2"))
      .then(jobWorkspaceRecorded("m1", "j2"))
      .then(jobClaimed("m1", "j2"))
      .then(jobLaunches("m1", "j2"))
      .then(soloRuns)
      .then(daemonCrashes("m1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobTask
        and st.jobSpace.get("m1").get("j2") == JobWorkspace and invariants)
  // A job without a worktree runs in its task space under its number,
  // through a restart, and its end frees the space; its claim gives way as
  // a workspace's does.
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
  // A claim a crash cut off once it recorded the job's workspace, before
  // it recorded itself, is made again in that workspace, and the job runs
  // under its number.
  run aClaimACrashCutOffBeforeRecordingItIsMadeAgainTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobWorkspaceRecorded("m1", "j1"))
      .then(soloRuns)
      .then(daemonCrashes("m1"))
      .expect(st.jobSpace.get("m1").get("j1") == JobRecorded
        and st.jobEntry.get("m1").get("j1") and invariants)
      .then(jobClaimed("m1", "j1"))
      .then(jobLaunches("m1", "j1"))
      .expect(st.jobRuns.get("m1").get("j1") and invariants)
  // A claim that gives way after the repository's jobs were forgotten
  // leaves no space behind.
  run aClaimThatGivesWayWithoutItsEntryFreesItsSpaceTest =
    init
      .then(jobQueues("m1", "j1"))
      .then(jobWorkspaceRecorded("m1", "j1"))
      .then(jobClaimed("m1", "j1"))
      .then(jobsForgotten("m1"))
      .then(claimGivesWay("m1", "j1"))
      .expect(st.jobSpace.get("m1").get("j1") == NoJobSpace and invariants)
  // A restart forgets a queued seed build and frees its task space.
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

  // A resume of the recovery record a done space keeps reopens its work.
  run resumeReopensDoneWorkTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(done("solo", false))
      .then(userResumes("solo"))
      .expect(st.work.get("solo") == Open and agentOf("solo") == RestoreQueued(ByDaemon))

  // An agent that ends in a done space leaves no last session, and `done`
  // forgets one left before it, so neither has anything to resume.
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

  // Retrying a failed launch says nothing of the work.
  run resumeOfAFailedLaunchKeepsTheCompletionTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(startFails("solo"))
      .then(done("solo", false))
      .then(userResumes("solo"))
      .expect(st.work.get("solo") == Done(false) and agentOf("solo") == LaunchQueued)

  // A launch its machine never admits fails, keeps its space from no
  // removal, and a resume queues it again.
  run unadmittableLaunchFailsAndResumesTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(neverAdmitted("solo"))
      .expect(agentOf("solo") == LaunchFailed and not(ownKept("solo")))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == LaunchQueued)

  // A resume of a saved agent is refused while an operation holds the
  // workspace, and the completion stays.
  run resumeDuringAnOperationIsRefusedTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(done("solo", false))
      .then(reserve("m1", "solo"))
      .expect(not(mayResume("solo")) and st.work.get("solo") == Done(false))

  // `done` cancels a restore the daemon queued, so the done work does not
  // start again.
  run doneCancelsAQueuedRestoreTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(wakes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == Stopped(WorkDone))

  // `done` cancels the restore a block left.
  run doneCancelsTheBlockedRestoreTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(done("solo", false))
      .expect(agentOf("solo") == Stopped(WorkDone) and not(st.blocked.get("solo")))

  // A done space's agent may still record a blocker and sleep for it
  // (`set_progress` checks no completion). The daemon queues no automatic
  // restore for done work, so clearing the blocker leaves it asleep.
  run blockedAfterDoneWaitsForAResumeTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(blockersClear("solo"))
      .expect(not(mayWake("solo")) and agentOf("solo") == Asleep(SleptBlocked))

  // A protection stop after `done` waits for a resume.
  run doneHoldsBackAProtectionRestoreTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(stopsFromOutside("solo", Protection))
      .expect(not(mayWake("solo")))

  // A between-turns stop keeps its restore through `done`.
  run doneLetsABetweenTurnsSleepWakeTest =
    init.then(soloRuns)
      .then(sleeps("solo", MakingRoom))
      .then(done("solo", false))
      .then(wakes("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByWrapper))

  // Completion closes a waiting thread, and withdrawing it reopens it.
  run doneClosesWaitingThreadsTest =
    init.then(soloRuns)
      .then(threadOpens("solo"))
      .then(done("solo", true))
      .expect(not(st.waitingThread.get("solo")) and not(ownKept("solo")))
      .then(undoDone("solo"))
      .expect(st.waitingThread.get("solo"))

  // A repeated completion closes a thread opened since.
  run repeatedDoneClosesANewThreadTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(threadOpens("solo"))
      .then(done("solo", false))
      .expect(not(st.waitingThread.get("solo")))

  // Another completion may change the cleanup it requests; an identical
  // one fails.
  run doneChangesItsCleanupTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .expect(not(mayMarkDone("solo", false)))
      .then(done("solo", true))
      .expect(st.work.get("solo") == Done(true))

  // Completion cleanup stops a running agent instead of waiting for it.
  run cleanupStopsARunningAgentTest =
    init.then(soloRuns)
      .then(done("solo", true))
      .then(cleanupDue("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .expect(gone("solo") and agentOf("solo") == Stopped(SpaceRemoved))

  // A chat's undo during its unattended removal reopens a thread, which
  // retains the chat.
  // It takes no child once that happened.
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


  // The sweep under a completed parent leaves a held child.
  run heldChildStaysUnderADoneParentTest =
    init.then(leadAndWork)
      .then(hold("work"))
      .then(done("lead", true))
      .expect(not(maySweepUnder("m1", "work")))

  // The parent's own completion cleanup takes its children whatever keeps
  // them, as every parent's removal does (`Removal::of_child`).
  run parentCleanupTakesAHeldChildTest =
    init.then(leadAndWork)
      .then(hold("work"))
      .then(done("lead", true))
      .then(cleanupDue("m1", "lead"))
      .then(cascade("m1", "work"))
      .then(removalEnds("m1", "work"))
      .then(removalEnds("m1", "lead"))
      .expect(gone("lead") and gone("work"))

  // A child in an operation cannot go, which retains its parent.
  run busyChildRetainsItsParentTest =
    init.then(leadAndWork)
      .then(reserve("m1", "work"))
      .then(remove("m1", "lead"))
      .expect(not(mayCascade("m1", "work")) and not(mayEndRemoval("m1", "lead")))
      .then(removalFails("m1", "lead", false))
      .expect(at("m1", "lead") == Ready)

  // A restored space reopens without its completion, with the threads its
  // removal closed, and is set up again.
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
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  // A reopen whose setup fails leaves its agents for `shoal resume`.
  run failedSetupDropsTheReopensResumeTest =
    init.then(soloRuns)
      .then(remove("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .then(restore("m1", "solo", true))
      .then(restoreEnds("m1", "solo"))
      .then(setupFails("m1", "solo"))
      .expect(not(st.resumeOnReady.get("solo")) and agentOf("solo") == Stopped(SpaceRemoved))

  // A daemon crash fails the operation it left, while the agent's wrapper
  // may still run.
  run crashFailsTheOperationTest =
    init.then(soloRuns)
      .then(reserve("m1", "solo"))
      .then(daemonCrashes("m1"))
      .expect(at("m1", "solo") == Failed and agentOf("solo") == Unknown and invariants)

  // `shoal stop` cancels a waiting launch.
  run stopCancelsAWaitingLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(userStops("solo"))
      .expect(agentOf("solo") == NoAgent)

  // A move ends the space on its source once the destination has it, and
  // the destination may resume the agent first.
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

  // The import resumes an agent the user stopped before the move.
  run importResumesAStoppedAgentTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", true))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(reopenedResumes("m2", "solo"))
      .expect(agentOf("solo") == RestoreQueued(LastSession))

  // A move whose import took nothing restores the agents it stopped where
  // they were, and leaves an asleep agent asleep.
  run abortedMoveRestoresTheAgentTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(at("m1", "solo") == Ready and agentOf("solo") == RestoreQueued(ByDaemon))

  run abortedMoveStopsAnAsleepAgentTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == Stopped(MovedAway) and not(mayWake("solo")))

  // The same holds for a restore the agent's waiting wrapper had queued.
  run abortedMoveStopsAQueuedWrapperRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == Stopped(MovedAway) and not(mayWake("solo")))

  // A delivered move ends the source even after the destination removed the
  // space.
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

  // A source that changed since its checkpoint stays as a second copy.
  run changedSourceStaysAsASecondCopyTest =
    init
      .then(create("m1", "solo", false, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(sourceStays("solo", "m1"))
      .expect(at("m1", "solo") == Ready and at("m2", "solo") == Restoring)

  // A lifecycle operation holds back a launch's registration until it ends.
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

  // A space restored at the top level while its parent was gone stays
  // outside the parent's tree once the parent is restored: the parent's
  // completion cleanup neither takes it nor waits for it.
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

  // `done` cancels the queued restore of a resumed last session and forgets
  // the session, so nothing is left to resume.
  run doneDropsAResumedLastSessionTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == NoAgent and not(mayResume("solo")))

  // A resume of an agent asleep between turns keeps its wrapper's restore,
  // which `done` leaves in place.
  run resumeKeepsTheWrappersRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(userResumes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == RestoreQueued(ByWrapper))

  // An import with `--no-resume` leaves an asleep agent stopped, so it
  // does not wake there.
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

  // A reopen's resume and a move that stays here withdraw a done space's
  // completion, as every queued restore of a saved agent does.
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
        and agentOf("solo") == RestoreQueued(ByDaemon))

  run abortedMoveWithdrawsTheCompletionTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(st.work.get("solo") == Open and agentOf("solo") == RestoreQueued(ByDaemon))

  // A move does not carry the space's holds: the removal record has none.
  run moveLeavesTheHoldsBehindTest =
    init
      .then(create("m1", "solo", false, false))
      .then(setupEnds("m1", "solo"))
      .then(hold("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(sourceEnds("solo", "m1"))
      .expect(not(st.held.get("solo")))

  // Removing the second copy a move left behind leaves the home copy's
  // claims and completion alone.
  run removingTheStayingSourceKeepsTheHomeClaimsTest =
    init
      .then(create("m1", "solo", false, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2", false))
      .then(restoreEnds("m2", "solo"))
      .then(setupEnds("m2", "solo"))
      .then(hold("solo"))
      .then(done("solo", false))
      .then(sourceStays("solo", "m1"))
      .then(remove("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .expect(and {
        st.held.get("solo"),
        st.work.get("solo") == Done(false),
        at("m2", "solo") == Ready,
        at("m1", "solo") == Removed,
      })

  // An agent that slept before an import arrives without its wrapper:
  // nothing wakes it before the reopen queues a daemon restore, which a
  // completion recorded meanwhile does not stop.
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
      .expect(agentOf("solo") == RestoreQueued(ByDaemon) and st.work.get("solo") == Open)

  // Removing the copy a move left behind leaves the import's pending
  // resume at the destination.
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
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  // A move that took nothing restores only what it stopped itself, not an
  // agent an earlier `--no-resume` import left stopped.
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

  // A failed launch keeps nothing from cleanup.
  run cleanupAfterAFailedLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(startFails("solo"))
      .then(done("solo", true))
      .then(cleanupDue("m1", "solo"))
      .expect(isRemoving(at("m1", "solo")))

  // A failed removal of a preparation that waits for blockers leaves it
  // waiting, so no agent registers without setup.
  run failedRemovalKeepsAWaitingPreparationTest =
    init
      .then(create("m1", "solo", true, true))
      .then(remove("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(at("m1", "solo") == Preparing(AwaitingBlockers) and not(takesRegistration("solo")))

  // A move keeps a queued launch, so a move that took nothing leaves it
  // queued here.
  run abortedMoveKeepsAQueuedLaunchTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .expect(not(mayStopForMove("m1", "solo")))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == LaunchQueued and at("m1", "solo") == Ready)

  // A move cancels a restore queued before it, and an abort leaves that
  // agent's session saved rather than queueing it again.
  run abortedMoveLeavesARestoreQueuedBeforeItTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == Stopped(UserStop) and st.savedBeforeMove.get("solo"))

  // A record saved after the move started, as by a protection stop while
  // it runs, is one the move restores when it takes nothing.
  run abortedMoveRestoresARecordSavedSinceItStartedTest =
    init.then(soloRuns)
      .then(moveStarts("solo", "m1", "m2"))
      .then(stopsFromOutside("solo", Protection))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  // A failed removal leaves a queued launch queued, since only the deletion
  // of the space's record drops it; a removal that ends drops it.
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

  // A workspace's stop is refused while a removal holds it, so a failed
  // removal leaves its queued launch.
  run stopDuringRemovalIsRefusedTest =
    init
      .then(create("m1", "solo", true, false))
      .then(setupEnds("m1", "solo"))
      .then(remove("m1", "solo"))
      .expect(not(takesStop("solo")))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == LaunchQueued)

  // A removal keeps a queued last session's restore as a last session, so
  // a completion after the reopen forgets it.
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

  // A workspace that isn't ready takes no child, new or restored; a child
  // restored meanwhile opens at the top level.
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

  // A space moved to the top level before its parent's removal outlives
  // it; once the removal holds the parent, the space stays below it and
  // goes with it.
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

  // A removal of the parent refuses a reparent of the space below it, and a
  // parent being removed takes no space.
  run removalHoldsTheTreeAgainstReparentsTest =
    init.then(leadAndWork)
      .then(remove("m1", "lead"))
      .expect(not(mayReparent("m1", "work", "")))
      .then(removalFails("m1", "lead", false))
      .then(reparent("m1", "work", ""))
      .then(remove("m1", "lead"))
      .expect(not(mayReparent("m1", "work", "lead")))

  // A failed removal leaves an agent the daemon stopped asleep, with its
  // restore request.
  run failedRemovalKeepsADaemonRestoreRequestTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(remove("m1", "solo"))
      .expect(mayEndRemoval("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .expect(agentOf("solo") == Asleep(Shutdown) and at("m1", "solo") == Ready)

  // An agent asleep between turns keeps its waiting wrapper, an execution
  // that refuses setup.
  run waitingWrapperRefusesSetupTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .expect(hasExecution("solo"))
      .then(reserve("m1", "solo"))
      .then(operationEnds("m1", "solo"))
      .expect(at("m1", "solo") == Ready and hasExecution("solo"))

  // Retrying a failed launch needs a ready workspace.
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

  // A protection stop keeps the agent's wrapper waiting, an execution that
  // refuses setup; an agent of an earlier boot has none.
  run protectionStopKeepsTheWrapperTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .expect(hasExecution("solo"))
      .then(daemonCrashes("m1"))
      .expect(hasExecution("solo"))

  // A wrapper that ended unreported in this boot leaves its agent to the
  // user, where an earlier boot's agent with a session comes back.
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

  // A daemon crash sends an automatic restore that was starting back to
  // the queue, and leaves a resume's starting.
  run crashRequeuesOnlyAnAutomaticRestoreTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  run crashLeavesAResumesRestoreStartingTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", OutsideSignal))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .expect(agentOf("solo") == RestoreStarting(ByDaemon))

  // A protection stop's woken restore keeps the waiting wrapper, an
  // execution that still refuses setup.
  run wokenRestoreKeepsTheWrapperTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", Protection))
      .then(wakes("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon) and hasExecution("solo"))

  // A restore at boot that finds the hub out of reach waits in the queue,
  // which admits it once the machine reaches the hub.
  run restoreWaitsForTheHubTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(restoreFindsHubOutOfReach("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon) and not(mayAdmit("solo")))
      .then(reachesHub("m1"))
      .then(admit("solo"))
      .expect(agentOf("solo") == RestoreStarting(ByDaemon))

  // A daemon crash leaves an automatic restore starting when it follows no
  // recovery readings, such as one after a shutdown.
  run crashLeavesAShutdownRestoreStartingTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .expect(agentOf("solo") == RestoreStarting(ByDaemon))

  // A failed removal leaves a start no execution has registered for.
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

  // A move leaves a restore start no execution has registered for, and
  // the import brings its record.
  run moveLeavesAnUnregisteredStartTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .expect(not(mayStopForMove("m1", "solo")))
      .then(importArrives("solo", "m1", "m2", true))
      .expect(agentOf("solo") == Stopped(UserStop))

  // A restore without a waiting wrapper waits out an operation before the
  // daemon queues it.
  run restoreWithoutAWrapperWaitsOutAnOperationTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(reserve("m1", "solo"))
      .expect(not(mayWake("solo")))
      .then(operationEnds("m1", "solo"))
      .expect(mayWake("solo"))

  // A reboot ends a sleeper's waiting wrapper, which then neither counts as
  // an execution nor keeps setup from running.
  run rebootEndsASleepersWrapperTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == Asleep(SleptIdle) and not(hasExecution("solo")))
      .then(runSetup("m1", "solo"))
      .expect(at("m1", "solo") == Preparing(SettingUp))

  // A reboot keeps the sleep's reason, so a blocked agent still waits for
  // its blockers.
  run rebootKeepsABlockedSleepTest =
    init.then(soloRuns)
      .then(blockerAdded("solo"))
      .then(sleeps("solo", SleptBlocked))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == Asleep(SleptBlocked) and not(mayWake("solo")))

  // `shoal stop` cancels a restore the queue has admitted.
  run stopCancelsAnAdmittedRestoreTest =
    init.then(soloRuns)
      .then(userStops("solo"))
      .then(userResumes("solo"))
      .then(admit("solo"))
      .then(userStops("solo"))
      .expect(agentOf("solo") == Stopped(UserStop))

  // A named resume of a restore already queued reuses its entry and
  // withdraws the completion.
  run resumeReusesAQueuedRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(done("solo", false))
      .expect(agentOf("solo") == RestoreQueued(ByWrapper))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByWrapper) and st.work.get("solo") == Open
        and hasExecution("solo"))

  // After a reboot the daemon adopts a dead wrapper's restore, which a
  // completion then cancels, and a failed removal leaves.
  run doneCancelsAnAdoptedRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))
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
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  // An adopted restore that was starting goes back to the queue.
  run adoptionRequeuesAStartingRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  // The daemon requeues every adopted wrapper restore, whatever its sleep.
  run adoptionRequeuesEveryWrapperRestoreTest =
    init.then(soloRuns)
      .then(stopsFromOutside("solo", OutsideSignal))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .then(rebootEndsAWaitingWrapper("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByDaemon))

  // A named resume of an admitted wrapper restore reuses it, keeping its
  // admission and wrapper, and withdraws the completion.
  run resumeReusesAnAdmittedWrapperRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(done("solo", false))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreStarting(ByWrapper) and st.work.get("solo") == Open
        and hasExecution("solo"))

  // A manual stop after `done` keeps a last session to resume.
  run stopAfterDoneKeepsALastSessionTest =
    init.then(soloRuns)
      .then(done("solo", false))
      .then(userStops("solo"))
      .expect(agentOf("solo") == Stopped(UserStop) and mayResume("solo"))

  // A resume reuses an admitted restore without a waiting wrapper, of a
  // daemon record or of a last session.
  run resumeReusesAnAdmittedDaemonRestoreTest =
    init.then(soloRuns)
      .then(daemonCrashes("m1"))
      .then(earlierBoot("solo", true))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(userResumes("solo"))
      .expect(agentOf("solo") == RestoreStarting(ByDaemon))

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

  // Admission holds back a blocked stop's restore while new blockers stand.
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

  // An alert restores a blocked agent while its space is still blocked.
  // Idle before its first prompt reads the alert, it stays up for that
  // turn, and sleeps blocked again once the turn ends, until the next alert.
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

  // The user's resume engages them, so the blocked agent it restores stays
  // up for them after its turn, and sleeps blocked again once their wait
  // passes.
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

  // An alert that arrives after a blocked stop's restore was queued lets
  // admission start it while the space is still blocked.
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

  // A manual stop keeps a failed removal's saved record as a last session,
  // which a completion then forgets.
  run stopKeepsASavedRecordAsALastSessionTest =
    init.then(soloRuns)
      .then(remove("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalFails("m1", "solo", false))
      .then(userStops("solo"))
      .expect(agentOf("solo") == Stopped(UserStop))
      .then(done("solo", false))
      .expect(agentOf("solo") == NoAgent)

  // Stopping the agent of a waiting preparation leaves it for `shoal setup`.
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

  // A stop marks a waiting preparation without an agent stopped too.
  run stopMarksAnAgentlessPreparationStoppedTest =
    init
      .then(create("m1", "solo", false, true))
      .then(userStops("solo"))
      .expect(agentOf("solo") == NoAgent and not(mayClaimPreparation("m1", "solo"))
        and maySetUp("m1", "solo"))

  // A stopped preparation whose base space has no branch, or whose copied
  // workspace still prepares or stops, waits for it through `shoal setup`.
  run setupWaitsForTheSpaceItNeedsTest =
    init
      .then(create("m1", "solo", false, true))
      .then(userStops("solo"))
      .then(waitedSpaceUnready("m1", "solo"))
      .expect(not(maySetUp("m1", "solo")))
      .then(waitedSpaceSettles("solo"))
      .then(runSetup("m1", "solo"))
      .expect(at("m1", "solo") == Preparing(SettingUp))

  // A waiting wrapper reattaching to an admitted restore queues it again,
  // keeping the wrapper.
  run reattachingWrapperRequeuesItsRestoreTest =
    init.then(soloRuns)
      .then(sleeps("solo", SleptIdle))
      .then(wakes("solo"))
      .then(admit("solo"))
      .then(daemonCrashes("m1"))
      .then(waitingWrapperReattaches("solo"))
      .expect(agentOf("solo") == RestoreQueued(ByWrapper) and hasExecution("solo"))
}
