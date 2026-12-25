// The actions model `queue/{target,timeline,limits,dispatch}.rs` and
// `control/make_room.rs` in `crates/shoal-agents/src`.
module displacement {
  type State = Queued | Running | Giving | Done

  type Kind = Gives | Keeps

  pure val Memory = 10

  pure val Works = Set("job", "lint", "test", "build", "agent")

  pure val Ranked = List("job", "lint", "test", "build", "agent")

  pure val Bands = List(3, 2, 1, 0)

  pure val bandOf = Map("job" -> 3, "lint" -> 3, "test" -> 2, "build" -> 1, "agent" -> 1)

  pure val curveOf = Map(
    "job" -> [8, 8, 8, 8],
    "lint" -> [6, 1],
    "test" -> [3],
    "build" -> [1, 6, 6, 6, 6, 6],
    "agent" -> [3],
  )

  pure val Steps = 0.to(6)

  pure val kindOf =
    Map("job" -> Keeps, "lint" -> Gives, "test" -> Gives, "build" -> Gives, "agent" -> Keeps)

  pure val Agents = Set("agent")

  pure val lengthOf = Map("job" -> 4, "lint" -> 2, "test" -> 1, "build" -> 6, "agent" -> 0)

  pure val MaxRan = 8

  pure val NoBooking = -2
  pure val UnknownBooking = -1

  var state: str -> State
  var ran: str -> int
  var backfilled: str -> bool
  var cause: str -> int
  var placedIn: str -> int
  var started: Set[str]
  var passed: bool
  var displacedNow: Set[str]
  var byHand: str -> bool

  pure def holding(st: str -> State, w: str): bool =
    st.get(w) == Running or st.get(w) == Giving

  pure def costAt(w: str, at: int): int =
    val curve = curveOf.get(w)
    if (at < curve.length()) curve[at] else curve[curve.length() - 1]

  pure def peakOf(w: str): int = curveOf.get(w).foldl(0, (a, b) => if (a > b) a else b)

  pure def ahead(st: str -> State, rn: str -> int, w: str, t: int): int =
    if (st.get(w) == Running) costAt(w, rn.get(w) + t)
    else if (st.get(w) == Giving) costAt(w, rn.get(w))
    else 0

  pure def used(st: str -> State, rn: str -> int): int =
    Works.fold(0, (sum, w) => sum + ahead(st, rn, w, 0))

  type Room = int -> int

  pure def runningCurve(rn: str -> int, w: str): Room = Steps.mapBy(t => costAt(w, rn.get(w) + t))

  pure def waitingCurve(w: str): Room = Steps.mapBy(t => costAt(w, t))

  pure def minus(room: Room, cost: Room): Room = Steps.mapBy(t => room.get(t) - cost.get(t))

  pure def plus(room: Room, cost: Room): Room = Steps.mapBy(t => room.get(t) + cost.get(t))

  // Models `Left::fits`.
  pure def fitsIn(room: Room, cost: Room): bool = Steps.forall(t => cost.get(t) <= room.get(t))

  // Models `Left::least`.
  pure def least(room: Room): int = Steps.fold(room.get(0), (a, t) => if (room.get(t) < a) room.get(t) else a)

  pure def freeAhead(st: str -> State, rn: str -> int): Room =
    Steps.mapBy(t => Memory - Works.fold(0, (sum, w) => sum + ahead(st, rn, w, t)))

  pure def isBuild(w: str): bool = not(Agents.contains(w))

  pure def remaining(rn: str -> int, w: str): int =
    if (isBuild(w) and rn.get(w) <= lengthOf.get(w)) lengthOf.get(w) - rn.get(w) else -1

  // Models `Running::booked_end`.
  pure def bookedEnd(rn: str -> int, w: str): int =
    if (not(isBuild(w))) -1
    else if (rn.get(w) <= lengthOf.get(w)) lengthOf.get(w) - rn.get(w)
    else rn.get(w) - lengthOf.get(w)

  // Models `CommandGiver::giver`.
  pure def bandNow(rn: str -> int, bf: str -> bool, w: str): int =
    if (bf.get(w) and rn.get(w) > lengthOf.get(w)) 0 else bandOf.get(w)

  // Models `CommandGiver::of`.
  pure def givers(st: str -> State, hand: str -> bool): Set[str] =
    Works.filter(w => st.get(w) == Running and kindOf.get(w) == Gives and not(hand.get(w)))

  // Models `Booking`.
  type Booking = { after: int, spare: int }

