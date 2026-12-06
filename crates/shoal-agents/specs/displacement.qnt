// The target set of one machine's memory, as docs/design/queue.md (The
// target set) describes it. Each action names the code it models in
// `crates/shoal-agents/src`: the budget of `queue/target.rs`, which an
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

  // A higher band ranks higher: a higher priority or tier.
  pure val Bands = List(3, 2, 1)

  pure val bandOf = Map("job" -> 3, "lint" -> 3, "test" -> 2, "build" -> 1, "agent" -> 1)

  pure val costOf = Map("job" -> 8, "lint" -> 4, "test" -> 3, "build" -> 6, "agent" -> 3)

  pure val kindOf =
    Map("job" -> Keeps, "lint" -> Gives, "test" -> Gives, "build" -> Gives, "agent" -> Keeps)

  var state: str -> State
  // The band of the highest claim the pass that displaced each work had
  // granted when it placed that work, which only a higher band may be.
  var cause: str -> int
  // Whether the last step was an admission pass.
  var passed: bool

  pure def holding(st: str -> State, w: str): bool =
    st.get(w) == Running or st.get(w) == Giving

  pure def used(st: str -> State): int =
    Works.filter(w => holding(st, w)).fold(0, (sum, w) => sum + costOf.get(w))

  // The running work that may give its memory back.
  pure def givers(st: str -> State): Set[str] =
    Works.filter(w => st.get(w) == Running and kindOf.get(w) == Gives)

  // `Budget`, filled in rank order: within a band, its running work keeps
  // its memory before waiting work of the band claims any.
  type Walk = { left: int, claimed: List[str], displaced: Set[str], top: int, causes: str -> int }

  pure def placeGiver(walk: Walk, w: str): Walk =
    if (costOf.get(w) <= walk.left) { ...walk, left: walk.left - costOf.get(w) }
    else { ...walk, displaced: walk.displaced.union(Set(w)), causes: walk.causes.set(w, walk.top) }

  pure def claim(walk: Walk, w: str): Walk =
    if (costOf.get(w) <= walk.left) {
      ...walk,
      left: walk.left - costOf.get(w),
      claimed: walk.claimed.append(w),
      top: if (walk.top > bandOf.get(w)) walk.top else bandOf.get(w),
    } else walk

  pure def walkBand(st: str -> State, walk: Walk, band: int): Walk =
    val inBand = Works.filter(w => bandOf.get(w) == band)
    val placed = givers(st).intersect(inBand).fold(walk, placeGiver)
    inBand.filter(w => st.get(w) == Queued).fold(placed, claim)

  pure def target(st: str -> State, free: int): Walk =
    val held = givers(st).fold(0, (sum, w) => sum + costOf.get(w))
    val empty = { left: free + held, claimed: List(), displaced: Set(), top: 0, causes: Works.mapBy(w => 0) }
    Bands.foldl(empty, (walk, band) => walkBand(st, walk, band))

  // The claimed work that fits the memory free now starts, in rank order.
  pure def starts(claimed: List[str], free: int): Set[str] =
    claimed.foldl({ free: free, started: Set() }, (acc, w) =>
      if (costOf.get(w) <= acc.free) { free: acc.free - costOf.get(w), started: acc.started.union(Set(w)) }
      else acc
    ).started

  pure def fits(st: str -> State): bool = used(st) <= Memory

  action init = {
    nondet st = Works.setOfMaps(Set(Queued, Running, Done)).oneOf()
    all {
      fits(st),
      state' = st,
      cause' = Works.mapBy(w => 0),
      passed' = false,
    }
  }

  // `admit` with the budget of `Target`, then `give_memory_back`.
  action pass = {
    val free = Memory - used(state)
    val walk = target(state, free)
    val started = starts(walk.claimed, free)
    all {
      state' = Works.mapBy(w =>
        if (started.contains(w)) Running
        else if (walk.displaced.contains(w)) Giving
        else state.get(w)
      ),
      cause' = Works.mapBy(w => if (walk.displaced.contains(w)) walk.causes.get(w) else cause.get(w)),
      passed' = true,
    }
  }

  // A displaced command pauses or stops, or an idle agent sleeps, and waits
  // again: admission resumes a paused command as it starts a waiting one.
  action giveBack(w: str): bool = all {
    state.get(w) == Giving,
    state' = state.set(w, Queued),
    cause' = cause,
    passed' = false,
  }

  // Running work ends on its own, or protection stops displaced work.
  action finish(w: str): bool = all {
    holding(state, w),
    state' = state.set(w, Done),
    cause' = cause,
    passed' = false,
  }

  // Work arrives again.
  action arrive(w: str): bool = all {
    state.get(w) == Done,
    state' = state.set(w, Queued),
    cause' = cause,
    passed' = false,
  }

  action step = {
    nondet w = Works.oneOf()
    any { pass, giveBack(w), finish(w), arrive(w) }
  }

  // The work holding memory never holds more than the machine has.
  val withinMemory = used(state) <= Memory

  // Only work of a higher band takes memory from running work.
  val onlyHigherBandsDisplace =
    Works.forall(w => state.get(w) == Giving implies cause.get(w) > bandOf.get(w))

  // A working agent or a CI job never gives its memory back.
  val keepersKeepTheirMemory =
    Works.forall(w => kindOf.get(w) == Keeps implies state.get(w) != Giving)

  // No waiting work that fits stays out after a pass unless memory is
  // being given back for work ranked above it: nothing keeps the machine
  // idle for work that waits.
  val nothingIdles =
    passed implies Works.forall(w =>
      (state.get(w) == Queued and costOf.get(w) <= Memory - used(state))
        implies Works.exists(g => state.get(g) == Giving)
    )

  val invariants = withinMemory and onlyHigherBandsDisplace and keepersKeepTheirMemory
    and nothingIdles

  // Sets the state of every work, for a test to start from.
  action startFrom(st: str -> State): bool = all {
    state' = st,
    cause' = cause,
    passed' = false,
  }

  // A CI job waits for a lower-ranked build's memory, which the build
  // gives back; the job then starts, and the build waits behind it.
  run aHigherRankedJobTakesALowerRankedBuildsMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Done, "test" -> Done, "build" -> Running, "agent" -> Done)))
      .then(pass)
      .then(all { assert(state.get("build") == Giving and state.get("job") == Queued), giveBack("build") })
      .then(pass)
      .expect(state.get("job") == Running and state.get("build") == Queued and invariants)

  // A command of the job's band keeps its memory: the job waits for it to
  // end.
  run workOfOneBandNeverTakesMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Done, "agent" -> Done)))
      .then(pass)
      .expect(state.get("lint") == Running and state.get("job") == Queued and invariants)

  // A job too large for the memory the givers could free leaves it to
  // lower-ranked work, which starts rather than wait.
  run lowerRankedWorkTakesMemoryTheJobCannotUseTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Done, "test" -> Queued, "build" -> Done, "agent" -> Running)))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("test") == Running and invariants)
}
