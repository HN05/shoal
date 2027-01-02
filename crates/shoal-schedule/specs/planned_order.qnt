// Models the order of `plan` in `crates/shoal-schedule/src/plan.rs`, with the
// passes of `PlannedStarts` in `crates/shoal-agents/src/queue/planned.rs`:
// which build may start ahead of which, while builds arrive, end, get stopped
// and ask again. A build holds one amount and nobody knows when it ends, so
// nothing is booked for later. An overdue build here waits for all that ran
// before it. `plan` has it wait for only as many as it needs, the largest
// first, so it lets fewer builds pass. `due_times.qnt` covers due times.
module planned_order {
  type State = Absent | Waiting | Starting | Running | Done

  type Build = {
    state: State,
    size: int,
    // The higher goes first.
    priority: int,
    arrived: int,
    // In how many passes it was held up, over all its tries.
    heldUp: int,
    // The builds whose end it waits for since it is overdue: those that ran
    // then, and those ahead of it in the order that started since.
    waitsFor: Set[int],
  }

  pure val Memory = 4
  pure val Builds = 0.to(4)
  // After how many passes that held it up a build is overdue.
  pure val PATIENCE = 2

  var builds: int -> Build
  var clock: int
  // Whether nothing happened since the last pass.
  var planned: bool

  pure def holds(b: Build): bool = b.state == Starting or b.state == Running
  pure def overdue(b: Build): bool = b.heldUp >= PATIENCE

  pure def ahead(bs: int -> Build, a: int, b: int): bool = {
    val x = bs.get(a)
    val y = bs.get(b)
    or {
      x.priority > y.priority,
      x.priority == y.priority and x.arrived < y.arrived,
    }
  }

  pure def held(bs: int -> Build, which: Set[int]): int =
    which.filter(i => holds(bs.get(i))).fold(0, (sum, i) => sum + bs.get(i).size)

  // What passed `entry` once it was overdue, which counts as staying for good.
  pure def passed(bs: int -> Build, entry: int): Set[int] =
    Builds.filter(i => holds(bs.get(i)) and not(bs.get(entry).waitsFor.contains(i)))

  // Whether `i` fits beside what holds memory, and beside each overdue build
  // ahead of it once what that one waits for has ended.
  pure def fits(bs: int -> Build, i: int): bool = and {
    held(bs, Builds) + bs.get(i).size <= Memory,
    Builds
      .filter(e => bs.get(e).state == Waiting and overdue(bs.get(e)) and ahead(bs, e, i))
      .forall(e => held(bs, passed(bs, e)) + bs.get(i).size + bs.get(e).size <= Memory),
  }

  pure def started(bs: int -> Build, i: int): int -> Build =
    bs.keys().mapBy(j => {
      val b = bs.get(j)
      if (j == i) { ...b, state: Starting, waitsFor: Set() }
      else if (b.state == Waiting and overdue(b) and ahead(bs, i, j))
        { ...b, waitsFor: b.waitsFor.union(Set(i)) }
      else b
    })

  pure def heldUp(bs: int -> Build, i: int): int -> Build = {
    val b = bs.get(i)
    val times = if (overdue(b)) b.heldUp else b.heldUp + 1
    val since = times >= PATIENCE and not(overdue(b))
    val running = Builds.filter(j => holds(bs.get(j)))
    bs.set(i, { ...b, heldUp: times, waitsFor: if (since) running else b.waitsFor })
  }

  pure def first(bs: int -> Build, left: Set[int]): int =
    left.filter(i => left.forall(j => j == i or ahead(bs, i, j))).fold(-1, (_, i) => i)

  pure def decide(bs: int -> Build): int -> Build =
    Builds.fold({ bs: bs, left: Builds.filter(i => bs.get(i).state == Waiting) }, (at, _) =>
      if (at.left == Set()) at
      else {
        val i = first(at.bs, at.left)
        val after = if (fits(at.bs, i)) started(at.bs, i) else heldUp(at.bs, i)
        { bs: after, left: at.left.exclude(Set(i)) }
      }
    ).bs

