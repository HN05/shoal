// The state of spaces and their own agents, across a tree of spaces and the
// machines of a hub, as docs/design/states.md describes it.
module spaces {
  // ---- The regions of a space's state

  // Whether the space exists on a machine, and what its worktree does.
  type Presence =
    | Absent
    | Preparing
    | SetupFailed
    | Ready
    // A lifecycle operation holds the worktree, excluding every other.
    | Busy
    | Removing
    | Removed
    // A move to the named machine is recorded here.
    | Moving(str)
    | Restoring

  // What put an agent to sleep. None of these is the user's choice.
  type SleepReason =
    | SleptIdle
    | SleptBlocked
    | Protection
    | MakingRoom
    | OutsideSignal
    | Shutdown

  // What stopped an agent until `shoal resume`.
  type StopCause =
    | UserStop
    | OwnExit
    | CrashSignal
    | SpaceRemoved
    | MovedAway
    // `shoal done` cancelled the restore of an agent asleep for a block.
    | WorkDone

  type Agent =
    | NoAgent
    | Queued
    | Starting
    | LaunchFailed
    | Working
    | Waiting
    | Idle
    | Restarting
    // A daemon restarted and its wrapper has not reattached.
    | Unknown
    | Asleep(SleepReason)
    | Stopped(StopCause)

  // Done carries whether its completion requested cleanup.
  type Work = Open | Blocked | Done(bool)

  // Whether a removal runs, and whether the user asked for it.
  type Removal = NotRemoving | Manual | Unattended

  type State = {
    presence: str -> (str -> Presence),
    agent: str -> Agent,
    work: str -> Work,
    held: str -> bool,
    waitingThread: str -> bool,
    removal: str -> Removal,
    // Whether the destination of the space's recorded move has imported it.
    delivered: str -> bool,
    // Whether its completion closed a thread that waited, which withdrawing
    // the completion reopens.
    closedByDone: str -> bool,
  }

  // ---- The world the model explores

  pure val MACHINES = Set("m1", "m2")
  // A coordinating chat with a workspace below it and one below that, and a
  // top-level workspace that moves between machines.
  pure val SPACES = Set("lead", "work", "sub", "solo")
  pure val PARENT = Map("work" -> "lead", "sub" -> "work")
  pure val CHATS = Set("lead")

  pure def isChat(s: str): bool = CHATS.contains(s)
  pure def isRoot(s: str): bool = not(PARENT.keys().contains(s))
  pure def children(s: str): Set[str] =
    PARENT.keys().filter(c => PARENT.get(c) == s)
  // Every space below `s`, for a tree two levels deep.
  pure def below(s: str): Set[str] =
    children(s).union(children(s).map(c => children(c)).flatten())

  var st: State

  // ---- What each region's states mean

  pure def isLive(p: Presence): bool = match p {
    | Absent => false
    | Removed => false
    | _ => true
  }
  pure def isMoving(p: Presence): bool = match p {
    | Moving(_) => true
    | _ => false
  }
  // Live and not left behind by a move: where the space is now.
  pure def isHere(p: Presence): bool = isLive(p) and not(isMoving(p))
  // A space that takes commands and new work.
  pure def isOpen(p: Presence): bool = p == Ready or p == Busy
  // A removed space that a restore or an import may reopen.
  pure def canOpen(p: Presence): bool = p == Absent or p == Removed

  pure def runs(a: Agent): bool =
    a == Working or a == Waiting or a == Idle or a == Restarting or a == Unknown
  pure def pending(a: Agent): bool = a == Queued or a == Starting
  pure def isAsleep(a: Agent): bool = match a {
    | Asleep(_) => true
    | _ => false
  }
  pure def isStopped(a: Agent): bool = match a {
    | Stopped(_) => true
    | _ => false
  }
  // An agent that has nothing of the space left to run.
  pure def isDown(a: Agent): bool = a == NoAgent or isStopped(a)
  pure def isDone(w: Work): bool = match w {
    | Done(_) => true
    | _ => false
  }

