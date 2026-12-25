// The actions model `queue/{dispatch,store,actions,failures,expiry,entries}.rs`
// in `crates/shoal-agents/src`, and the worker's `queued_starts` in
// `crates/shoal-workers/src`.
module queue {
  pure val SPACES = Set("a", "b", "c")
  // Models `machine.max_heavy_agents`.
  pure val LIMIT = 1

  // Models `QueueState`.
  type Launch = Absent | Queued | Starting | Failed | Taken | Cancelled

  type Agent = NoAgent | Runs | Stopped

  type Stage = Spawned | Opening | Placed | Refused | Ended

  // Models `Hold`.
  type Worker = {
    space: str, id: int, attempt: int, stage: Stage, holding: bool, refused: bool
  }

  var launch: str -> Launch
  var ids: str -> int
  var blocked: str -> bool
  var forced: str -> bool
  var attempts: str -> int
  var unspawned: Set[str]
  var workers: Set[Worker]
  var agent: str -> Agent
  var takeovers: str -> int
  var stopped: str -> bool
  // Models `holds_admission`.
  var suspended: bool
  var startedBlocked: bool
  var actedOnAnotherStart: bool

  pure def present(state: Launch): bool = state == Queued or state == Starting

  def held(s: str): bool = workers.exists(w => w.space == s and w.id == ids.get(s) and w.holding)

  def found(w: Worker): bool = w.id == ids.get(w.space) and present(launch.get(w.space))

  def starts(w: Worker): bool = w.id == ids.get(w.space) and launch.get(w.space) == Starting

  def stale(w: Worker): bool = w.attempt != attempts.get(w.space)

  def slots: int =
    SPACES.filter(s => launch.get(s) == Starting or agent.get(s) == Runs).size()

  def forcedSlots: int =
    SPACES.filter(s => forced.get(s) and (launch.get(s) == Starting or agent.get(s) == Runs)).size()

  def gateFree: bool = unspawned == Set()

  def worker(s: str, attempt: int): Worker =
    workers.filter(w => w.space == s and w.attempt == attempt).getOnlyElement()

  action init = all {
    launch' = SPACES.mapBy(_ => Absent),
    ids' = SPACES.mapBy(_ => 0),
    blocked' = SPACES.mapBy(_ => false),
    forced' = SPACES.mapBy(_ => false),
    attempts' = SPACES.mapBy(_ => 0),
    unspawned' = Set(),
    workers' = Set(),
    agent' = SPACES.mapBy(_ => NoAgent),
    takeovers' = SPACES.mapBy(_ => 0),
    stopped' = SPACES.mapBy(_ => false),
    suspended' = false,
    startedBlocked' = false,
    actedOnAnotherStart' = false,
  }

  action keepEntries = all {
    launch' = launch, ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned,
  }

  action keepAgents = all {
    agent' = agent, takeovers' = takeovers, stopped' = stopped,
  }

  action keepHistory = all {
    suspended' = suspended, startedBlocked' = startedBlocked,
    actedOnAnotherStart' = actedOnAnotherStart,
  }

  // Models `insert_launch`.
  action queueAt(s: str, waits: bool): bool = all {
    launch.get(s) == Absent,
    launch' = launch.set(s, Queued),
    blocked' = blocked.set(s, waits),
    stopped' = stopped.set(s, false),
    ids' = ids, forced' = forced, attempts' = attempts, unspawned' = unspawned,
    workers' = workers, agent' = agent, takeovers' = takeovers, keepHistory,
  }

  action queue = {
    nondet s = SPACES.oneOf()
    nondet waits = Bool.oneOf()
    queueAt(s, waits)
  }

  action blockerMovesAt(s: str): bool = all {
    launch.get(s) == Queued,
    blocked' = blocked.set(s, not(blocked.get(s))),
    launch' = launch, ids' = ids, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, workers' = workers, keepAgents, keepHistory,
  }

