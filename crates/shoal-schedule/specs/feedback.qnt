// The order of builds under the feedback policy of
// `crates/shoal-schedule/src/feedback.rs`: which build starts, gives way and
// goes on, while any number arrive, grow and share a lock. Each round
// decides, lets the builds run on, and then carries the decision out, so a
// build grows once more before it gives way. Tokens only slow growth, so
// the model leaves them out, and it lets the policy believe any growth. CPU
// holds a start back no longer than the builds that use it run, so it is
// left out too, as is memory outside Shoal, which only the user can free.
module feedback {
  type State = Ahead | Waiting | Running | Frozen | Finished | TooLarge

  type Build = {
    state: State,
    // How many steps it has done.
    at: int,
    // The most it held before a stop, 0 before any.
    held: int,
    // Whether the kernel killed it for memory at its last start.
    killed: bool,
    swapped: int,
    // How many rounds the lock has kept it from going on.
    idle: int,
    // How many rounds it has been frozen.
    frozenFor: int,
  }

  type Action = Nothing | Start(int) | Thaw(int) | Freeze(int) | Swap(int) | Stop(int) | Fail(int)

  pure val Memory = 6
  pure val SwapSpace = 4

  // The order: the lower number goes first, whenever it arrived.
  pure val Builds = 0.to(3)
  pure val Steps = 3

  // The rounds without progress of the first after which it counts as
  // stalled.
  pure val Response = 2

  // The rounds after which a frozen build may time out, so it stops.
  pure val PauseLimit = 4

  // More rounds than the first ever goes without progress: each other build
  // may have to stop or thaw, one a round, with a response after each.
  pure val Patience = 40

  var builds: int -> Build
  // What each build holds in each of its steps.
  var memory: int -> List[int]
  // The step in which each build holds the lock, or -1.
  var locks: int -> int
  // How far each build may grow in one round, as the policy believes.
  var believed: int
  // The rounds until the last action shows. A start needs none, since the
  // policy leaves room for the growth it believes in.
  var settling: int
  var last: Action
  // The first in the order as the last action was decided.
  var led: int
  // Whether the kernel kills builds before Shoal acts on them.
  var kernelFirst: bool
  // The first build that has not ended, the furthest step it reached as the
  // first, and for how many rounds it has gone no further.
  var first: int
  var furthest: int
  var stuck: int

  pure def max(a: int, b: int): int = if (a > b) a else b
  pure def min(a: int, b: int): int = if (a < b) a else b

  pure def present(b: Build): bool = b.state == Running or b.state == Frozen
  pure def ended(b: Build): bool = b.state == Finished or b.state == TooLarge

  pure def uses(bs: int -> Build, mem: int -> List[int], i: int): int =
    if (present(bs.get(i))) mem.get(i)[bs.get(i).at] - bs.get(i).swapped else 0

  pure def inUse(bs: int -> Build, mem: int -> List[int]): int =
    Builds.fold(0, (sum, i) => sum + uses(bs, mem, i))

  pure def swapUsed(bs: int -> Build): int = Builds.fold(0, (sum, i) => sum + bs.get(i).swapped)

  // -1 where no build qualifies.
  pure def firstOf(ids: Set[int]): int =
    if (ids == Set()) -1 else ids.fold(99, (a, b) => min(a, b))
  pure def lastOf(ids: Set[int]): int = ids.fold(-1, (a, b) => max(a, b))

  // What a running build held before it last stopped and does not hold yet,
  // which it takes again.
  pure def owed(bs: int -> Build, mem: int -> List[int], i: int): int =
    if (present(bs.get(i))) max(bs.get(i).held - mem.get(i)[bs.get(i).at], 0) else 0

  pure def owedTo(bs: int -> Build, mem: int -> List[int], ids: Set[int]): int =
    ids.fold(0, (sum, i) => sum + owed(bs, mem, i))