  // Models `Timeline::booking`.
  pure def booking(st: str -> State, rn: str -> int, cost: int, free: int): Booking =
    val runs = Works.filter(w => st.get(w) == Running and isBuild(w))
    val known = runs.filter(w => bookedEnd(rn, w) >= 0)
    pure def freeAt(t: int): int =
      known.filter(w => bookedEnd(rn, w) <= t).fold(free, (sum, w) => sum + peakOf(w))
    val fitting = 0.to(MaxRan).filter(t => cost <= freeAt(t))
    if (fitting.size() > 0) {
      val t = fitting.fold(MaxRan, (a, b) => if (a < b) a else b)
      { after: t, spare: freeAt(t) - cost }
    } else if (known == runs and runs.size() > 0) {
      { after: known.fold(0, (a, w) => if (bookedEnd(rn, w) > a) bookedEnd(rn, w) else a), spare: 0 }
    } else { after: UnknownBooking, spare: 0 }

  type Walk = {
    left: Room,
    overrun: int,
    free: Room,
    started: Set[str],
    displaced: Set[str],
    placed: Set[str],
    guarded: Set[str],
    passedFirst: Set[str],
    top: int,
    causes: str -> int,
    bands: str -> int,
    head: Booking,
  }

  // Models `Budget::guard`, `Budget::claim_guarded`.
  pure def guard(st: str -> State, hand: str -> bool, rn: str -> int, walk: Walk, runsFor: int): Walk =
    val keep = givers(st, hand).filter(g =>
      not(walk.guarded.contains(g)) and not(walk.displaced.contains(g))
        and remaining(rn, g) >= 0 and remaining(rn, g) < runsFor
    )
    val unplaced = keep.exclude(walk.placed)
    {
      ...walk,
      guarded: walk.guarded.union(keep),
      left: unplaced.fold(walk.left, (left, g) => minus(left, runningCurve(rn, g))),
    }

  pure def placeGiver(rn: str -> int, walk: Walk, w: str, band: int): Walk =
    if (walk.guarded.contains(w)) walk
    else if (fitsIn(plus(walk.left, Steps.mapBy(t => walk.overrun)), runningCurve(rn, w)))
      { ...walk, left: minus(walk.left, runningCurve(rn, w)), placed: walk.placed.union(Set(w)) }
    else {
      ...walk,
      displaced: walk.displaced.union(Set(w)),
      causes: walk.causes.set(w, walk.top),
      bands: walk.bands.set(w, band),
    }

  // Models `Budget::kept_free`.
  pure def keptFree(st: str -> State, hand: str -> bool, rn: str -> int, walk: Walk): int =
    val unplaced = givers(st, hand).exclude(walk.placed).exclude(walk.guarded).exclude(walk.displaced)
    least(unplaced.fold(walk.left, (left, g) => minus(left, runningCurve(rn, g))))

  pure def take(walk: Walk, w: str, band: int): Walk =
    val starts = fitsIn(walk.free, waitingCurve(w))
    {
      ...walk,
      left: minus(walk.left, waitingCurve(w)),
      free: if (starts) minus(walk.free, waitingCurve(w)) else walk.free,
      started: if (starts) walk.started.union(Set(w)) else walk.started,
      top: if (walk.top > band) walk.top else band,
    }

  // Models `admit_agent`.
  pure def startAgent(walk: Walk, w: str): Walk =
    { ...walk, started: walk.started.union(Set(w)) }

  // Models `admit`.
  pure def claimBuild(st: str -> State, hand: str -> bool, rn: str -> int, walk: Walk, w: str, band: int): Walk =
    val runsFor = lengthOf.get(w)
    val booked = walk.head
    val endsFirst = booked.after >= 0 and runsFor <= booked.after
    val beside = booked.after >= 0 and peakOf(w) <= booked.spare
    if (booked.after != NoBooking and not(endsFirst or beside)) walk
    else
      val guarded = guard(st, hand, rn, walk, runsFor)
      if (fitsIn(guarded.left, waitingCurve(w)))
        val taken = take(guarded, w, band)
        val passedHead = if (booked.after == NoBooking) taken
          else if (endsFirst) { ...taken, passedFirst: taken.passedFirst.union(Set(w)) }
          else { ...taken, head: { ...booked, spare: booked.spare - peakOf(w) } }
        if (taken.started.contains(w)) passedHead
        else if (booked.after == NoBooking)
          { ...passedHead, head: { after: 0, spare: least(passedHead.left) } }
        else passedHead
      else if (booked.after == NoBooking)
        { ...walk, head: booking(st, rn, peakOf(w), keptFree(st, hand, rn, walk)) }
      else walk

