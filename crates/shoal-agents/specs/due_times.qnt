// Models `PlannedStarts::{restored, keep, to_store, stored}` in
// `crates/shoal-agents/src/queue/planned.rs`, and `HeldUp` in
// `crates/shoal-schedule/src/plan/held_up.rs`, for one overdue build. Its due
// time is the first start a pass books for it, and later passes act on it.
module due_times {
  type Build = Waits | Runs | Gone

  pure val NONE = -1
  // Models `ASKS_AGAIN`.
  pure val ASKS_AGAIN = 2
  pure val END = 8

  var now: int
  var build: Build
  // Whether the daemon knows that it waits, which a restart forgets.
  var asked: bool
  var up: bool
  var due: int
  var stored: int
  // Whether the store has yet to get what the last pass found.
  var unstored: bool
  var awaitedUntil: int
  // The due time passes acted on. None knows it, so it outlasts a crash.
  var acted: int

  action init = all {
    now' = 0, build' = Waits, asked' = true, up' = true,
    due' = NONE, stored' = NONE, unstored' = false, awaitedUntil' = 0, acted' = NONE,
  }

  // A pass begins once the store has what the one before it found.
  action pass(booked: int): bool = all {
    up, not(unstored), asked,
    due' = if (due == NONE) booked else due,
    unstored' = (due == NONE),
    acted' = if (due == NONE) acted else due,
    now' = now, build' = build, asked' = asked, up' = up, stored' = stored,
    awaitedUntil' = awaitedUntil,
  }

  // One that doesn't wait is forgotten, unless it may still ask again.
  action passWithout = all {
    up, not(unstored), not(asked),
    val forgets = now >= awaitedUntil
    all {
      due' = if (forgets) NONE else due,
      unstored' = (forgets and stored != NONE),
      acted' = if (forgets) NONE else acted,
    },
    now' = now, build' = build, asked' = asked, up' = up, stored' = stored,
    awaitedUntil' = awaitedUntil,
  }

  action store = all {
    up, unstored,
    stored' = due, unstored' = false,
    now' = now, build' = build, asked' = asked, up' = up, due' = due,
    awaitedUntil' = awaitedUntil, acted' = acted,
  }

  action start = all {
    up, asked, not(unstored),
    build' = Runs, asked' = false, due' = NONE, unstored' = (stored != NONE),
    awaitedUntil' = now, acted' = NONE,
    now' = now, up' = up, stored' = stored,
  }

  // Protection stops it, and it waits again.
  action stop = all {
    up, build == Runs,
    build' = Waits, asked' = true,
    now' = now, up' = up, due' = due, stored' = stored, unstored' = unstored,
    awaitedUntil' = awaitedUntil, acted' = acted,
  }

  // Its wrapper may die while the daemon is down.
  action end = all {
    build != Gone,
    build' = Gone, asked' = false,
    now' = now, up' = up, due' = due, stored' = stored, unstored' = unstored,
    awaitedUntil' = awaitedUntil, acted' = acted,
  }

  action crash = all {
    up,
    up' = false, asked' = false, due' = NONE, unstored' = false,
    now' = now, build' = build, stored' = stored, awaitedUntil' = awaitedUntil, acted' = acted,
  }

  action restart = all {
    not(up),
    up' = true, due' = stored, awaitedUntil' = now + ASKS_AGAIN,
    now' = now, build' = build, asked' = asked, stored' = stored, unstored' = unstored,
    acted' = acted,
  }

  action askAgain = all {
    up, build == Waits, not(asked),
    asked' = true,
    now' = now, build' = build, up' = up, due' = due, stored' = stored, unstored' = unstored,
    awaitedUntil' = awaitedUntil, acted' = acted,
  }

  action tick = all {
    now < END,
    now' = now + 1,
    build' = build, asked' = asked, up' = up, due' = due, stored' = stored,
    unstored' = unstored, awaitedUntil' = awaitedUntil, acted' = acted,
  }

  action step = {
    nondet later = 0.to(3).oneOf()
    any {
      pass(now + later), passWithout, store, start, stop, end, crash, restart, askAgain, tick,
    }
  }

  // A build that waits keeps the due time that was acted on. Only one that
  // took too long to ask again gets another.
  val dueTimeStays = (up and asked and acted != NONE) implies due == acted

  val actedOnIsStored = acted != NONE implies stored == acted

  // Once the store has what a pass found, it keeps nothing of a build that is
  // gone for good.
  val leftoversGo = and {
    up, not(unstored), due == NONE,
  } implies stored == NONE

  val invariants = dueTimeStays and actedOnIsStored and leftoversGo

  run aCrashBeforeTheDueTimeIsStoredLosesNothingActedOnTest =
    init
      .then(pass(3))
      .then(crash)
      .then(restart)
      .then(askAgain)
      .then(all { assert(acted == NONE), pass(5) })
      .then(store)
      .then(pass(7))
      .expect(acted == 5 and invariants)

  run aDueTimeOutlastsACrashTest =
    init
      .then(pass(3))
      .then(store)
      .then(pass(4))
      .then(crash)
      .then(tick)
      .then(restart)
      .then(askAgain)
      .then(pass(8))
      .expect(due == 3 and invariants)

  run aPassBeforeItAsksAgainKeepsItsDueTimeTest =
    init
      .then(pass(3))
      .then(store)
      .then(crash)
      .then(restart)
      .then(passWithout)
      .then(tick)
      .then(passWithout)
      .then(askAgain)
      .expect(due == 3 and invariants)

  run aBuildThatDiedMeanwhileIsForgottenTest =
    init
      .then(pass(3))
      .then(store)
      .then(crash)
      .then(end)
      .then(restart)
      .then(tick)
      .then(tick)
      .then(passWithout)
      .then(store)
      .expect(stored == NONE and invariants)
}
