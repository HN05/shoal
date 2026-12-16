// The target set of one machine's memory and its bookings, as
// docs/design/queue.md (The target set, Bookings) describes them. Each
// action names the code it models in `crates/shoal-agents/src`: the budget
// of `queue/target.rs` and the timeline of `queue/timeline.rs`, which an
// admission pass of `queue/limits.rs` fills, and the memory that
// `queue/dispatch.rs` and `control/make_room.rs` have displaced work give
// back. It leaves out the stagger, slots and readings, which hold starts
// back without deciding who holds the memory, and the guard of work too
// young to have shown its size.
module displacement {
  // Where a piece of work stands.
  type State = Queued | Running | Giving | Done

  // Whether running work gives its memory back when it falls out of the
  // target set, as an idle agent or a `shoal run` command does, or keeps
  // it, as a working agent or a CI job does.
  type Kind = Gives | Keeps

  pure val Memory = 10

  pure val Works = Set("job", "lint", "test", "build", "agent", "merge")

  // Every work in rank order, the highest first.
  pure val Ranked = List("job", "lint", "test", "build", "agent", "merge")

  // A higher band ranks higher: a higher priority or tier. Band 0 holds a
  // command that passed a booking and ran past its predicted end.
  pure val Bands = List(3, 2, 1, 0)

  pure val bandOf = Map("job" -> 3, "lint" -> 3, "test" -> 2, "build" -> 1, "agent" -> 1, "merge" -> 1)

  pure val costOf = Map("job" -> 8, "lint" -> 4, "test" -> 3, "build" -> 6, "agent" -> 3, "merge" -> 3)

  pure val kindOf =
    Map("job" -> Keeps, "lint" -> Gives, "test" -> Gives, "build" -> Gives, "agent" -> Keeps, "merge" -> Keeps)

  // An agent holds its memory without end; every other work is a build.
  pure val Agents = Set("agent", "merge")

  // How many steps each build is predicted to run, its margin included.
  pure val lengthOf = Map("job" -> 4, "lint" -> 2, "test" -> 1, "build" -> 6, "agent" -> 0, "merge" -> 0)

  // The longest a run is counted, past every prediction.
  pure val MaxRan = 8

  // No booking yet, and a booking past a build of unknown length.
  pure val NoBooking = -2
  pure val UnknownBooking = -1

  var state: str -> State
  // How many steps each running work has run.
  var ran: str -> int
  // Whether each running build passed a booking as predicted to end first.
  var backfilled: str -> bool
  // The band of the highest claim the pass that displaced each work had
  // granted when it placed that work, and the band it was placed in,
  // which the first must pass.
  var cause: str -> int
  var placedIn: str -> int
  // What the last admission pass started, none after any other step.
  var started: Set[str]
  // Whether `shoal queue start` or `shoal run --now` started each running
  // build, which a daemon restart forgets.
  var byHand: str -> bool

  pure def holding(st: str -> State, w: str): bool =
    st.get(w) == Running or st.get(w) == Giving

  pure def used(st: str -> State): int =
    Works.filter(w => holding(st, w)).fold(0, (sum, w) => sum + costOf.get(w))

  pure def isBuild(w: str): bool = not(Agents.contains(w))

  pure def rankOf(w: str): int =
    Ranked.indices().filter(i => Ranked[i] == w).fold(0, (a, i) => i)

  // How many steps a running build has left of its prediction, or -1 where
  // its end is unknown: an agent's, and that of a build past it.
  pure def remaining(rn: str -> int, w: str): int =
    if (isBuild(w) and rn.get(w) <= lengthOf.get(w)) lengthOf.get(w) - rn.get(w) else -1

  // `CommandGiver::giver`: the band a running command gives way in.
  pure def bandNow(rn: str -> int, bf: str -> bool, w: str): int =
    if (bf.get(w) and rn.get(w) > lengthOf.get(w)) 0 else bandOf.get(w)

  // The running work that may give its memory back: `CommandGiver::of`
  // leaves out a build started by hand.
  pure def givers(st: str -> State, hand: str -> bool): Set[str] =
    Works.filter(w => st.get(w) == Running and kindOf.get(w) == Gives and not(hand.get(w)))

  // `Booking`: when the head starts.
  type Booking = { after: int, spare: int }