  pure def walkBand(st: str -> State, hand: str -> bool, rn: str -> int, bf: str -> bool, walk: Walk, band: int): Walk =
    val inBand = Ranked.select(w => bandNow(rn, bf, w) == band)
    val placed = inBand.foldl(walk, (acc, w) =>
      if (givers(st, hand).contains(w)) placeGiver(rn, acc, w, band) else acc)
    inBand.foldl(placed, (acc, w) =>
      if (st.get(w) != Queued) acc
      else if (isBuild(w)) claimBuild(st, hand, rn, acc, w, band)
      else startAgent(acc, w))

  pure def target(st: str -> State, hand: str -> bool, rn: str -> int, bf: str -> bool): Walk =
    val free = freeAhead(st, rn)
    val held = givers(st, hand).fold(free, (left, w) => plus(left, runningCurve(rn, w)))
    val empty = {
      left: held,
      overrun: if (least(free) < 0) -least(free) else 0,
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
    }
    Bands.foldl(empty, (walk, band) => walkBand(st, hand, rn, bf, walk, band))

  pure def fits(st: str -> State, rn: str -> int): bool = Steps.forall(t => freeAhead(st, rn).get(t) >= 0)

  action init = {
    nondet st = Works.setOfMaps(Set(Queued, Running, Done)).oneOf()
    all {
      fits(st, Works.mapBy(w => 0)),
      state' = st,
      ran' = Works.mapBy(w => 0),
      backfilled' = Works.mapBy(w => false),
      cause' = Works.mapBy(w => 0),
      placedIn' = Works.mapBy(w => 0),
      started' = Set(),
      displacedNow' = Set(),
      passed' = false,
      byHand' = Works.mapBy(w => false),
    }
  }

