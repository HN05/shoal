// A command that blocks on a lock another command holds, as
// docs/design/queue.md (Waits between commands) describes it, from the
// state #5534 reported: Shoal paused the holder for higher-ranked work and
// then admitted the waiter, which blocked on the holder's lock. Each action
// names the code it models: the detector in
// `crates/shoal-agents/src/command_waits.rs`, the waits it feeds in
// `crates/shoal-schedule/src/dependencies.rs`, and admission in
// `crates/shoal-agents/src/queue` (`givers.rs`, `target.rs`, `dispatch.rs`).
// The higher-ranked work may hold its memory throughout, and the pause
// limit never stops the holder, so the pair makes progress on its own.
module command_waits {
  type Holder = HolderRuns | HolderPaused | HolderDone
  type Waiter = WaiterRuns | WaiterPaused | WaiterDone
  type Lock = ByHolder | ByWaiter | Free

  var holder: Holder
  var waiter: Waiter
  var lock: Lock
  // Whether the daemon's waits hold the confirmed wait, which only a look
  // of the lock table sets or clears and a restart forgets.
  var seen: bool
  // Whether Shoal paused the waiter for its holder's resume.
  var yielded: bool
  // Admission's memory, in commands, beside the higher-ranked work.
  var room: int

  // The kernel lists the waiter while it blocks, paused or not.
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

  // #5534's state.
  action startFrozen = start(HolderPaused)

  // Two commands of one workspace that contend for the lock while both run.
  action startContending = start(HolderRuns)

  action init = any { startFrozen, startContending }

  // `look_for_command_waits` reads the lock table, and `Graph::look`
  // keeps the wait while the table shows it and ends it otherwise.
  action look = all {
    seen != blocked,
    seen' = blocked,
    holder' = holder, waiter' = waiter, lock' = lock, yielded' = yielded, room' = room,
  }

  // The waits live in memory only.
  action restart = all {
    seen,
    seen' = false,
    holder' = holder, waiter' = waiter, lock' = lock, yielded' = yielded, room' = room,
  }

  // `yielded`: a running waiter behind a paused holder gives its
  // memory back first, and the holder's resume, which ranks with it,
  // takes it.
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

  // The holder leaves its locked phase and ends, freeing what it held.
  val mayRelease = holder == HolderRuns and lock == ByHolder
  action release = all {
    mayRelease,
    holder' = HolderDone,
    lock' = Free,
    room' = room + 1,
    waiter' = waiter, seen' = seen, yielded' = yielded,
  }

  // Admission resumes a paused waiter once it fits.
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

  // `cancel_waiting` of the paused waiter, which ends it for good.
  action cancelWaiter = all {
    waiter == WaiterPaused,
    waiter' = WaiterDone,
    yielded' = false,
    holder' = holder, lock' = lock, seen' = seen, room' = room,
  }

  action step = any {
    look, restart, yieldWaiter, resumeHolder, release, resumeWaiter, take, end, cancelWaiter,
  }

  // Each running command holds one command's memory.
  val roomIsCounted =
    room + (if (holder == HolderRuns) 1 else 0) + (if (waiter == WaiterRuns) 1 else 0) <= 2
    and room >= 0

  // Shoal pauses a waiter for its holder only while it blocks on it.
  val yieldsOnlyWhileBlocked = yielded implies lock != ByWaiter

  // However the looks, restarts and releases interleave, the pair can
  // always move on: never stuck with the holder paused behind its waiter.
  val alwaysAWayForward =
    finished or mayYield or mayResumeHolder or mayRelease or mayResumeWaiter or mayTake
      or mayEnd or seen != blocked

  val invariants = roomIsCounted and yieldsOnlyWhileBlocked and alwaysAWayForward

  // #5534: the waiter gives way, the holder resumes and ends, and then the
  // waiter takes the lock, with no help and no memory freed elsewhere.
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

  // Before a look sees the wait, nothing yields; a restart forgets it and
  // the next look sees it again.
  run aRestartForgetsTheWaitUntilTheNextLookTest =
    startFrozen
      .then(look)
      .then(restart)
      .then(all { assert(not(mayYield)), look })
      .then(yieldWaiter)
      .expect(waiter == WaiterPaused and invariants)

  // The holder that runs keeps the lock until it ends, and the waiter
  // keeps its memory meanwhile.
  run aRunningHolderEndsBeforeItsWaiterGoesOnTest =
    startContending
      .then(look)
      .then(all { assert(not(mayYield)), release })
      .then(look)
      .then(take)
      .then(end)
      .expect(finished and not(seen) and invariants)
}