  // The first in the order.
  pure def leading(bs: int -> Build): int =
    firstOf(Builds.filter(i => bs.get(i).state != Ahead and not(ended(bs.get(i)))))

  pure def holdsLock(bs: int -> Build, lk: int -> int, i: int): bool =
    present(bs.get(i)) and lk.get(i) == bs.get(i).at

  // `for_a_stalled_first`: the first runs and makes no progress.
  pure def stalled(bs: int -> Build): bool =
    val lead = leading(bs)
    lead >= 0 and bs.get(lead).state == Running and bs.get(lead).idle > Response

  // `free_from`: move the last to swap where that covers `bytes`, else stop
  // the last that holds RAM. Where none does, the last in swap stops, unless
  // swap takes the excess and no stalled first may wait for its lock.
  pure def free(bs: int -> Build, mem: int -> List[int], giving: Set[int], bytes: int, keep: bool): Action =
    val resident = giving.filter(i => uses(bs, mem, i) > 0)
    val victim = if (resident == Set()) lastOf(giving) else lastOf(resident)
    if (giving == Set()) Nothing
    else if (not(keep) and SwapSpace - swapUsed(bs) >= bytes and resident == Set()) Nothing
    else if (not(keep) and SwapSpace - swapUsed(bs) >= bytes)
      val moved = lastOf(resident)
      if (bs.get(moved).state == Running) Freeze(moved) else Swap(moved)
    else Stop(victim)

  // `frozen_too_long`: the builds other than the first that do.
  pure def frozenTooLong(bs: int -> Build): Set[int] =
    Builds.filter(i => i != leading(bs) and bs.get(i).state == Frozen and bs.get(i).frozenFor >= PauseLimit)

  // `decide`.
  pure def decide(bs: int -> Build, mem: int -> List[int], growth: int, settles: bool): Action =
    val here = Builds.filter(i => present(bs.get(i)))
    val lead = leading(bs)
    val behind = here.exclude(Set(lead))
    val running = here.filter(i => bs.get(i).state == Running)
    val frozen = here.filter(i => bs.get(i).state == Frozen)
    val over = inUse(bs, mem) - Memory
    val reserve = if (running.size() > 0) growth + owedTo(bs, mem, running) else 0
    if (frozenTooLong(bs) != Set()) Stop(firstOf(frozenTooLong(bs)))
    else if (over > 0) {
      val freed = free(bs, mem, behind, over, stalled(bs))
      if (freed != Nothing) freed
      else if (over > SwapSpace - swapUsed(bs)) Fail(lead)
      else if (bs.get(lead).state == Frozen) Thaw(lead)
      else Nothing
    } else if (settles) Nothing
    else if (stalled(bs) and frozen != Set()) {
      val fits = frozen.filter(i => bs.get(i).swapped + max(growth, owed(bs, mem, i)) <= Memory - inUse(bs, mem) - owedTo(bs, mem, running))
      if (fits != Set()) Thaw(firstOf(fits)) else Stop(lastOf(frozen))
    } else if (not(stalled(bs)) and inUse(bs, mem) + reserve > Memory
        and behind.intersect(running) != Set()) {
      Freeze(lastOf(behind.intersect(running)))
    } else advance(bs, mem, growth)

