// Work that takes turns at exclusive caches, as docs/design/queue.md
// (Exclusive caches) describes it. `eligible` and `grant` in
// `crates/shoal-schedule/src/exclusive.rs` decide it. Work claims every cache
// it needs as it is admitted, or none, and its claims outlive the daemon until
// its processes are proven gone. `warm` is the warming that fills the cache
// `release`, which a consumer with patience awaits.
module exclusive_caches {
  type Phase = Queued | Admitted | Gone
  type Work = {
    needs: Set[str],
    phase: Phase,
    // Whether its processes may still write.
    writes: bool,
    // Whether it still awaits the warming of `release`.
    patient: bool,
  }

  pure val CACHES = Set("docs", "release")
  pure val WARMING = "warm"
  // In rank order. Speculative warming ranks last.
  pure val RANKED = ["patient", "publish", "both", "warm"]
  pure val WORK = Set("patient", "publish", "both", "warm")

  var work: str -> Work
  // The holder of each cache, "" where it is free.
  var claims: str -> str

  def queued(name: str): bool = work.get(name).phase == Queued
  // The warming is awaited while it waits or runs.
  val warming: bool = work.get(WARMING).phase != Gone
  def awaitsWarming(name: str): bool = and {
    name != WARMING, queued(name), work.get(name).patient, warming,
  }
  // An awaited warming goes at the place of the first work that awaits it.
  val order: List[str] =
    RANKED.foldl([], (placed, name) =>
      if (awaitsWarming(name) and not(placed.select(other => other == WARMING).length() > 0))
        placed.append(WARMING).append(name)
      else if (placed.select(other => other == name).length() > 0) placed
      else placed.append(name))

  // What work ahead of `name` waits to claim. Work held back for its warming
  // claims nothing, so the warming it awaits may take the cache.
  def wantedAhead(name: str): Set[str] =
    order.foldl({ caches: Set(), found: false }, (ahead, other) =>
      if (ahead.found or other == name) { ...ahead, found: true }
      else if (queued(other) and not(awaitsWarming(other)))
        { ...ahead, caches: ahead.caches.union(work.get(other).needs) }
      else ahead).caches

  def startable(name: str): bool = and {
    queued(name),
    not(awaitsWarming(name)),
    work.get(name).needs.forall(cache => and {
      claims.get(cache) == "",
      not(cache.in(wantedAhead(name))),
    }),
  }

