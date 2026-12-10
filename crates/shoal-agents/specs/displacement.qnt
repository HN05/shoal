// The target set of one machine's memory and its bookings, as
// docs/design/queue.md (The target set, Bookings) describes them. Each
// action names the code it models in `crates/shoal-agents/src`: the budget
// of `queue/target.rs` and the timeline of `queue/timeline.rs`, which an
// admission pass of `queue/limits.rs` fills, and the memory that
// `queue/dispatch.rs` and `control/make_room.rs` have displaced work give
// back. It leaves out the stagger, slots and readings, which hold starts
// back without deciding who holds the memory.
module displacement {
  // Where a piece of work stands.
  type State = Queued | Running | Giving | Done

  // Whether running work gives its memory back when it falls out of the
  // target set, as an idle agent or a `shoal run` command does, or keeps
  // it, as a working agent or a CI job does.
  type Kind = Gives | Keeps

  pure val Memory = 10

  pure val Works = Set("job", "lint", "test", "build", "agent")

  // Every work in rank order, the highest first.
  pure val Ranked = List("job", "lint", "test", "build", "agent")

  // A higher band ranks higher: a higher priority or tier.
  pure val Bands = List(3, 2, 1)

  pure val bandOf = Map("job" -> 3, "lint" -> 3, "test" -> 2, "build" -> 1, "agent" -> 1)

  pure val costOf = Map("job" -> 8, "lint" -> 4, "test" -> 3, "build" -> 6, "agent" -> 3)

  pure val kindOf =
    Map("job" -> Keeps, "lint" -> Gives, "test" -> Gives, "build" -> Gives, "agent" -> Keeps)

  // An agent holds its memory without end; every other work is a build.
  pure val Agents = Set("agent")

  // How many steps each build is predicted to run, its margin included.
  pure val lengthOf = Map("job" -> 4, "lint" -> 2, "test" -> 1, "build" -> 6, "agent" -> 0)

  // The longest a run is counted, past every prediction.
  pure val MaxRan = 8

  // No booking yet, and a booking past a build of unknown length.
  pure val NoBooking = -2
  pure val UnknownBooking = -1

  var state: str -> State
  // How many steps each running work has run.
  var ran: str -> int
  // The band of the highest claim the pass that displaced each work had
  // granted when it placed that work, and the band it was placed in,
  // which the first must pass.
  var cause: str -> int
  var placedIn: str -> int
  // What the last admission pass started, none after any other step.
  var started: Set[str]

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