  action editBlockersAt(s: str, remains: bool): bool = all {
    gateFree,
    launch.get(s) == Queued,
    blocked' = blocked.set(s, remains),
    launch' = launch, ids' = ids, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, workers' = workers, keepAgents, keepHistory,
  }

  action editBlockers = {
    nondet s = SPACES.oneOf()
    nondet remains = Bool.oneOf()
    editBlockersAt(s, remains)
  }

  action blockerMoves = {
    nondet s = SPACES.oneOf()
    blockerMovesAt(s)
  }

  // Models `mark_entry_starting`.
  action markStarting(s: str, now: bool): bool = all {
    launch' = launch.set(s, Starting),
    forced' = forced.set(s, now),
    attempts' = attempts.set(s, attempts.get(s) + 1),
    unspawned' = unspawned.union(Set(s)),
    startedBlocked' = (startedBlocked or blocked.get(s)),
    ids' = ids, blocked' = blocked, workers' = workers, keepAgents,
    suspended' = suspended, actedOnAnotherStart' = actedOnAnotherStart,
  }

  // Models `admit_waiting`.
  action admitAt(s: str): bool = all {
    gateFree,
    not(suspended),
    launch.get(s) == Queued,
    not(blocked.get(s)),
    not(held(s)),
    slots < LIMIT,
    markStarting(s, false),
  }

  action admit = {
    nondet s = SPACES.oneOf()
    admitAt(s)
  }

  // Models `start_waiting`.
  action startNowAt(s: str): bool = all {
    gateFree,
    launch.get(s) == Queued,
    not(blocked.get(s)),
    markStarting(s, true),
  }

  action startNow = {
    nondet s = SPACES.oneOf()
    startNowAt(s)
  }