  // `Timeline::booking`: the earliest predicted end of a running build
  // after which more than `cost` is free, where `free` is free now; else
  // the last end, once every running build's end is known.
  pure def booking(st: str -> State, rn: str -> int, cost: int, free: int): Booking =
    val runs = Works.filter(w => st.get(w) == Running and isBuild(w))
    val known = runs.filter(w => remaining(rn, w) >= 0)
    pure def freeAt(t: int): int =
      known.filter(w => remaining(rn, w) <= t).fold(free, (sum, w) => sum + costOf.get(w))
    val fitting = 0.to(MaxRan).filter(t => cost <= freeAt(t))
    if (fitting.size() > 0) {
      val t = fitting.fold(MaxRan, (a, b) => if (a < b) a else b)
      { after: t, spare: freeAt(t) - cost }
    } else if (known == runs and runs.size() > 0) {
      { after: known.fold(0, (a, w) => if (remaining(rn, w) > a) remaining(rn, w) else a), spare: 0 }
    } else { after: UnknownBooking, spare: 0 }

  // One admission pass, walked in rank order: `left` is the target set's
  // budget, `free` the memory free now.
  type Walk = {
    left: int,
    free: int,
    started: Set[str],
    displaced: Set[str],
    placed: Set[str],
    guarded: Set[str],
    passedFirst: Set[str],
    top: int,
    causes: str -> int,
    bands: str -> int,
    head: Booking,
    buildWaits: bool,
  }

  // `Budget::guard`: keep each giver predicted to end before work that
  // runs for `runsFor` would, -1 for work without end, as an agent is. A
  // claim keeps them only where it fits, as `Budget::claim_guarded` does.
  pure def guard(st: str -> State, hand: str -> bool, rn: str -> int, walk: Walk, runsFor: int): Walk =
    val keep = givers(st, hand).filter(g =>
      not(walk.guarded.contains(g)) and not(walk.displaced.contains(g))
        and remaining(rn, g) >= 0 and (runsFor < 0 or remaining(rn, g) < runsFor)
    )
    val unplaced = keep.exclude(walk.placed)
    {
      ...walk,
      guarded: walk.guarded.union(keep),
      left: walk.left - unplaced.fold(0, (sum, g) => sum + costOf.get(g)),
    }

  pure def placeGiver(walk: Walk, w: str, band: int): Walk =
    if (walk.guarded.contains(w)) walk
    else if (costOf.get(w) <= walk.left)
      { ...walk, left: walk.left - costOf.get(w), placed: walk.placed.union(Set(w)) }
    else {
      ...walk,
      displaced: walk.displaced.union(Set(w)),
      causes: walk.causes.set(w, walk.top),
      bands: walk.bands.set(w, band),
    }

  // What the target set leaves free beside the running work that keeps
  // its memory: `Budget::kept_free`.
  pure def keptFree(st: str -> State, hand: str -> bool, walk: Walk): int =
    val unplaced = givers(st, hand).exclude(walk.placed).exclude(walk.guarded).exclude(walk.displaced)
    walk.left - unplaced.fold(0, (sum, g) => sum + costOf.get(g))

  // The claim of waiting work `w`, which takes its memory of the target
  // set and starts where that much is free now.
  pure def take(walk: Walk, w: str, band: int): Walk =
    val starts = costOf.get(w) <= walk.free
    {
      ...walk,
      left: walk.left - costOf.get(w),
      free: if (starts) walk.free - costOf.get(w) else walk.free,
      started: if (starts) walk.started.union(Set(w)) else walk.started,
      top: if (walk.top > band) walk.top else band,
    }

  // `Work::passes_waiting_builds` for the two agents here.
  pure def passesBuilds(w: str): bool = w == "merge"

  pure def claimAgent(st: str -> State, hand: str -> bool, rn: str -> int, walk: Walk, w: str, band: int): Walk =
    if (walk.buildWaits and not(passesBuilds(w))) walk
    else
      val guarded = guard(st, hand, rn, walk, -1)
      if (costOf.get(w) <= guarded.left) take(guarded, w, band) else walk

  // `admit` for a build: below the head it passes only where it ends
  // before the booking or fits beside it; one that does not fit books,
  // where it is the first.
  pure def claimBuild(st: str -> State, hand: str -> bool, rn: str -> int, walk: Walk, w: str, band: int): Walk =
    val runsFor = lengthOf.get(w)
    val booked = walk.head
    val endsFirst = booked.after >= 0 and runsFor <= booked.after
    val beside = booked.after >= 0 and costOf.get(w) <= booked.spare
    if (booked.after != NoBooking and not(endsFirst or beside)) walk
    else
      val guarded = guard(st, hand, rn, walk, runsFor)
      if (costOf.get(w) <= guarded.left)
        val taken = take(guarded, w, band)
        val passedHead = if (booked.after == NoBooking) taken
          else if (endsFirst) { ...taken, passedFirst: taken.passedFirst.union(Set(w)) }
          else { ...taken, head: { ...booked, spare: booked.spare - costOf.get(w) } }
        if (taken.started.contains(w)) passedHead
        else if (booked.after == NoBooking)
          { ...passedHead, buildWaits: true, head: { after: 0, spare: 0 } }
        else { ...passedHead, buildWaits: true }
      else if (booked.after == NoBooking)
        { ...walk, buildWaits: true, head: booking(st, rn, costOf.get(w), keptFree(st, hand, walk)) }
      else { ...walk, buildWaits: true }