  // Models `admit`, `give_memory_back`, `mark_backfilled`.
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
      displacedNow' = walk.displaced,
      passed' = true,
      byHand' = byHand,
    }
  }

  action tick = all {
    ran' = Works.mapBy(w =>
      if (state.get(w) == Running and ran.get(w) < MaxRan) ran.get(w) + 1 else ran.get(w)
    ),
    state' = state,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = byHand,
  }

  action giveBack(w: str): bool = all {
    state.get(w) == Giving,
    state' = state.set(w, Queued),
    ran' = ran,
    backfilled' = backfilled.set(w, false),
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = byHand.set(w, false),
  }

  action finish(w: str): bool = all {
    holding(state, w),
    state' = state.set(w, Done),
    ran' = ran,
    backfilled' = backfilled.set(w, false),
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = byHand.set(w, false),
  }

  action arrive(w: str): bool = all {
    state.get(w) == Done,
    state' = state.set(w, Queued),
    ran' = ran,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = byHand,
  }

  // Models `start_oneshot`, `admit_now`.
  action startByHand(w: str): bool = all {
    state.get(w) == Queued,
    kindOf.get(w) == Gives,
    isBuild(w),
    fitsIn(freeAhead(state, ran), waitingCurve(w)),
    state' = state.set(w, Running),
    ran' = ran.set(w, 0),
    backfilled' = backfilled.set(w, false),
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = byHand.set(w, true),
  }

  // Models `admit_running`.
  action restart = all {
    state' = state,
    ran' = ran,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = Works.mapBy(w => false),
  }

  action step = {
    nondet w = Works.oneOf()
    any { pass, tick, giveBack(w), finish(w), arrive(w), startByHand(w), restart }
  }

  val buildsWithinMemory =
    Works.filter(isBuild).fold(0, (sum, w) => sum + ahead(state, ran, w, 0)) <= Memory

  val buildsStartWithinMemory =
    started.exists(isBuild) implies
      Works.exclude(started.filter(a => not(isBuild(a))))
        .fold(0, (sum, w) => sum + ahead(state, ran, w, 0)) <= Memory

  val onlyHigherBandsDisplace =
    Works.forall(w => state.get(w) == Giving implies cause.get(w) > placedIn.get(w))

  val keepersKeepTheirMemory =
    Works.forall(w => kindOf.get(w) == Keeps implies state.get(w) != Giving)

  val agentsWaitForNoMemory =
    passed implies Agents.forall(a => state.get(a) != Queued)

  val agentsDisplaceNothing =
    displacedNow != Set() implies Works.exists(w => isBuild(w)
      and (state.get(w) == Queued or started.contains(w)))

  val handStartsKeepTheirMemory =
    Works.forall(w => byHand.get(w) implies state.get(w) == Running)

  val invariants = buildsWithinMemory and buildsStartWithinMemory and onlyHigherBandsDisplace
    and keepersKeepTheirMemory and agentsWaitForNoMemory and agentsDisplaceNothing
    and handStartsKeepTheirMemory

  action startFrom(st: str -> State, rn: str -> int): bool = all {
    state' = st,
    ran' = rn,
    backfilled' = backfilled,
    cause' = cause,
    placedIn' = placedIn,
    started' = Set(),
    displacedNow' = Set(),
    passed' = false,
    byHand' = byHand,
  }

  pure val fresh = Works.mapBy(w => 0)

  run aHigherRankedJobTakesALowerRankedBuildsMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Done, "test" -> Done, "build" -> Running, "agent" -> Done), fresh))
      .then(pass)
      .then(all { assert(state.get("build") == Giving and state.get("job") == Queued), giveBack("build") })
      .then(pass)
      .expect(state.get("job") == Running and state.get("build") == Queued and invariants)

  run aBuildPassesAClaimThatLeavesRoomBesideItTest =
    init
      .then(startFrom(
        Map("job" -> Done, "lint" -> Queued, "test" -> Queued, "build" -> Running, "agent" -> Done),
        fresh.set("build", 1),
      ))
      .then(pass)
      .expect(state.get("build") == Giving and state.get("lint") == Queued
        and state.get("test") == Running and invariants)

  run workOfOneBandNeverTakesMemoryTest =
    init
      .then(startFrom(Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Done, "agent" -> Done), fresh))
      .then(pass)
      .expect(state.get("lint") == Running and state.get("job") == Queued and invariants)

  run aRunNearItsEndIsNotPausedTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Done, "test" -> Done, "build" -> Running, "agent" -> Done),
        fresh.set("build", 5),
      ))
      .then(pass)
      .expect(state.get("build") == Running and state.get("job") == Queued and invariants)

  run aShortBuildAndAnAgentPassAWaitingJobTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Queued, "build" -> Done, "agent" -> Queued),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("test") == Running
        and state.get("agent") == Running and invariants)

  run aBuildStartsBesideARunningCommandsLightTailTest =
    init
      .then(startFrom(
        Map("job" -> Done, "lint" -> Running, "test" -> Done, "build" -> Queued, "agent" -> Done),
        fresh,
      ))
      .then(all { assert(peakOf("lint") + peakOf("build") > Memory), pass })
      .then(tick)
      .then(tick)
      .expect(state.get("build") == Running and invariants)

  run aShortBuildPassesABookingBehindAnOverdueBuildTest =
    init
      .then(startFrom(Map("job" -> Done, "lint" -> Done, "test" -> Done, "build" -> Queued, "agent" -> Done), fresh))
      .then(startByHand("build"))
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Done, "test" -> Queued, "build" -> Running, "agent" -> Done),
        fresh.set("build", 7),
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("test") == Running and invariants)

  run aLongBuildWaitsBehindTheBookingTest =
    init
      .then(startFrom(
        Map("job" -> Queued, "lint" -> Running, "test" -> Done, "build" -> Queued, "agent" -> Done),
        fresh,
      ))
      .then(pass)
      .expect(state.get("job") == Queued and state.get("build") == Queued and invariants)

  run anAgentStartsWithoutRoomAndDisplacesNothingTest =
    init
      .then(startFrom(
        Map("job" -> Running, "lint" -> Done, "test" -> Done, "build" -> Done, "agent" -> Queued),
        fresh,
      ))
      .then(all { assert(not(fitsIn(freeAhead(state, ran), waitingCurve("agent")))), pass })
      .expect(state.get("agent") == Running and state.get("job") == Running
        and displacedNow == Set() and invariants)

  run aBuildStartedByHandKeepsItsMemoryUntilARestartTest =
    init
      .then(startFrom(Map("job" -> Done, "lint" -> Done, "test" -> Done, "build" -> Queued, "agent" -> Done), fresh))
      .then(startByHand("build"))
      .then(arrive("job"))
      .then(pass)
      .then(all { assert(state.get("build") == Running and state.get("job") == Queued), restart })
      .then(pass)
      .expect(state.get("build") == Giving and state.get("job") == Queued and invariants)
}