  // Models `start_launches`.
  action spawnAt(s: str): bool = all {
    unspawned.contains(s),
    unspawned' = unspawned.exclude(Set(s)),
    workers' = workers.union(Set({
      space: s, id: ids.get(s), attempt: attempts.get(s), stage: Spawned, holding: false,
      refused: false,
    })),
    launch' = launch, ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    keepAgents, keepHistory,
  }

  action spawn = {
    nondet s = unspawned.oneOf()
    spawnAt(s)
  }

  action updateWorker(w: Worker, after: Worker): bool =
    workers' = workers.exclude(Set(w)).union(Set(after))

  // Models `hold_queue_entry`.
  action holdAt(w: Worker): bool = all {
    w.stage == Spawned or (w.stage == Opening and not(w.holding) and not(w.refused)),
    updateWorker(w, { ...w, stage: Opening, holding: found(w), refused: not(found(w)) }),
    keepEntries, keepAgents, keepHistory,
  }

  action hold = {
    nondet w = workers.oneOf()
    holdAt(w)
  }

  // Models `release_queue_hold`.
  action placeRunsAt(w: Worker): bool = all {
    w.stage == Opening,
    updateWorker(w, { ...w, stage: Placed, holding: false }),
    keepEntries, keepAgents, keepHistory,
  }

  action placeRuns = {
    nondet w = workers.oneOf()
    placeRunsAt(w)
  }

  // Models `reserve_queue_entry`, `track_registered_agent`.
  action registerAt(w: Worker): bool = all {
    gateFree,
    w.stage == Placed,
    not(suspended),
    starts(w),
    launch' = launch.set(w.space, Taken),
    agent' = agent.set(w.space, Runs),
    takeovers' = takeovers.set(w.space, takeovers.get(w.space) + 1),
    actedOnAnotherStart' = (actedOnAnotherStart or stale(w)),
    updateWorker(w, { ...w, stage: Ended }),
    ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, stopped' = stopped, suspended' = suspended,
    startedBlocked' = startedBlocked,
  }

  action register = {
    nondet w = workers.oneOf()
    registerAt(w)
  }

  // Models `requeue_start`.
  action registerWhileSuspendedAt(w: Worker): bool = all {
    gateFree,
    w.stage == Placed,
    suspended,
    starts(w),
    launch' = launch.set(w.space, Queued),
    ids' = ids.set(w.space, ids.get(w.space) + 1),
    updateWorker(w, { ...w, stage: Refused }),
    blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, keepAgents, keepHistory,
  }

  action registerWhileSuspended = {
    nondet w = workers.oneOf()
    registerWhileSuspendedAt(w)
  }

  // Models `queued_starts::fail`, `fail_queue_entry`, `end_start`.
  action workerFailsAt(w: Worker): bool = all {
    w.stage != Ended,
    launch' = if (starts(w)) launch.set(w.space, Failed) else launch,
    actedOnAnotherStart' = (actedOnAnotherStart or (starts(w) and stale(w))),
    updateWorker(w, { ...w, stage: Ended, holding: false }),
    ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, keepAgents, suspended' = suspended,
    startedBlocked' = startedBlocked,
  }

  action workerFails = {
    nondet w = workers.oneOf()
    workerFailsAt(w)
  }

  // Models `expire_starts`.
  action expireAt(s: str): bool = all {
    gateFree,
    launch.get(s) == Starting,
    not(held(s)),
    launch' = launch.set(s, Failed),
    ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, workers' = workers, keepAgents, keepHistory,
  }

  action expire = {
    nondet s = SPACES.oneOf()
    expireAt(s)
  }

  // Models `retry_failed_launch`.
  action retryAt(s: str): bool = all {
    gateFree,
    launch.get(s) == Failed,
    launch' = launch.set(s, Queued),
    ids' = ids.set(s, ids.get(s) + 1),
    forced' = forced.set(s, false),
    stopped' = stopped.set(s, false),
    blocked' = blocked, attempts' = attempts, unspawned' = unspawned,
    workers' = workers, agent' = agent, takeovers' = takeovers, keepHistory,
  }

  action retry = {
    nondet s = SPACES.oneOf()
    retryAt(s)
  }

  // Models `queue_remove`, `delete_waiting`.
  action cancelAt(s: str): bool = all {
    gateFree,
    launch.get(s) == Queued,
    launch' = launch.set(s, Cancelled),
    ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, workers' = workers, keepAgents, keepHistory,
  }

  action cancel = {
    nondet s = SPACES.oneOf()
    cancelAt(s)
  }

  // Models `stop_space_manually`, `cancel_launches_in`.
  action stopAt(s: str): bool = all {
    gateFree,
    launch' = if (present(launch.get(s))) launch.set(s, Cancelled) else launch,
    agent' = if (agent.get(s) == Runs) agent.set(s, Stopped) else agent,
    stopped' = stopped.set(s, true),
    ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    unspawned' = unspawned, workers' = workers, takeovers' = takeovers, keepHistory,
  }

  action stop = {
    nondet s = SPACES.oneOf()
    stopAt(s)
  }

  action agentExitsAt(s: str): bool = all {
    agent.get(s) == Runs,
    agent' = agent.set(s, NoAgent),
    takeovers' = takeovers, stopped' = stopped,
    keepEntries, workers' = workers, keepHistory,
  }

  action agentExits = {
    nondet s = SPACES.oneOf()
    agentExitsAt(s)
  }

  action suspend = all {
    gateFree,
    suspended' = not(suspended),
    keepEntries, workers' = workers, keepAgents,
    startedBlocked' = startedBlocked, actedOnAnotherStart' = actedOnAnotherStart,
  }

  // Models `refresh_starting_entries`.
  action daemonRestarts = all {
    unspawned' = Set(),
    workers' = workers.map(w => { ...w, holding: false }),
    suspended' = false,
    launch' = launch, ids' = ids, blocked' = blocked, forced' = forced, attempts' = attempts,
    keepAgents, startedBlocked' = startedBlocked, actedOnAnotherStart' = actedOnAnotherStart,
  }

  action step = any {
    queue,
    blockerMoves,
    editBlockers,
    admit,
    startNow,
    spawn,
    hold,
    placeRuns,
    register,
    registerWhileSuspended,
    workerFails,
    expire,
    retry,
    cancel,
    stop,
    agentExits,
    suspend,
    daemonRestarts,
  }

  val withinLimit = slots <= LIMIT + forcedSlots

  val oneAgentPerLaunch = SPACES.forall(s => takeovers.get(s) <= 1)

  val cancelledNeverStarts =
    SPACES.forall(s => launch.get(s) == Cancelled implies takeovers.get(s) == 0)

  val stoppedStaysStopped = SPACES.forall(s => stopped.get(s) implies agent.get(s) != Runs)

  val neverStartsBlocked = not(startedBlocked)

  val workersActOnTheirOwnStart = not(actedOnAnotherStart)

  val invariants = and {
    withinLimit,
    oneAgentPerLaunch,
    cancelledNeverStarts,
    stoppedStaysStopped,
    neverStartsBlocked,
    workersActOnTheirOwnStart,
  }

  run aRestartWhileALaunchStartsLeavesItToItsWorkerTest =
    init
      .then(queueAt("a", false))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(holdAt(worker("a", 1)))
      .then(daemonRestarts)
      .then(holdAt(worker("a", 1)))
      .then(all { assert(held("a")), placeRunsAt(worker("a", 1)) })
      .then(registerAt(worker("a", 1)))
      .expect(launch.get("a") == Taken and agent.get("a") == Runs and invariants)

  run aRestartBeforeTheSpawnExpiresTheStartTest =
    init
      .then(queueAt("a", false))
      .then(admitAt("a"))
      .then(daemonRestarts)
      .then(all { assert(workers == Set()), expireAt("a") })
      .then(retryAt("a"))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(holdAt(worker("a", 2)))
      .then(placeRunsAt(worker("a", 2)))
      .then(registerAt(worker("a", 2)))
      .expect(takeovers.get("a") == 1 and invariants)

  run replacementKeepsTheLaunchWaitingTest =
    init
      .then(queueAt("a", true))
      .then(editBlockersAt("a", true))
      .expect(blocked.get("a") and launch.get("a") == Queued)
      .then(editBlockersAt("a", false))
      .then(admitAt("a"))

  run aFullMachineAdmitsOnlyThroughNowTest =
    init
      .then(queueAt("a", false))
      .then(queueAt("b", false))
      .then(queueAt("c", false))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(all { assert(slots == LIMIT), startNowAt("b") })
      .then(spawnAt("b"))
      .then(all { assert(slots == 2), expireAt("a") })
      .expect(slots == LIMIT and launch.get("c") == Queued and invariants)

  run aStopWhileALaunchStartsCancelsItTest =
    init
      .then(queueAt("a", false))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(holdAt(worker("a", 1)))
      .then(stopAt("a"))
      .then(placeRunsAt(worker("a", 1)))
      .then(all { assert(not(starts(worker("a", 1)))), workerFailsAt(worker("a", 1)) })
      .expect(launch.get("a") == Cancelled and agent.get("a") == NoAgent and invariants)

  run aLateFailureLeavesTheRestoredStartTest =
    init
      .then(queueAt("a", false))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(holdAt(worker("a", 1)))
      .then(placeRunsAt(worker("a", 1)))
      .then(expireAt("a"))
      .then(retryAt("a"))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(workerFailsAt(worker("a", 1)))
      .expect(launch.get("a") == Starting and invariants)

  run aRefusedWrapperLeavesTheNextStartTest =
    init
      .then(queueAt("a", false))
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(holdAt(worker("a", 1)))
      .then(placeRunsAt(worker("a", 1)))
      .then(suspend)
      .then(registerWhileSuspendedAt(worker("a", 1)))
      .then(daemonRestarts)
      .then(admitAt("a"))
      .then(spawnAt("a"))
      .then(workerFailsAt(worker("a", 1)))
      .expect(launch.get("a") == Starting and invariants)
}