  pure def walkBand(st: str -> State, hand: str -> bool, rn: str -> int, bf: str -> bool, walk: Walk, band: int): Walk =
    val inBand = Ranked.select(w => bandNow(rn, bf, w) == band)
    val placed = inBand.foldl(walk, (acc, w) =>
      if (givers(st, hand).contains(w)) placeGiver(acc, w, band) else acc)
    inBand.foldl(placed, (acc, w) =>
      if (st.get(w) != Queued) acc
      else if (isBuild(w)) claimBuild(st, hand, rn, acc, w, band)
      else claimAgent(st, hand, rn, acc, w, band))

  pure def target(st: str -> State, hand: str -> bool, rn: str -> int, bf: str -> bool): Walk =
    val free = Memory - used(st)
    val held = givers(st, hand).fold(0, (sum, w) => sum + costOf.get(w))
    val empty = {
      left: free + held,
      free: free,
      started: Set(),
      displaced: Set(),
      placed: Set(),
      guarded: Set(),
      passedFirst: Set(),
      top: 0,
      causes: Works.mapBy(w => 0),
      bands: Works.mapBy(w => 0),
      head: { after: NoBooking, spare: 0 },
      buildWaits: false,
    }
    Bands.foldl(empty, (walk, band) => walkBand(st, hand, rn, bf, walk, band))

  pure def fits(st: str -> State): bool = used(st) <= Memory

  action init = {
    nondet st = Works.setOfMaps(Set(Queued, Running, Done)).oneOf()
    all {
      fits(st),
      state' = st,
      ran' = Works.mapBy(w => 0),
      backfilled' = Works.mapBy(w => false),
      cause' = Works.mapBy(w => 0),
      placedIn' = Works.mapBy(w => 0),
      started' = Set(),
      byHand' = Works.mapBy(w => false),
    }
  }

