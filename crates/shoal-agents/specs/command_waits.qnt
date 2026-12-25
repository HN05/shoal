// The actions model `command_waits.rs` and `queue/{givers,target,dispatch}.rs`
// in `crates/shoal-agents/src`, and `dependencies.rs` in
// `crates/shoal-schedule/src`.
module command_waits {
  type Holder = HolderRuns | HolderPaused | HolderDone
  type Waiter = WaiterRuns | WaiterPaused | WaiterDone
  type Lock = ByHolder | ByWaiter | Free

  var holder: Holder
  var waiter: Waiter
  var lock: Lock
  var seen: bool
  var yielded: bool
  var room: int

  val blocked = (waiter == WaiterRuns or waiter == WaiterPaused) and lock == ByHolder

  val finished = holder == HolderDone and waiter == WaiterDone

  action start(held: Holder): bool = all {
    holder' = held,
    waiter' = WaiterRuns,
    lock' = ByHolder,
    seen' = false,
    yielded' = false,
    room' = 0,
  }

  // Models the state #5534 reported.
  action startFrozen = start(HolderPaused)

  action startContending = start(HolderRuns)

  action init = any { startFrozen, startContending }

  // Models `look_for_command_waits`, `Graph::look`.
  action look = all {
    seen != blocked,
    seen' = blocked,
    holder' = holder, waiter' = waiter, lock' = lock, yielded' = yielded, room' = room,
  }

  action restart = all {
    seen,
    seen' = false,
    holder' = holder, waiter' = waiter, lock' = lock, yielded' = yielded, room' = room,
  }

  val mayYield = seen and holder == HolderPaused and waiter == WaiterRuns and room < 1
  action yieldWaiter = all {
    mayYield,
    waiter' = WaiterPaused,
    yielded' = true,
    room' = room + 1,
    holder' = holder, lock' = lock, seen' = seen,
  }

  val mayResumeHolder = holder == HolderPaused and room >= 1
  action resumeHolder = all {
    mayResumeHolder,
    holder' = HolderRuns,
    room' = room - 1,
    waiter' = waiter, lock' = lock, seen' = seen, yielded' = yielded,
  }

  val mayRelease = holder == HolderRuns and lock == ByHolder
  action release = all {
    mayRelease,
    holder' = HolderDone,
    lock' = Free,
    room' = room + 1,
    waiter' = waiter, seen' = seen, yielded' = yielded,
  }

  val mayResumeWaiter = waiter == WaiterPaused and room >= 1
  action resumeWaiter = all {
    mayResumeWaiter,
    waiter' = WaiterRuns,
    yielded' = false,
    room' = room - 1,
    holder' = holder, lock' = lock, seen' = seen,
  }

  val mayTake = waiter == WaiterRuns and lock == Free
  action take = all {
    mayTake,
    lock' = ByWaiter,
    holder' = holder, waiter' = waiter, seen' = seen, yielded' = yielded, room' = room,
  }

  val mayEnd = waiter == WaiterRuns and lock == ByWaiter
  action end = all {
    mayEnd,
    waiter' = WaiterDone,
    lock' = Free,
    room' = room + 1,
    holder' = holder, seen' = seen, yielded' = yielded,
  }

  // Models `cancel_waiting`.
  action cancelWaiter = all {
    waiter == WaiterPaused,
    waiter' = WaiterDone,
    yielded' = false,
    holder' = holder, lock' = lock, seen' = seen, room' = room,
  }

  action step = any {
    look, restart, yieldWaiter, resumeHolder, release, resumeWaiter, take, end, cancelWaiter,
  }

  val roomIsCounted =
    room + (if (holder == HolderRuns) 1 else 0) + (if (waiter == WaiterRuns) 1 else 0) <= 2
    and room >= 0

  val yieldsOnlyWhileBlocked = yielded implies lock != ByWaiter

  val alwaysAWayForward =
    finished or mayYield or mayResumeHolder or mayRelease or mayResumeWaiter or mayTake
      or mayEnd or seen != blocked

  val invariants = roomIsCounted and yieldsOnlyWhileBlocked and alwaysAWayForward

  run aFrozenHolderAndItsWaiterBothFinishTest =
    startFrozen
      .then(look)
      .then(yieldWaiter)
      .then(resumeHolder)
      .then(release)
      .then(resumeWaiter)
      .then(take)
      .then(end)
      .expect(finished and invariants)

  run aRestartForgetsTheWaitUntilTheNextLookTest =
    startFrozen
      .then(look)
      .then(restart)
      .then(all { assert(not(mayYield)), look })
      .then(yieldWaiter)
      .expect(waiter == WaiterPaused and invariants)

  run aRunningHolderEndsBeforeItsWaiterGoesOnTest =
    startContending
      .then(look)
      .then(all { assert(not(mayYield)), release })
      .then(look)
      .then(take)
      .then(end)
      .expect(finished and not(seen) and invariants)
}