  action init = {
    nondet patience = Bool.oneOf()
    nondet present = WORK.powerset().oneOf()
    all {
      work' = WORK.mapBy(name => {
        needs:
          if (name == "both") CACHES
          else Set("release"),
        phase: if (name.in(present)) Queued else Gone,
        writes: false,
        patient: name == "patient" and patience,
      }),
      claims' = CACHES.mapBy(_ => ""),
    }
  }

  action admit(name: str): bool = all {
    startable(name),
    work' = work.setBy(name, entry => { ...entry, phase: Admitted, writes: true }),
    claims' = CACHES.mapBy(cache =>
      if (cache.in(work.get(name).needs)) name else claims.get(cache)),
  }

  // `shoal queue start` skips the limits, the order and patience, never a
  // claim.
  action startAtOnce(name: str): bool = all {
    queued(name),
    work.get(name).needs.forall(cache => claims.get(cache) == ""),
    work' = work.setBy(name, entry => { ...entry, phase: Admitted, writes: true }),
    claims' = CACHES.mapBy(cache =>
      if (cache.in(work.get(name).needs)) name else claims.get(cache)),
  }

  action cancel(name: str): bool = all {
    queued(name),
    work' = work.setBy(name, entry => { ...entry, phase: Gone }),
    claims' = claims,
  }

  // Its admission ends, as when its wrapper hangs up. Its processes may go on.
  action endAdmission(name: str): bool = all {
    work.get(name).phase == Admitted,
    work' = work.setBy(name, entry => { ...entry, phase: Gone }),
    claims' = claims,
  }

  action processesEnd(name: str): bool = all {
    work.get(name).writes,
    work' = work.setBy(name, entry => { ...entry, writes: false }),
    claims' = claims,
  }

  // Only once its admission ended and its processes are proven gone.
  action release(name: str): bool = all {
    CACHES.exists(cache => claims.get(cache) == name),
    work.get(name).phase == Gone, not(work.get(name).writes),
    claims' = CACHES.mapBy(cache => if (claims.get(cache) == name) "" else claims.get(cache)),
    work' = work,
  }

  action patienceEnds(name: str): bool = all {
    queued(name), work.get(name).patient,
    work' = work.setBy(name, entry => { ...entry, patient: false }),
    claims' = claims,
  }

  // Waiting one-shot work goes with the daemon. Admitted work reconnects or
  // is gone, and its stored claim stays either way.
  action restart = {
    nondet lost = WORK.powerset().oneOf()
    all {
      work' = work.keys().mapBy(name =>
        if (work.get(name).phase == Queued or name.in(lost)) { ...work.get(name), phase: Gone }
        else work.get(name)),
      claims' = claims,
    }
  }

  action step = {
    nondet name = WORK.oneOf()
    any {
      admit(name), startAtOnce(name), cancel(name), endAdmission(name),
      processesEnd(name), release(name), patienceEnds(name), restart,
    }
  }

  // No two writers, and none without its claim.
  val writersHoldTheirCaches = WORK.forall(name =>
    work.get(name).writes implies
      work.get(name).needs.forall(cache => claims.get(cache) == name))
  val heldWhole = WORK.forall(name =>
    CACHES.exists(cache => claims.get(cache) == name) implies
      work.get(name).needs.forall(cache => claims.get(cache) == name))
  // Waiting work holds nothing, so it blocks no one.
  val waitingHoldsNothing = CACHES.forall(cache =>
    claims.get(cache) == "" or not(queued(claims.get(cache))))
  // With every cache free, some waiting work can start.
  val neverStuck =
    (CACHES.forall(cache => claims.get(cache) == "") and WORK.exists(name => queued(name)))
      implies WORK.exists(name => startable(name))

  val invariants = and {
    writersHoldTheirCaches, heldWhole, waitingHoldsNothing, neverStuck,
  }

  action start(patient: bool, present: Set[str]): bool = all {
    work' = WORK.mapBy(name => {
      needs: if (name == "both") CACHES else Set("release"),
      phase: if (name.in(present)) Queued else Gone,
      writes: false,
      patient: name == "patient" and patient,
    }),
    claims' = CACHES.mapBy(_ => ""),
  }

  // The warming a consumer awaits goes ahead of a later consumer that awaits
  // nothing, then the consumer, then the later one.
  run awaitedWarmingGoesFirstTest =
    start(true, Set("patient", "publish", "warm"))
      .then(all { assert(not(startable("patient")) and not(startable("publish"))), admit("warm") })
      .then(endAdmission("warm")).then(processesEnd("warm")).then(release("warm"))
      .then(all { assert(not(startable("publish"))), admit("patient") })
      .then(endAdmission("patient")).then(processesEnd("patient")).then(release("patient"))
      .then(admit("publish"))

  // Work that awaits nothing takes a free cache ahead of queued warming.
  run releaseGoesAheadOfSpeculativeWarmingTest =
    start(false, Set("publish", "warm"))
      .then(all { assert(not(startable("warm"))), admit("publish") })
      .expect(not(startable("warm")))

  run endedPatienceLeavesTheWarmingBehindTest =
    start(true, Set("patient", "publish", "warm"))
      .then(patienceEnds("patient"))
      .expect(startable("patient") and not(startable("warm")) and not(startable("publish")))

  run aRestartKeepsTheClaimOfLiveWritersTest =
    start(false, Set("publish"))
      .then(admit("publish"))
      .then(all {
        work' = work.setBy("publish", entry => { ...entry, phase: Gone }),
        claims' = claims,
      })
      .expect(claims.get("release") == "publish")
      .then(processesEnd("publish"))
      .then(release("publish"))
      .expect(claims.get("release") == "")
}