  action init = all {
    builds' = Builds.mapBy(_ => {
      state: Absent, size: 1, priority: 0, arrived: 0, heldUp: 0, waitsFor: Set(),
    }),
    clock' = 0,
    planned' = false,
  }

  action arrive(i: int, bytes: int, priority: int): bool = all {
    Set(Absent, Done).contains(builds.get(i).state),
    builds' = builds.set(i, {
      state: Waiting, size: bytes, priority: priority, arrived: clock, heldUp: 0, waitsFor: Set(),
    }),
    clock' = clock + 1,
    planned' = false,
  }

  action pass = all {
    builds' = decide(builds),
    clock' = clock,
    planned' = true,
  }

  // The readings count it from here on.
  action shows(i: int): bool = all {
    builds.get(i).state == Starting,
    builds' = builds.setBy(i, b => { ...b, state: Running }),
    clock' = clock,
    planned' = false,
  }

  // No build waits for the end of `i` any more.
  pure def gone(bs: int -> Build, i: int): int -> Build =
    bs.keys().mapBy(j => { ...bs.get(j), waitsFor: bs.get(j).waitsFor.exclude(Set(i)) })

  action end(i: int): bool = all {
    builds.get(i).state == Running,
    builds' = gone(builds, i).setBy(i, b => { ...b, state: Done }),
    clock' = clock,
    planned' = false,
  }

  // Protection stops it, or the daemon restarts before its start shows. It
  // asks again as the request it was, and waits for what started meanwhile.
  action retry(i: int): bool = all {
    holds(builds.get(i)),
    val others = Builds.filter(j => j != i and holds(builds.get(j)))
    builds' = gone(builds, i).setBy(i, b => { ...b, state: Waiting, waitsFor: others }),
    clock' = clock,
    planned' = false,
  }

  action step = {
    nondet i = Builds.oneOf()
    nondet bytes = 1.to(Memory).oneOf()
    nondet priority = 0.to(1).oneOf()
    any { arrive(i, bytes, priority), pass, pass, shows(i), end(i), retry(i) }
  }

  // Simultaneous starts share the room, and one that doesn't show yet counts.
  val neverOverfills = held(builds, Builds) <= Memory

  // Nothing later holds an overdue build up: while it waits, what it waited
  // for as it became overdue still runs, or work ahead of it does.
  val overdueStartsInTime = planned implies Builds.forall(i => {
    val b = builds.get(i)
    or {
      b.state != Waiting,
      not(overdue(b)),
      b.waitsFor.exists(j => holds(builds.get(j))),
      Builds.exists(j => and {
        builds.get(j).state == Waiting, overdue(builds.get(j)), ahead(builds, j, i),
      }),
    }
  })

  // No machine stays idle while a build waits.
  val neverIdle = (planned and Builds.exists(i => builds.get(i).state == Waiting)) implies
    Builds.exists(i => holds(builds.get(i)))

  val invariants = neverOverfills and overdueStartsInTime and neverIdle

  run aRetryKeepsItsPlaceTest =
    init
      .then(arrive(0, 4, 0))
      .then(arrive(1, 4, 0))
      .then(pass)
      .then(shows(0))
      .then(retry(0))
      .then(pass)
      .expect(builds.get(0).state == Starting and builds.get(1).state == Waiting)

  run aStreamOfSmallBuildsPassesAnOverdueOneOnlyBesideItTest =
    init
      .then(arrive(0, 2, 0))
      .then(pass)
      .then(arrive(1, 3, 0))
      .then(pass)
      .then(pass)
      .then(arrive(2, 1, 0))
      .then(arrive(3, 1, 0))
      .then(pass)
      .then(all {
        assert(builds.get(2).state == Starting and builds.get(3).state == Waiting),
        shows(0),
      })
      .then(end(0))
      .then(pass)
      .expect(builds.get(1).state == Starting and invariants)

  run workAheadOfAnOverdueBuildGoesFirstTest =
    init
      .then(arrive(0, 4, 0))
      .then(pass)
      .then(arrive(1, 4, 0))
      .then(pass)
      .then(pass)
      .then(arrive(2, 4, 1))
      .then(shows(0))
      .then(end(0))
      .then(pass)
      .expect(builds.get(2).state == Starting and builds.get(1).state == Waiting)
}