  // `starting::next`: the first in the order that may go on. Only the very
  // first takes its room from the work behind it, since one band is
  // modelled.
  pure def advance(bs: int -> Build, mem: int -> List[int], growth: int): Action =
    val here = Builds.filter(i => present(bs.get(i)))
    val waits = Builds.filter(i => bs.get(i).state == Waiting or bs.get(i).state == Frozen)
    val lead = leading(bs)
    pure def needs(i: int): int =
      if (bs.get(i).state == Frozen) bs.get(i).swapped + max(growth, owed(bs, mem, i)) else max(bs.get(i).held, growth)
    // Whether the kernel would kill it as at its last start.
    pure def killedAgain(i: int): bool =
      bs.get(i).killed and bs.get(i).state == Waiting
        and inUse(bs, mem) + bs.get(i).held > Memory + SwapSpace - swapUsed(bs)
    pure def goOn(i: int): Action =
      if (bs.get(i).state == Frozen) Thaw(i)
      else if (here == Set() and killedAgain(i)) Fail(i)
      else Start(i)
    val running = here.filter(i => bs.get(i).state == Running)
    val room = Memory - inUse(bs, mem) - owedTo(bs, mem, running)
    val may = waits.filter(i => needs(i) <= room or here.exclude(Set(i)) == Set())
    if (waits.contains(lead) and here.exclude(Set(lead)) != Set() and killedAgain(lead))
      if (bs.get(lead).held > Memory + SwapSpace) Fail(lead) else Stop(lastOf(here.exclude(Set(lead))))
    else if (waits.contains(lead) and not(may.contains(lead))) {
      val giving = here.exclude(Set(lead))
      val could = giving.fold(0, (sum, i) => sum + uses(bs, mem, i))
      if (could == 0) goOn(lead)
      else free(bs, mem, giving, min(could, needs(lead) - room), false)
    } else if (may == Set()) Nothing
    else goOn(firstOf(may))

  // One round of running: every running build that no lock keeps does a
  // step, one after another in the order.
  pure def runOn(bs: int -> Build, lk: int -> int): int -> Build =
    Builds.fold(bs, (now, i) =>
      val b = now.get(i)
      val blocked = lk.get(i) == b.at + 1
        and Builds.exists(j => j != i and holdsLock(now, lk, j))
      if (b.state == Frozen) now.set(i, { ...b, frozenFor: min(b.frozenFor + 1, PauseLimit) })
      else if (b.state != Running) now
      else if (b.swapped > 0) now.set(i, { ...b, swapped: b.swapped - 1, idle: 0 })
      else if (blocked) now.set(i, { ...b, idle: min(b.idle + 1, Response + 1) })
      else if (b.at + 1 == Steps) now.set(i, { ...b, state: Finished, idle: 0 })
      else now.set(i, { ...b, at: b.at + 1, idle: 0 }))

  // The kernel kills the running build that holds the most once memory and
  // swap are both full, before Shoal can act on it.
  pure def killed(bs: int -> Build, mem: int -> List[int]): int -> Build =
    val running = Builds.filter(i => bs.get(i).state == Running)
    val holds = Builds.fold(0, (sum, i) => sum + uses(bs, mem, i) + bs.get(i).swapped)
    if (holds <= Memory + SwapSpace or running == Set()) bs
    else
      val largest = firstOf(running.filter(i => running.forall(j => uses(bs, mem, i) >= uses(bs, mem, j))))
      val stops = carryOut(bs, mem, Stop(largest))
      stops.set(largest, { ...stops.get(largest), killed: true })

  pure def carryOut(bs: int -> Build, mem: int -> List[int], act: Action): int -> Build =
    match act {
      | Nothing => bs
      | Start(i) => bs.set(i, { ...bs.get(i), state: Running, at: 0, idle: 0 })
      | Thaw(i) => bs.set(i, { ...bs.get(i), state: Running, idle: 0 })
      | Freeze(i) => if (ended(bs.get(i))) bs else bs.set(i, { ...bs.get(i), state: Frozen, idle: 0, frozenFor: 0 })
      | Swap(i) =>
          val moved = min(uses(bs, mem, i), SwapSpace - swapUsed(bs))
          bs.set(i, { ...bs.get(i), swapped: bs.get(i).swapped + moved })
      | Stop(i) =>
          if (ended(bs.get(i))) bs
          else bs.set(i, { ...bs.get(i), state: Waiting, killed: false, at: 0, swapped: 0, idle: 0,
            held: max(bs.get(i).held, 0.to(bs.get(i).at).fold(0, (most, s) => max(most, mem.get(i)[s]))) })
      | Fail(i) => if (ended(bs.get(i))) bs else bs.set(i, { ...bs.get(i), state: TooLarge, swapped: 0 })
    }