  // The running work that may give its memory back.
  pure def givers(st: str -> State): Set[str] =
    Works.filter(w => st.get(w) == Running and kindOf.get(w) == Gives)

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
    top: int,
    causes: str -> int,
    bands: str -> int,
    head: Booking,
    buildWaits: bool,
  }

  pure def placeGiver(walk: Walk, w: str, band: int): Walk =
    if (costOf.get(w) <= walk.left)
      { ...walk, left: walk.left - costOf.get(w), placed: walk.placed.union(Set(w)) }
    else {
      ...walk,
      displaced: walk.displaced.union(Set(w)),
      causes: walk.causes.set(w, walk.top),
      bands: walk.bands.set(w, band),
    }

  // What the target set leaves free beside the running work that keeps
  // its memory: `Budget::kept_free`.
  pure def keptFree(st: str -> State, walk: Walk): int =
    val unplaced = givers(st).exclude(walk.placed).exclude(walk.displaced)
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

  // `admit` for an agent: none starts while a build waits ranked above it.
  pure def claimAgent(st: str -> State, rn: str -> int, walk: Walk, w: str, band: int): Walk =
    if (walk.buildWaits) walk
    else if (costOf.get(w) <= walk.left) take(walk, w, band) else walk

  // `admit` for a build: below the head it passes only where it ends
  // before the booking or fits beside it; one that does not fit books,
  // where it is the first.
  pure def claimBuild(st: str -> State, rn: str -> int, walk: Walk, w: str, band: int): Walk =
    val runsFor = lengthOf.get(w)
    val booked = walk.head
    val endsFirst = booked.after >= 0 and runsFor <= booked.after
    val beside = booked.after >= 0 and costOf.get(w) <= booked.spare
    if (booked.after != NoBooking and not(endsFirst or beside)) walk
    else if (costOf.get(w) <= walk.left)
        val taken = take(walk, w, band)
        val passedHead = if (booked.after == NoBooking or endsFirst) taken
          else { ...taken, head: { ...booked, spare: booked.spare - costOf.get(w) } }
        if (taken.started.contains(w)) passedHead
        else if (booked.after == NoBooking)
          { ...passedHead, buildWaits: true, head: { after: 0, spare: 0 } }
        else { ...passedHead, buildWaits: true }
    else if (booked.after == NoBooking)
      { ...walk, buildWaits: true, head: booking(st, rn, costOf.get(w), keptFree(st, walk)) }
    else { ...walk, buildWaits: true }

  pure def walkBand(st: str -> State, rn: str -> int, walk: Walk, band: int): Walk =
    val inBand = Ranked.select(w => bandOf.get(w) == band)
    val placed = inBand.foldl(walk, (acc, w) =>
      if (givers(st).contains(w)) placeGiver(acc, w, band) else acc)
    inBand.foldl(placed, (acc, w) =>
      if (st.get(w) != Queued) acc
      else if (isBuild(w)) claimBuild(st, rn, acc, w, band)
      else claimAgent(st, rn, acc, w, band))

  pure def target(st: str -> State, rn: str -> int): Walk =
    val free = Memory - used(st)
    val held = givers(st).fold(0, (sum, w) => sum + costOf.get(w))
    val empty = {
      left: free + held,
      free: free,
      started: Set(),
      displaced: Set(),
      placed: Set(),
      top: 0,
      causes: Works.mapBy(w => 0),
      bands: Works.mapBy(w => 0),
      head: { after: NoBooking, spare: 0 },
      buildWaits: false,
    }
    Bands.foldl(empty, (walk, band) => walkBand(st, rn, walk, band))

  pure def fits(st: str -> State): bool = used(st) <= Memory

  action init = {
    nondet st = Works.setOfMaps(Set(Queued, Running, Done)).oneOf()
    all {
      fits(st),
      state' = st,
      ran' = Works.mapBy(w => 0),
      cause' = Works.mapBy(w => 0),
      placedIn' = Works.mapBy(w => 0),
      started' = Set(),
    }
  }

  // `admit` with the budget of `Target` and the bookings of `Builds`, then
  // `give_memory_back`.
  action pass = {
    val walk = target(state, ran)
    all {
      state' = Works.mapBy(w =>
        if (walk.started.contains(w)) Running
        else if (walk.displaced.contains(w)) Giving
        else state.get(w)
      ),
      ran' = Works.mapBy(w => if (walk.started.contains(w)) 0 else ran.get(w)),
      cause' = Works.mapBy(w => if (walk.displaced.contains(w)) walk.causes.get(w) else cause.get(w)),
      placedIn' = Works.mapBy(w => if (walk.displaced.contains(w)) walk.bands.get(w) else placedIn.get(w)),
      started' = walk.started,
    }
  }

  // Running work runs one more step.
  action tick = all {
    ran' = Works.mapBy(w =>
      if (state.get(w) == Running and ran.get(w) < MaxRan) ran.get(w) + 1 else ran.get(w)
    ),
    state' = state,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
  }

  // A displaced command pauses or stops, or an idle agent sleeps, and waits
  // again: admission resumes a paused command as it starts a waiting one.
  action giveBack(w: str): bool = all {
    state.get(w) == Giving,
    state' = state.set(w, Queued),
    ran' = ran,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
  }

  // Running work ends on its own, before or after its prediction, or
  // protection stops displaced work.
  action finish(w: str): bool = all {
    holding(state, w),
    state' = state.set(w, Done),
    ran' = ran,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
  }

  // Work arrives again.
  action arrive(w: str): bool = all {
    state.get(w) == Done,
    state' = state.set(w, Queued),
    ran' = ran,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
  }

  action step = {
    nondet w = Works.oneOf()
    any { pass, tick, giveBack(w), finish(w), arrive(w) }
  }

  // The work holding memory never holds more than the machine has.
  val withinMemory = used(state) <= Memory

  // Only work of a higher band takes memory from running work.
  val onlyHigherBandsDisplace =
    Works.forall(w => state.get(w) == Giving implies cause.get(w) > placedIn.get(w))

  // A working agent or a CI job never gives its memory back.
  val keepersKeepTheirMemory =
    Works.forall(w => kindOf.get(w) == Keeps implies state.get(w) != Giving)

  // No agent starts while a build ranked above it waits.
  val noAgentPassesAWaitingBuild =
    started.forall(a => not(isBuild(a)) implies Works.forall(b =>
      (isBuild(b) and rankOf(b) < rankOf(a)) implies state.get(b) != Queued
    ))

  val invariants = withinMemory and onlyHigherBandsDisplace and keepersKeepTheirMemory
    and noAgentPassesAWaitingBuild

  // Sets the state of every work, for a test to start from.
  action startFrom(st: str -> State, rn: str -> int): bool = all {
    state' = st,
    ran' = rn,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
  }

  pure val fresh = Works.mapBy(w => 0)

  // A CI job waits for a lower-ranked build's memory, which the build
  // gives back; the job then starts, and the build waits behind it.
  run aHigherRankedJobTakesALowerRankedBuildsMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Done, "test" -> Done, "build" -> Running, "agent" -> Done), fresh))
      .then(pass)
      .then(all { assert(state.get("build") == Giving and state.get("job") == Queued), giveBack("build") })
      .then(pass)
      .expect(state.get("job") == Running and state.get("build") == Queued and invariants)

  // A command of the job's band keeps its memory: the job waits for it to
  // end.
  run workOfOneBandNeverTakesMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Done, "agent" -> Done), fresh))
      .then(pass)
      .expect(state.get("lint") == Running and state.get("job") == Queued and invariants)

  // The job waits for an agent's memory, which never frees, and books the
  // end of the running lint: the test, which ends first, starts before it,
  // and the waiting agent does not.
  run aShortBuildPassesAWaitingJobAndAnAgentDoesNotTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Queued, "build" -> Done, "agent" -> Queued),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("test") == Running
        and state.get("agent") == Queued and invariants)

  // A build longer than the booking it would pass waits behind it.
  run aLongBuildWaitsBehindTheBookingTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Queued, "agent" -> Done),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("build") == Queued and invariants)
}
