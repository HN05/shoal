// The agent queue's launches across daemon restarts, as
// docs/design/queue.md describes them. Each action names the code it models
// in `crates/shoal-agents/src/queue`: admission in `dispatch.rs`, the
// entry's moves in `store.rs`, `actions.rs` and `failures.rs`, the starting
// entries' expiry in `expiry.rs` and the agent's registration in
// `entries.rs`, which `execution_connection/registration.rs` calls. The
// start worker of `crates/shoal-workers/src/queued_starts` runs in a process
// of its own and outlives the daemon. Every agent is heavy, and the order
// among the entries admission may start, which `shoal-schedule` decides, is
// left open.
module queue {
  // The spaces, each with one launch.
  pure val SPACES = Set("a", "b", "c")
  // `machine.max_heavy_agents`.
  pure val LIMIT = 1

  // Where a space's launch stands: not queued yet, its entry waiting or
  // starting (`QueueState`), its space's failed launch, gone with the agent
  // that took it over, or cancelled.
  type Launch = Absent | Queued | Starting | Failed | Taken | Cancelled

  // The space's agent: none yet, running or stopped by `shoal stop`.
  type Agent = NoAgent | Runs | Stopped

  // What a start worker does: started by the daemon, opening the agent's
  // place, which runs its wrapper, refused by the daemon and yet to report
  // it, or ended.
  type Stage = Spawned | Opening | Placed | Refused | Ended

  // One start worker, for the entry `id` of `space`'s launch and its start
  // `attempt`. `holding` says whether the daemon counts its hold (`Hold`),
  // and `refused` whether the daemon refused the hold, which ends it for
  // good.
  type Worker = {
    space: str, id: int, attempt: int, stage: Stage, holding: bool, refused: bool
  }

  var launch: str -> Launch
  // The entry ID the launch waits or starts under, as a number.
  var ids: str -> int
  // Whether something the launch waits for, such as another space, is not
  // done (`blockers.rs`).
  var blocked: str -> bool
  // Whether `--now` started the launch's latest start, regardless of the
  // limit.
  var forced: str -> bool
  // How many times the launch was marked starting.
  var attempts: str -> int
  // The launches marked starting whose worker the daemon has yet to spawn,
  // which the queue's gate covers.
  var unspawned: Set[str]
  var workers: Set[Worker]
  var agent: str -> Agent
  // How many agents took the launch over.
  var takeovers: str -> int
  // Whether `shoal stop` stopped the space since its launch was last
  // queued.
  var stopped: str -> bool
  // Whether the daemon holds admission back, as while it shuts down or the
  // machine sleeps (`holds_admission`).
  var suspended: bool
  // Whether a launch was marked starting while blocked.
  var startedBlocked: bool
  // Whether a worker ended or took over a start other than its own.
  var actedOnAnotherStart: bool

  pure def present(state: Launch): bool = state == Queued or state == Starting

  // Whether a worker holds `s`'s entry, which keeps a starting entry from
  // expiring and a waiting one out of admission.
  def held(s: str): bool = workers.exists(w => w.space == s and w.id == ids.get(s) and w.holding)

  // Whether the daemon finds `w`'s entry in the queue.
  def found(w: Worker): bool = w.id == ids.get(w.space) and present(launch.get(w.space))

  // Whether `w`'s entry starts.
  def starts(w: Worker): bool = w.id == ids.get(w.space) and launch.get(w.space) == Starting

  // Whether `w` belongs to a start other than its entry's latest.
  def stale(w: Worker): bool = w.attempt != attempts.get(w.space)

  // The heavy slots in use: starting entries and running agents.
  def slots: int =
    SPACES.filter(s => launch.get(s) == Starting or agent.get(s) == Runs).size()

  // The slots `--now` took.
  def forcedSlots: int =
    SPACES.filter(s => forced.get(s) and (launch.get(s) == Starting or agent.get(s) == Runs)).size()

  // Whether the queue's gate is free: a pass holds it until it spawned the
  // workers of the entries it marked starting.
  def gateFree: bool = unspawned == Set()

  // The worker of `s`'s start `attempt`.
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

  // Keep the variables an action leaves alone.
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

  // `insert_launch`: a start records its launch, held by what it waits
  // for or not.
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

  // The work the launch waits for is done, or a commit after `shoal done`
  // makes it wait again.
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

  // Mark the waiting entry of `s` starting (`mark_entry_starting`),
  // recording that its worker is yet to spawn.
  action markStarting(s: str, now: bool): bool = all {
    launch' = launch.set(s, Starting),
    forced' = forced.set(s, now),
    attempts' = attempts.set(s, attempts.get(s) + 1),
    unspawned' = unspawned.union(Set(s)),
    startedBlocked' = (startedBlocked or blocked.get(s)),
    ids' = ids, blocked' = blocked, workers' = workers, keepAgents,
    suspended' = suspended, actedOnAnotherStart' = actedOnAnotherStart,
  }

  // `admit_waiting`: a pass admits an unblocked waiting entry that nothing
  // holds while a slot is free, in whatever order the policy gives.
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