  // What is left of an action on a build that ended or was killed first.
  pure def onlyWhatStands(bs: int -> Build, act: Action): Action =
    match act {
      | Thaw(i) => if (present(bs.get(i))) act else Nothing
      | Freeze(i) => if (present(bs.get(i))) act else Nothing
      | Stop(i) => if (present(bs.get(i))) act else Nothing
      | Fail(i) => if (ended(bs.get(i))) Nothing else act
      | _ => act
    }

  pure val New: Build = { state: Ahead, at: 0, held: 0, killed: false, swapped: 0, idle: 0, frozenFor: 0 }

  action init = {
    nondet sizes = Builds.setOfMaps(tuples(1.to(11), 1.to(11), 1.to(11))).oneOf()
    nondet lock = Builds.setOfMaps((-1).to(Steps - 1)).oneOf()
    nondet belief = 0.to(4).oneOf()
    nondet kernel = Set(true, false).oneOf()
    all {
      builds' = Builds.mapBy(_ => New),
      memory' = Builds.mapBy(i => [sizes.get(i)._1, sizes.get(i)._2, sizes.get(i)._3]),
      locks' = lock,
      believed' = belief,
      settling' = 0,
      last' = Nothing,
      led' = -1,
      kernelFirst' = kernel,
      first' = -1,
      furthest' = 0,
      stuck' = 0,
    }
  }