  def at(m: str, s: str): Presence = st.presence.get(m).get(s)
  def gone(s: str): bool = MACHINES.forall(m => not(isLive(at(m, s))))
  def openOn(s: str): Set[str] = MACHINES.filter(m => isOpen(at(m, s)))
  def isOpenAnywhere(s: str): bool = openOn(s) != Set()
  def agentOf(s: str): Agent = st.agent.get(s)

  // What keeps the space itself from completion cleanup, which stops a
  // running agent through the removal path.
  def ownKept(s: str): bool = or {
    st.held.get(s),
    st.waitingThread.get(s),
    pending(agentOf(s)),
  }

  // ---- Updates of the state record

  def setPresence(m: str, s: str, p: Presence): str -> (str -> Presence) =
    st.presence.setBy(m, here => here.set(s, p))
  def setAgent(s: str, a: Agent): str -> Agent = st.agent.set(s, a)
  def setWork(s: str, w: Work): str -> Work = st.work.set(s, w)

  // ---- Initial state

  action init = st' = {
    presence: MACHINES.mapBy(m => SPACES.mapBy(s => Absent)),
    agent: SPACES.mapBy(s => NoAgent),
    work: SPACES.mapBy(s => Open),
    held: SPACES.mapBy(s => false),
    waitingThread: SPACES.mapBy(s => false),
    removal: SPACES.mapBy(s => NotRemoving),
    delivered: SPACES.mapBy(s => false),
    closedByDone: SPACES.mapBy(s => false),
  }

  // ---- Presence

  // `shoal start` queues an agent; `shoal create` makes the space without one.
  // A chat needs no setup.
  action create(m: str, s: str, withAgent: bool): bool = all {
    at(m, s) == Absent,
    gone(s),
    isRoot(s) or isOpen(at(m, PARENT.get(s))),
    st' = { ...st,
      presence: setPresence(m, s, if (isChat(s)) Ready else Preparing),
      agent: setAgent(s, if (withAgent) Queued else NoAgent),
      work: setWork(s, Open),
    },
  }

  action setupEnds(m: str, s: str): bool = all {
    at(m, s) == Preparing,
    st' = { ...st, presence: setPresence(m, s, Ready) },
  }

  action setupFails(m: str, s: str): bool = all {
    at(m, s) == Preparing,
    st' = { ...st, presence: setPresence(m, s, SetupFailed) },
  }

  // `shoal setup`.
  action retrySetup(m: str, s: str): bool = all {
    at(m, s) == SetupFailed,
    st' = { ...st, presence: setPresence(m, s, Preparing) },
  }

  // A stop, reconcile, return to a checkpoint or update reserves the worktree.
  action reserve(m: str, s: str): bool = all {
    not(isChat(s)),
    at(m, s) == Ready,
    st' = { ...st, presence: setPresence(m, s, Busy) },
  }

  action operationEnds(m: str, s: str): bool = all {
    at(m, s) == Busy,
    st' = { ...st, presence: setPresence(m, s, Ready) },
  }

  // ---- Removal

  // `shoal rm`, which removes the spaces below whatever keeps them.
  action remove(m: str, s: str): bool = all {
    Set(Preparing, SetupFailed, Ready).contains(at(m, s)),
    st' = { ...st,
      presence: setPresence(m, s, Removing),
      removal: st.removal.set(s, Manual),
    },
  }

  // Completion cleanup, once the grace period has run: nothing keeps the
  // space or a space below it.
  action cleanupDue(m: str, s: str): bool = all {
    at(m, s) == Ready,
    st.work.get(s) == Done(true),
    not(ownKept(s)),
    below(s).forall(c => not(isLive(at(m, c))) or (not(ownKept(c)) and at(m, c) != Busy)),
    st' = { ...st,
      presence: setPresence(m, s, Removing),
      removal: st.removal.set(s, Unattended),
    },
  }

  // A removal reaches a child, which waits for an operation that holds its
  // worktree. An unattended removal takes no child that something keeps.
  def mayCascade(m: str, c: str): bool = and {
    not(isRoot(c)),
    at(m, PARENT.get(c)) == Removing,
    Set(Preparing, SetupFailed, Ready).contains(at(m, c)),
    st.removal.get(PARENT.get(c)) == Manual or not(ownKept(c)),
  }

  action cascade(m: str, c: str): bool = all {
    mayCascade(m, c),
    st' = { ...st,
      presence: setPresence(m, c, Removing),
      removal: st.removal.set(c, st.removal.get(PARENT.get(c))),
    },
  }

  // The removal path stops the space's executions, saving their sessions,
  // and cancels a launch that has none.
  action removalStopsAgent(m: str, s: str): bool = all {
    at(m, s) == Removing,
    not(isDown(agentOf(s))),
    val a = agentOf(s)
    st' = { ...st,
      agent: setAgent(s, if (runs(a) or isAsleep(a)) Stopped(SpaceRemoved) else NoAgent),
    },
  }

  // The space goes once its agent is down and every space below has gone.
  // Its claims go with its record.
  def mayEndRemoval(m: str, s: str): bool = and {
    at(m, s) == Removing,
    isDown(agentOf(s)),
    below(s).forall(c => gone(c)),
  }

  action removalEnds(m: str, s: str): bool = all {
    mayEndRemoval(m, s),
    st' = { ...st,
      presence: setPresence(m, s, Removed),
      held: st.held.set(s, false),
      waitingThread: st.waitingThread.set(s, false),
      closedByDone: st.closedByDone.set(s, false),
      removal: st.removal.set(s, NotRemoving),
    },
  }

  // A failed removal, or a child that cannot go, retains the space.
  action removalFails(m: str, s: str): bool = all {
    at(m, s) == Removing,
    st' = { ...st,
      presence: setPresence(m, s, Ready),
      removal: st.removal.set(s, NotRemoving),
    },
  }

  // `shoal restore` reopens a removed space below its parent. Its agent
  // waits for `shoal resume`.
  action restore(m: str, s: str): bool = all {
    at(m, s) == Removed,
    gone(s),
    isRoot(s) or isOpen(at(m, PARENT.get(s))),
    st' = { ...st, presence: setPresence(m, s, Restoring) },
  }

  action restoreEnds(m: str, s: str): bool = all {
    at(m, s) == Restoring,
    st' = { ...st, presence: setPresence(m, s, Ready) },
  }

  // ---- Moves between machines

  // The model moves only a top-level space with nothing below it.
  action moveStarts(s: str, src: str, dst: str): bool = all {
    src != dst,
    isRoot(s),
    below(s).forall(c => gone(c)),
    at(src, s) == Ready,
    canOpen(at(dst, s)),
    st' = { ...st,
      presence: setPresence(src, s, Moving(dst)),
      delivered: st.delivered.set(s, false),
    },
  }

  // A move stops the space's agent before its package leaves. Once the
  // destination has the space, the agent there is no longer the source's.
  def mayStopForMove(src: str, s: str): bool = and {
    isMoving(at(src, s)),
    not(st.delivered.get(s)),
    not(isDown(agentOf(s))),
  }

  action moveStopsAgent(src: str, s: str): bool = all {
    mayStopForMove(src, s),
    val a = agentOf(s)
    st' = { ...st,
      agent: setAgent(s, if (runs(a) or isAsleep(a)) Stopped(MovedAway) else NoAgent),
    },
  }

  // The destination imports the package as a restore, and resumes the
  // space's saved agent, whatever stopped it.
  def mayImport(s: str, src: str, dst: str): bool = and {
    at(src, s) == Moving(dst),
    not(st.delivered.get(s)),
    isDown(agentOf(s)),
    canOpen(at(dst, s)),
  }

  action importArrives(s: str, src: str, dst: str): bool = all {
    mayImport(s, src, dst),
    st' = { ...st,
      presence: setPresence(dst, s, Restoring),
      agent: setAgent(s, if (isStopped(agentOf(s))) Queued else agentOf(s)),
      delivered: st.delivered.set(s, true),
    },
  }

  // Once the package has arrived, the space ends where it was, whatever
  // became of it there since.
  action sourceEnds(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    st.delivered.get(s),
    st' = { ...st, presence: setPresence(src, s, Removed) },
  }

  // A move of which nothing left reopens the space where it was, and queues
  // the restore of the agent it stopped.
  action moveAborts(s: str, src: str): bool = all {
    isMoving(at(src, s)),
    not(st.delivered.get(s)),
    st' = { ...st,
      presence: setPresence(src, s, Ready),
      agent: if (agentOf(s) == Stopped(MovedAway)) setAgent(s, Queued) else st.agent,
    },
  }

  // ---- Agent

  // The queue admits a launch or restore once the space is ready.
  action admit(s: str): bool = all {
    agentOf(s) == Queued,
    MACHINES.exists(m => at(m, s) == Ready),
    st' = { ...st, agent: setAgent(s, Starting) },
  }

  action registers(s: str): bool = all {
    agentOf(s) == Starting,
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  action startFails(s: str): bool = all {
    agentOf(s) == Starting,
    st' = { ...st, agent: setAgent(s, LaunchFailed) },
  }

  action turnStarts(s: str): bool = all {
    agentOf(s) == Idle,
    st' = { ...st, agent: setAgent(s, Working) },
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

  // Shoal stops an idle agent between turns. A blocked space's agent sleeps
  // until its blockers clear.
  action sleepsBetweenTurns(s: str, reason: SleepReason): bool = all {
    agentOf(s) == Idle,
    reason == SleptIdle or reason == MakingRoom
      or (reason == SleptBlocked and st.work.get(s) == Blocked),
    st' = { ...st, agent: setAgent(s, Asleep(reason)) },
  }

  // Protection and signals from outside end an agent mid-turn too.
  action stopsFromOutside(s: str, reason: SleepReason): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    reason == Protection or reason == OutsideSignal,
    st' = { ...st, agent: setAgent(s, Asleep(reason)) },
  }

  // What wakes an asleep agent arrives: an update, a message, recovered load,
  // or for a blocked one the last blocker clearing.
  // A done space's agent needs a resume that names the space, except after
  // an idle sleep, which Shoal rather than the agent chose.
  def mayWake(s: str): bool = and {
    match agentOf(s) {
      | Asleep(r) => and {
          r != SleptBlocked or st.work.get(s) != Blocked,
          r == SleptIdle or not(isDone(st.work.get(s))),
        }
      | _ => false
    },
    isOpenAnywhere(s),
  }

  action wakes(s: str): bool = all {
    mayWake(s),
    st' = { ...st, agent: setAgent(s, Queued) },
  }

  // `shoal stop` stops the spaces below first, and cancels a queued launch.
  action userStops(s: str): bool = all {
    runs(agentOf(s)) or isAsleep(agentOf(s)) or pending(agentOf(s)),
    below(s).forall(c => isDown(agentOf(c)) or agentOf(c) == LaunchFailed),
    st' = { ...st,
      agent: setAgent(s, if (pending(agentOf(s))) NoAgent else Stopped(UserStop)),
    },
  }

  action exits(s: str, cause: StopCause): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    cause == OwnExit or cause == CrashSignal,
    st' = { ...st, agent: setAgent(s, Stopped(cause)) },
  }

  // `shoal resume` names the space, so it says the work is not finished.
  action userResumes(s: str): bool = all {
    isStopped(agentOf(s)) or isAsleep(agentOf(s)) or agentOf(s) == LaunchFailed,
    isOpenAnywhere(s),
    val withdrawn = if (isDone(st.work.get(s))) withdrawCompletion(s) else st
    st' = { ...withdrawn, agent: setAgent(s, Queued) },
  }

  action restartBegins(s: str): bool = all {
    Set(Working, Waiting, Idle).contains(agentOf(s)),
    st' = { ...st, agent: setAgent(s, Restarting) },
  }

  action restartEnds(s: str): bool = all {
    agentOf(s) == Restarting,
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  // A daemon restart loses track of running agents, sends starting ones
  // back to the queue and recovers interrupted operations.
  action daemonRestarts(m: str): bool = all {
    SPACES.exists(s => isLive(at(m, s))),
    val here = SPACES.filter(s => isHere(at(m, s)))
    st' = { ...st,
      presence: st.presence.setBy(m, p => p.keys().mapBy(s =>
        if (p.get(s) == Busy) Ready else p.get(s))),
      agent: st.agent.keys().mapBy(s =>
        if (not(here.contains(s))) agentOf(s)
        else if (runs(agentOf(s))) Unknown
        else if (agentOf(s) == Starting) Queued
        else agentOf(s)),
    },
  }

  action wrapperReattaches(s: str): bool = all {
    agentOf(s) == Unknown,
    st' = { ...st, agent: setAgent(s, Idle) },
  }

  // The agent's processes ended with an earlier boot; it comes back as after
  // a shutdown.
  action earlierBoot(s: str): bool = all {
    agentOf(s) == Unknown,
    st' = { ...st, agent: setAgent(s, Asleep(Shutdown)) },
  }

  // ---- Work

  action blockerAdded(s: str): bool = all {
    isOpenAnywhere(s),
    st.work.get(s) == Open,
    st' = { ...st, work: setWork(s, Blocked) },
  }

  action blockersClear(s: str): bool = all {
    st.work.get(s) == Blocked,
    st' = { ...st, work: setWork(s, Open) },
  }

  // `shoal done` removes the blockers, cancels the restore that waited for
  // them and closes the threads that wait. Another `done` may change the
  // cleanup it requests; one that changes nothing fails.
  action done(s: str, cleanup: bool): bool = all {
    isOpenAnywhere(s),
    st.work.get(s) != Done(cleanup),
    val closes = st.waitingThread.get(s)
    st' = { ...st,
      work: setWork(s, Done(cleanup)),
      agent: if (agentOf(s) == Asleep(SleptBlocked)) setAgent(s, Stopped(WorkDone)) else st.agent,
      waitingThread: st.waitingThread.set(s, false),
      closedByDone: st.closedByDone.set(s, st.closedByDone.get(s) or closes),
    },
  }

  // Withdrawing a completion reopens the threads it closed.
  def withdrawCompletion(s: str): State = { ...st,
    work: setWork(s, Open),
    waitingThread: st.waitingThread.set(s, st.waitingThread.get(s) or st.closedByDone.get(s)),
    closedByDone: st.closedByDone.set(s, false),
  }

  // Like `done`, its undo acts only on a space that takes commands, so it
  // reopens no thread on a space being removed.
  action undoDone(s: str): bool = all {
    isOpenAnywhere(s),
    isDone(st.work.get(s)),
    st' = withdrawCompletion(s),
  }

  // ---- Claims that keep a space

  action hold(s: str): bool = all {
    isOpenAnywhere(s),
    not(st.held.get(s)),
    st' = { ...st, held: st.held.set(s, true) },
  }

  // Release is open in every state, so a hold never traps a space.
  action release(s: str): bool = all {
    st.held.get(s),
    st' = { ...st, held: st.held.set(s, false) },
  }

  action threadOpens(s: str): bool = all {
    isOpenAnywhere(s),
    not(st.waitingThread.get(s)),
    st' = { ...st, waitingThread: st.waitingThread.set(s, true) },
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
    nondet withAgent = Set(true, false).oneOf()
    nondet reason = Set(SleptIdle, SleptBlocked, Protection, MakingRoom, OutsideSignal).oneOf()
    nondet cause = Set(OwnExit, CrashSignal).oneOf()
    any {
      create(m, s, withAgent),
      setupEnds(m, s),
      setupFails(m, s),
      retrySetup(m, s),
      reserve(m, s),
      operationEnds(m, s),
      remove(m, s),
      cleanupDue(m, s),
      cascade(m, s),
      removalStopsAgent(m, s),
      removalEnds(m, s),
      removalFails(m, s),
      restore(m, s),
      restoreEnds(m, s),
      moveStarts(s, m, d),
      moveStopsAgent(m, s),
      importArrives(s, m, d),
      sourceEnds(s, m),
      moveAborts(s, m),
      admit(s),
      registers(s),
      startFails(s),
      turnStarts(s),
      turnEnds(s),
      asksUser(s),
      userAnswers(s),
      sleepsBetweenTurns(s, reason),
      stopsFromOutside(s, reason),
      wakes(s),
      userStops(s),
      exits(s, cause),
      userResumes(s),
      restartBegins(s),
      restartEnds(s),
      daemonRestarts(m),
      wrapperReattaches(s),
      earlierBoot(s),
      blockerAdded(s),
      blockersClear(s),
      done(s, withAgent),
      undoDone(s),
      hold(s),
      release(s),
      threadOpens(s),
      threadAnswered(s),
    }
  }

  // ---- Rules that hold in every state

  // A space is where it is on at most one machine. A move leaves it behind
  // as `Moving` until the source ends it.
  val oneMachine = SPACES.forall(s =>
    MACHINES.filter(m => isHere(at(m, s))).size() <= 1)

  // An agent runs only where its space is open or being removed, or, before
  // a move stops it, on the machine it moves away from.
  val agentRunsWhereItsSpaceIs = SPACES.forall(s => runs(agentOf(s)) implies {
    val here = MACHINES.filter(m => Set(Ready, Busy, Removing).contains(at(m, s)))
    val leaving = MACHINES.filter(m => isMoving(at(m, s)))
    here.size() == 1 or (here == Set() and leaving.size() == 1)
  })

  // An agent asleep for a block sleeps only while its work is open: `done`
  // cancels the restore the block left.
  val blockedSleepEndsWithTheWork = SPACES.forall(s =>
    agentOf(s) == Asleep(SleptBlocked) implies not(isDone(st.work.get(s))))

  // A removed space keeps no agent, queued, asleep or running, and no claim.
  val goneSpaceKeepsNothing = SPACES.forall(s =>
    gone(s) implies and {
      isDown(agentOf(s)),
      not(st.held.get(s)),
      not(st.waitingThread.get(s)),
    })

  // A child never outlives its parent.
  val childNeverOutlivesParent = PARENT.keys().forall(c =>
    gone(PARENT.get(c)) implies gone(c))

  // An unattended removal takes nothing that someone keeps.
  val unattendedRemovalRespectsClaims = SPACES.forall(s =>
    st.removal.get(s) == Unattended implies
      not(st.held.get(s)) and not(st.waitingThread.get(s)))

  // A chat has no worktree, so it has no setup and no worktree operation.
  val chatHasNoWorktreeStates = CHATS.forall(s => MACHINES.forall(m =>
    not(Set(Preparing, SetupFailed, Busy).contains(at(m, s)))))

  val invariants = and {
    oneMachine,
    agentRunsWhereItsSpaceIs,
    goneSpaceKeepsNothing,
    childNeverOutlivesParent,
    unattendedRemovalRespectsClaims,
    chatHasNoWorktreeStates,
    blockedSleepEndsWithTheWork,
  }

  // ---- Scenarios

  // A user's resume of a done space reopens its work.
  run resumeReopensDoneWorkTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(done("solo", false))
      .then(exits("solo", OwnExit))
      .then(userResumes("solo"))
      .expect(st.work.get("solo") == Open and agentOf("solo") == Queued)

  // Completion cleanup leaves a parent whose child someone holds.
  run heldChildKeepsDoneParentTest =
    init
      .then(create("m1", "lead", false))
      .then(create("m1", "work", false))
      .then(setupEnds("m1", "work"))
      .then(hold("work"))
      .then(done("lead", true))
      .then(cleanupDue("m1", "lead").fail())

  // A hold placed while the parent's unattended removal runs keeps the
  // child, and the parent's removal fails instead of ending.
  run holdDuringCleanupRetainsParentTest =
    init
      .then(create("m1", "lead", false))
      .then(create("m1", "work", false))
      .then(setupEnds("m1", "work"))
      .then(done("lead", true))
      .then(cleanupDue("m1", "lead"))
      .then(hold("work"))
      .expect(not(mayCascade("m1", "work")) and not(mayEndRemoval("m1", "lead")))
      .then(removalFails("m1", "lead"))
      .expect(at("m1", "lead") == Ready and at("m1", "work") == Ready)

  // A manual removal takes a held child.
  run manualRemovalTakesHeldChildTest =
    init
      .then(create("m1", "lead", false))
      .then(create("m1", "work", false))
      .then(setupEnds("m1", "work"))
      .then(hold("work"))
      .then(remove("m1", "lead"))
      .then(cascade("m1", "work"))
      .then(removalEnds("m1", "work"))
      .then(removalEnds("m1", "lead"))
      .expect(gone("lead") and gone("work") and not(st.held.get("work")))

  // A move ends the space on its source once the destination has it, and
  // resumes its agent there.
  run moveEndsTheSourceTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .expect(not(mayImport("solo", "m1", "m2")))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2"))
      .then(sourceEnds("solo", "m1"))
      .then(restoreEnds("m2", "solo"))
      .then(admit("solo"))
      .expect(at("m1", "solo") == Removed and at("m2", "solo") == Ready
        and agentOf("solo") == Starting)

  // The destination may resume the agent before the source ends the space.
  run agentResumesBeforeTheSourceEndsTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(importArrives("solo", "m1", "m2"))
      .then(restoreEnds("m2", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .expect(isMoving(at("m1", "solo")) and agentOf("solo") == Idle and invariants
        and not(mayStopForMove("m1", "solo")))

  // A move whose import took nothing restores the agent where it was.
  run abortedMoveRestoresTheAgentTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(moveStopsAgent("m1", "solo"))
      .then(moveAborts("solo", "m1"))
      .expect(at("m1", "solo") == Ready and agentOf("solo") == Queued)

  // Completing a blocked space cancels its agent's restore, so clearing the
  // blockers cannot wake it.
  run doneCancelsTheBlockedRestoreTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(blockerAdded("solo"))
      .then(sleepsBetweenTurns("solo", SleptBlocked))
      .then(done("solo", false))
      .expect(agentOf("solo") == Stopped(WorkDone) and invariants)

  // Completion cleanup stops a running agent instead of waiting for it.
  run cleanupStopsARunningAgentTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(done("solo", true))
      .then(cleanupDue("m1", "solo"))
      .then(removalStopsAgent("m1", "solo"))
      .then(removalEnds("m1", "solo"))
      .expect(gone("solo") and agentOf("solo") == Stopped(SpaceRemoved))

  // The import resumes an agent the user stopped before the move.
  run importResumesAStoppedAgentTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(userStops("solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2"))
      .expect(agentOf("solo") == Queued)

  // A delivered move ends the source even after the destination removed the
  // space, and cannot reopen the source.
  run deliveredMoveEndsTheSourceTest =
    init
      .then(create("m1", "solo", false))
      .then(setupEnds("m1", "solo"))
      .then(moveStarts("solo", "m1", "m2"))
      .then(importArrives("solo", "m1", "m2"))
      .then(restoreEnds("m2", "solo"))
      .then(remove("m2", "solo"))
      .then(removalEnds("m2", "solo"))
      .then(sourceEnds("solo", "m1"))
      .expect(gone("solo"))

  // Completing the work keeps a protection stop's restore from waking the
  // agent; an idle sleep's still wakes it.
  run doneHoldsBackAProtectionRestoreTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(stopsFromOutside("solo", Protection))
      .then(done("solo", false))
      .expect(not(mayWake("solo")))

  run doneLetsAnIdleSleepWakeTest =
    init
      .then(create("m1", "solo", true))
      .then(setupEnds("m1", "solo"))
      .then(admit("solo"))
      .then(registers("solo"))
      .then(sleepsBetweenTurns("solo", SleptIdle))
      .then(done("solo", false))
      .then(wakes("solo"))
      .expect(agentOf("solo") == Queued)

  // Completion closes a waiting thread, so cleanup may go ahead, and
  // withdrawing the completion reopens it.
  run doneClosesWaitingThreadsTest =
    init
      .then(create("m1", "solo", false))
      .then(setupEnds("m1", "solo"))
      .then(threadOpens("solo"))
      .then(done("solo", true))
      .expect(not(st.waitingThread.get("solo")) and not(ownKept("solo")))
      .then(undoDone("solo"))
      .expect(st.waitingThread.get("solo"))

  // Another completion may request cleanup the first did not.
  run doneChangesItsCleanupTest =
    init
      .then(create("m1", "solo", false))
      .then(setupEnds("m1", "solo"))
      .then(done("solo", false))
      .then(done("solo", true))
      .expect(st.work.get("solo") == Done(true))
}