  // `admit` with the budget of `Target` and the bookings of `Builds`, then
  // `give_memory_back` and `mark_backfilled`.
  action pass = {
    val walk = target(state, byHand, ran, backfilled)
    all {
      state' = Works.mapBy(w =>
        if (walk.started.contains(w)) Running
        else if (walk.displaced.contains(w)) Giving
        else state.get(w)
      ),
      ran' = Works.mapBy(w => if (walk.started.contains(w)) 0 else ran.get(w)),
      backfilled' = Works.mapBy(w =>
        if (walk.started.contains(w)) walk.passedFirst.contains(w) else backfilled.get(w)
      ),
      cause' = Works.mapBy(w => if (walk.displaced.contains(w)) walk.causes.get(w) else cause.get(w)),
      placedIn' = Works.mapBy(w => if (walk.displaced.contains(w)) walk.bands.get(w) else placedIn.get(w)),
      started' = walk.started,
      byHand' = byHand,
    }
  }

  // Running work runs one more step.
  action tick = all {
    ran' = Works.mapBy(w =>
      if (state.get(w) == Running and ran.get(w) < MaxRan) ran.get(w) + 1 else ran.get(w)
    ),
    state' = state,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = byHand,
  }

  // A displaced command pauses or stops, or an idle agent sleeps, and waits
  // again: admission resumes a paused command as it starts a waiting one.
  action giveBack(w: str): bool = all {
    state.get(w) == Giving,
    state' = state.set(w, Queued),
    ran' = ran,
    backfilled' = backfilled.set(w, false),
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = byHand.set(w, false),
  }

  // Running work ends on its own, before or after its prediction, or
  // protection stops displaced work.
  action finish(w: str): bool = all {
    holding(state, w),
    state' = state.set(w, Done),
    ran' = ran,
    backfilled' = backfilled.set(w, false),
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = byHand.set(w, false),
  }

  // Work arrives again.
  action arrive(w: str): bool = all {
    state.get(w) == Done,
    state' = state.set(w, Queued),
    ran' = ran,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = byHand,
  }

  // `start_oneshot` or `admit_now`: the user starts a waiting command
  // whatever its rank. The spec leaves out protection, which stops work
  // past the machine's memory, so it starts one only where memory holds it.
  action startByHand(w: str): bool = all {
    state.get(w) == Queued,
    kindOf.get(w) == Gives,
    isBuild(w),
    used(state) + costOf.get(w) <= Memory,
    state' = state.set(w, Running),
    ran' = ran.set(w, 0),
    backfilled' = backfilled.set(w, false),
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = byHand.set(w, true),
  }

  // The daemon restarts: each running command's wrapper asks again as
  // running, which `admit_running` admits without the mark.
  action restart = all {
    state' = state,
    ran' = ran,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = Works.mapBy(w => false),
  }

  action step = {
    nondet w = Works.oneOf()
    any { pass, tick, giveBack(w), finish(w), arrive(w), startByHand(w), restart }
  }

  // The work holding memory never holds more than the machine has.
  val withinMemory = used(state) <= Memory

  // Only work of a higher band than the one running work gives way in
  // takes its memory.
  val onlyHigherBandsDisplace =
    Works.forall(w => state.get(w) == Giving implies cause.get(w) > placedIn.get(w))

  // A working agent or a CI job never gives its memory back.
  val keepersKeepTheirMemory =
    Works.forall(w => kindOf.get(w) == Keeps implies state.get(w) != Giving)

  val ordinaryAgentsWaitForBuilds =
    started.forall(a => (not(isBuild(a)) and not(passesBuilds(a))) implies Works.forall(b =>
      (isBuild(b) and rankOf(b) < rankOf(a)) implies state.get(b) != Queued
    ))

  // A command started by hand never gives its memory back.
  val handStartsKeepTheirMemory =
    Works.forall(w => byHand.get(w) implies state.get(w) == Running)

  val invariants = withinMemory and onlyHigherBandsDisplace and keepersKeepTheirMemory
    and ordinaryAgentsWaitForBuilds and handStartsKeepTheirMemory

  // Sets the state of every work, for a test to start from.
  action startFrom(st: str -> State, rn: str -> int): bool = all {
    state' = st,
    ran' = rn,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    byHand' = byHand,
  }

  pure val fresh = Works.mapBy(w => 0)

  // A CI job waits for a lower-ranked build's memory, which the build
  // gives back; the job then starts, and the build waits behind it.
  run aHigherRankedJobTakesALowerRankedBuildsMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Done, "test" -> Done, "build" -> Running, "agent" -> Done, "merge" -> Done), fresh))
      .then(pass)
      .then(all { assert(state.get("build") == Giving and state.get("job") == Queued), giveBack("build") })
      .then(pass)
      .expect(state.get("job") == Running and state.get("build") == Queued and invariants)

  // A command of the job's band keeps its memory: the job waits for it to
  // end.
  run workOfOneBandNeverTakesMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Done, "agent" -> Done, "merge" -> Done), fresh))
      .then(pass)
      .expect(state.get("lint") == Running and state.get("job") == Queued and invariants)

  // A build one step from its end keeps its memory from a job that would
  // run longer: the job books that end.
  run aRunNearItsEndIsNotPausedTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Done, "test" -> Done, "build" -> Running, "agent" -> Done, "merge" -> Done),
        fresh.set("build", 5),
      ))
      .then(pass)
      .expect(state.get("build") == Running and state.get("job") == Queued and invariants)

  run aShortBuildPassesAWaitingJobAndAnAgentDoesNotTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Queued, "build" -> Done, "agent" -> Queued, "merge" -> Done),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("test") == Running
        and state.get("agent") == Queued and invariants)

  // A build longer than the booking it would pass waits behind it.
  run aLongBuildWaitsBehindTheBookingTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Queued, "agent" -> Done, "merge" -> Done),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("build") == Queued and invariants)

  run aMergeUpdateRestoresAnIdleAgentPastAWaitingBuildTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Done, "agent" -> Queued, "merge" -> Queued),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("agent") == Queued
        and state.get("merge") == Running and invariants)

  // A build started by hand keeps its memory from a higher-ranked job,
  // until a daemon restart forgets how it started.
  run aBuildStartedByHandKeepsItsMemoryUntilARestartTest =
    init
      .then(startFrom(Map("job" -> Done, "lint" -> Done, "test" -> Done, "build" -> Queued, "agent" -> Done, "merge" -> Done), fresh))
      .then(startByHand("build"))
      .then(arrive("job"))
      .then(pass)
      .then(all { assert(state.get("build") == Running and state.get("job") == Queued), restart })
      .then(pass)
      .expect(state.get("build") == Giving and state.get("job") == Queued and invariants)
}