  // A round, before which the builds `arriving` join the queue.
  action round(arriving: Set[int]): bool =
    val joined = builds.keys().mapBy(i =>
      if (arriving.contains(i) and builds.get(i).state == Ahead) { ...builds.get(i), state: Waiting }
      else builds.get(i))
    val act = decide(joined, memory, believed, settling > 0)
    val grown = runOn(joined, locks)
    val left = if (kernelFirst) killed(grown, memory) else grown
    val ran = carryOut(left, memory, onlyWhatStands(left, act))
    val lead = leading(ran)
    val same = lead == first and lead >= 0
    val progressed = not(same) or ran.get(lead).at > furthest
    all {
      builds' = ran,
      memory' = memory,
      locks' = locks,
      believed' = believed,
      settling' = match act {
        | Nothing => max(settling - 1, 0)
        | Start(_) => max(settling - 1, 0)
        | _ => 1
      },
      last' = act,
      led' = leading(joined),
      kernelFirst' = kernelFirst,
      first' = lead,
      furthest' = if (lead < 0) 0 else if (same) max(furthest, ran.get(lead).at) else ran.get(lead).at,
      stuck' = if (progressed) 0 else stuck + 1,
    }

  action step = {
    nondet arriving = Builds.powerset().oneOf()
    round(arriving)
  }

  // Nothing gets stuck: the first in the order goes on within a bounded
  // number of rounds, whatever arrives, holds the lock or was frozen. Then
  // the next one is first.
  val theFirstGoesOn = stuck < Patience

  // The first in the order never gives way.
  val theFirstNeverStops = match last {
    | Stop(i) => i != led
    | Freeze(i) => i != led
    | _ => true
  }

  // Only a build that passes the machine's memory alone, beside free swap,
  // fails.
  val onlyTooLargeBuildsFail = Builds.forall(i =>
    builds.get(i).state == TooLarge implies
      0.to(Steps - 1).exists(s => memory.get(i)[s] > Memory))

  val swapHolds = swapUsed(builds) <= SwapSpace

  val invariants = theFirstGoesOn and theFirstNeverStops and onlyTooLargeBuildsFail and swapHolds

  action startFrom(bs: int -> Build, mem: int -> List[int], lk: int -> int, kernel: bool): bool = all {
    builds' = bs,
    memory' = mem,
    locks' = lk,
    believed' = 0,
    settling' = 0,
    last' = Nothing,
    led' = -1,
    kernelFirst' = kernel,
    first' = leading(bs),
    furthest' = 0,
    stuck' = 0,
  }

  pure val Done: Build = { ...New, state: Finished }
  pure val NoLock = Builds.mapBy(_ => -1)

  // The first waits for a lock a frozen build holds. The frozen build goes
  // on, gives the lock back, and the first finishes.
  run theFirstFinishesPastALockAFrozenBuildHoldsTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Running }, 1 -> { ...New, state: Frozen, at: 1 }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [2, 2, 2] else [2, 2, 2]),
        Map(0 -> 1, 1 -> 1, 2 -> -1, 3 -> -1),
        false,
      ))
      .then(12.reps(_ => round(Set())))
      .expect(builds.get(0).state == Finished and builds.get(1).state == Finished and invariants)

  // A frozen build without room to go on stops and lets the lock go.
  run aFrozenBuildWithoutRoomStopsForAStalledFirstTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Running }, 1 -> { ...New, state: Frozen, at: 1, swapped: 4 }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [5, 5, 5] else [5, 5, 5]),
        Map(0 -> 1, 1 -> 1, 2 -> -1, 3 -> -1),
        false,
      ))
      .then(4.reps(_ => round(Set())))
      .expect(last == Stop(1) and builds.get(1).state == Waiting and invariants)

  // A build frozen behind a long first stops at the limit, starts over and
  // finishes.
  run aBuildFrozenForTooLongStopsAndFinishesLaterTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Running }, 1 -> { ...New, state: Frozen, at: 1, frozenFor: PauseLimit }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [5, 5, 5] else [2, 2, 2]),
        NoLock,
        false,
      ))
      .then(round(Set()))
      .expect(last == Stop(1) and builds.get(1).state == Waiting and invariants)
      .then(12.reps(_ => round(Set())))
      .expect(builds.get(0).state == Finished and builds.get(1).state == Finished and invariants)

  run aBuildTooLargeAloneFailsAndTheNextRunsTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Waiting }, 1 -> { ...New, state: Waiting }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [11, 11, 11] else [2, 2, 2]),
        NoLock,
        false,
      ))
      .then(12.reps(_ => round(Set())))
      .expect(builds.get(0).state == TooLarge and builds.get(1).state == Finished and invariants)

  // The kernel kills the first before Shoal sees how large it is.
  run aBuildTheKernelKillsForMoreThanTheMachineFailsTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Waiting }, 1 -> { ...New, state: Waiting }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [1, 11, 11] else [2, 2, 2]),
        NoLock,
        true,
      ))
      .then(12.reps(_ => round(Set())))
      .expect(builds.get(0).state == TooLarge and builds.get(1).state == Finished and invariants)

  // The kernel kills the first beside another build. While it grows again,
  // the other one leaves it the room.
  run aRestartedBuildKeepsTheRoomItHeldTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Running, at: 1 }, 1 -> { ...New, state: Running }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [1, 1, 9] else [1, 3, 3]),
        NoLock,
        true,
      ))
      .then(30.reps(_ => round(Set())))
      .expect(builds.get(0).state == Finished and builds.get(1).state == Finished and invariants)

  // The build behind gives way as the first grows, waits for what it held
  // and then finishes.
  run aStoppedBuildFinishesAfterTheFirstTest =
    init
      .then(startFrom(
        Map(0 -> { ...New, state: Running }, 1 -> { ...New, state: Running, at: 1, swapped: 0 }, 2 -> Done, 3 -> Done),
        Builds.mapBy(i => if (i == 0) [2, 6, 6] else [1, 6, 6]),
        NoLock,
        false,
      ))
      .then(round(Set()))
      .then(20.reps(_ => round(Set())))
      .expect(builds.get(0).state == Finished and builds.get(1).state == Finished and invariants)
}