  // `start_waiting`: `shoal queue start` or `start --now` starts a waiting
  // entry regardless of the limit, and refuses one that is blocked.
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

  // `start_launches`: the daemon spawns the start worker after the pass
  // committed, for the entry's latest start.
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

  // Replace the worker `w` with `after`.
  action updateWorker(w: Worker, after: Worker): bool =
    workers' = workers.exclude(Set(w)).union(Set(after))

  // `hold_queue_entry`: the worker asks the daemon to hold its entry as it
  // starts opening the place, and again after the daemon restarted, which
  // refuses an entry no longer in the queue.
  action holdAt(w: Worker): bool = all {
    w.stage == Spawned or (w.stage == Opening and not(w.holding) and not(w.refused)),
    updateWorker(w, { ...w, stage: Opening, holding: found(w), refused: not(found(w)) }),
    keepEntries, keepAgents, keepHistory,
  }

  action hold = {
    nondet w = workers.oneOf()
    holdAt(w)
  }

  // The place runs the agent's wrapper, and the worker lets its hold go,
  // starting the entry's grace period (`release_queue_hold`).
  action placeRunsAt(w: Worker): bool = all {
    w.stage == Opening,
    updateWorker(w, { ...w, stage: Placed, holding: false }),
    keepEntries, keepAgents, keepHistory,
  }

  action placeRuns = {
    nondet w = workers.oneOf()
    placeRunsAt(w)
  }

  // `reserve_queue_entry` and `track_registered_agent`: the wrapper
  // registers the agent, which takes over the starting entry and its slot
  // in the transaction that records it. A refused transaction refuses the
  // wrapper, whose worker then fails (`workerFailsAt`).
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

  // `reserve_queue_entry` while admission is held back returns the launch
  // to its place under a new entry ID (`requeue_start`) and refuses the
  // wrapper, whose worker then reports its failure.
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

  // `queued_starts::fail` and `fail_queue_entry`: the worker fails at any
  // stage, such as when its place never runs or the daemon refuses its
  // wrapper, and reports it. `end_start` ends the entry while it starts.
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

  // `expire_starts`: a starting entry that nothing held for the grace
  // period becomes its space's failed launch.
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

  // `retry_failed_launch`: `shoal resume` queues the failed launch again as
  // it was, under a new entry ID.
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

  // `queue_remove`: `shoal queue cancel` removes a waiting entry
  // (`delete_waiting`).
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

  // `stop_space_manually`: `shoal stop` stops the space's agent and cancels
  // its launch, waiting or starting (`cancel_launches_in`).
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

  // The agent exits and frees its slot.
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

  // The daemon holds admission back, as for a shutdown or a sleep, or lets
  // it go again.
  action suspend = all {
    gateFree,
    suspended' = not(suspended),
    keepEntries, workers' = workers, keepAgents,
    startedBlocked' = startedBlocked, actedOnAnotherStart' = actedOnAnotherStart,
  }

  // The daemon stops and the next starts: its holds, its gate and the
  // spawns it had yet to make are gone, and `refresh_starting_entries`
  // restarts every starting entry's grace period. Workers run on and hold
  // their entries again.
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

  // Admission never fills more heavy slots than the limit; only `--now`
  // takes more.
  val withinLimit = slots <= LIMIT + forcedSlots

  // At most one agent takes each launch over.
  val oneAgentPerLaunch = SPACES.forall(s => takeovers.get(s) <= 1)

  // A cancelled launch never starts an agent.
  val cancelledNeverStarts =
    SPACES.forall(s => launch.get(s) == Cancelled implies takeovers.get(s) == 0)

  // No agent runs in a space `shoal stop` stopped until `shoal resume`
  // queues its launch again.
  val stoppedStaysStopped = SPACES.forall(s => stopped.get(s) implies agent.get(s) != Runs)

  // No launch starts while what it waits for is not done.
  val neverStartsBlocked = not(startedBlocked)

  // A worker ends or takes over only the start it was spawned for.
  val workersActOnTheirOwnStart = not(actedOnAnotherStart)

  val invariants = and {
    withinLimit,
    oneAgentPerLaunch,
    cancelledNeverStarts,
    stoppedStaysStopped,
    neverStartsBlocked,
    workersActOnTheirOwnStart,
  }

  // A daemon restart while a launch starts: the next daemon restarts its
  // grace period, the worker holds the entry again, and its agent takes the
  // entry over.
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

  // A daemon restart after a pass marked a launch starting but before it
  // spawned the worker: the start expires, and `shoal resume` starts it.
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

  // `shoal stop` while the launch's worker opens its place cancels the
  // launch, and the agent's registration finds its start cancelled.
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

  // The worker of an expired start reports its failure after `shoal
  // resume` started the launch again, which waits under a new entry ID and
  // goes on starting.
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

  // A wrapper refused while admission was held back reports its failure to
  // the next daemon after it started the launch again, which waits under a
  // new entry ID and goes on starting.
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
