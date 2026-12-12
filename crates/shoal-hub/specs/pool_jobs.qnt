// One forge CI job in the hub's pool, as docs/design/runner.md (The hub
// pools the jobs) describes it: the forge's state of the job, the pool's
// row with its space's number, and on each machine the job's entry and
// space, the claim's step and the job room its admission holds. Each action
// names the code it models: the hub's merge and records in
// `crates/shoal-hub/src/pool/jobs.rs`, its offers and bids in `offers.rs`
// and `bids.rs`, the claimer's steps in `worker.rs`, deciding as
// `decide.rs` and `jobs/decide.rs` do, admission in
// `crates/shoal-agents/src/queue/limits.rs`, and the runner's polls and
// claims in `crates/shoal-runner/src/jobs`.
//
// Every step that waits on another machine is an action of its own, so the
// simulator tries the hub going away and coming back between them.
module pool_jobs {
  pure val MACHINES = Set("m1", "m2")
  // No machine, and a runner that is none of Shoal's.
  pure val NONE = ""
  pure val OTHER = "other"
  // The jobs each machine's admission starts at once, as
  // `machine.max_jobs` or its memory allows.
  pure val MAX_JOBS = 1

  // What the forge says of the job: it waits for a runner, a runner took
  // it, or its run was cancelled.
  type Forge = Listed | Taken(str) | Cancelled

  // The pool's row of the job (`hub_pool` and `hub_pool_jobs`): none,
  // waiting, granted to a machine that has yet to queue it, or recorded by
  // the machine that queued it, which keeps the row while the forge lists
  // the job.
  type Row = NoRow | Waiting | Granted(str) | Recorded(str)

  // A machine's claim of the job (`claims::Step`), none without one: its
  // bid, its grant before it queued the job, the job it won and queued, or
  // the job it queued itself without the hub.
  type Step = NoClaim | Bidding | Claimed | Won | Queued

  // The job's entry on a machine: none, waiting in the queue, or admitted,
  // which starts the forge's runner.
  type Entry = NoEntry | InQueue | Admitted

  type State = {
    forge: Forge,
    row: Row,
    // The number of the space the pool keeps, 0 without a row.
    number: int,
    // The next number the hub's sequence gives.
    nextNumber: int,
    // Whether the hub answers the machines.
    hubUp: bool,
    entry: str -> Entry,
    // The number of each machine's space of the job, 0 without one.
    space: str -> int,
    step: str -> Step,
    // Whether each machine goes dark: it pauses, goes away, or announced a
    // sleep or a shutdown.
    dark: str -> bool,
    // Whether each machine's runner found the repository's permit pool
    // full.
    permitsFull: str -> bool,
    // The other jobs each machine runs, which its admission started.
    local: str -> int,
    // Whether the hub holds each machine's runner labels for the job's
    // repository, from its reports.
    reported: str -> bool,
    // The runners that started the job.
    started: Set[str],
    // The pool's revisions, which order reads and grants.
    clock: int,
    // When the hub recorded the row's claimer, as `PooledJob::recorded_at`.
    recordedAt: int,
    // When each machine's report in flight read the machine's claims, -1
    // without one, and whether the machine then held the job.
    readAt: str -> int,
    heldAtRead: str -> bool,
    // Whether `shoal queue start` had the hub grant each machine the job,
    // which it then starts whatever its limits.
    now: str -> bool,
    // The machines whose bid the job's bid window keeps (`bids::Window`),
    // which outlives the call that brought it, in the hub's memory.
    bids: Set[str],
  }

  var st: State

  action init = all {
    st' = {
      forge: Listed,
      row: NoRow,
      number: 0,
      nextNumber: 1,
      hubUp: true,
      entry: MACHINES.mapBy(m => NoEntry),
      space: MACHINES.mapBy(m => 0),
      step: MACHINES.mapBy(m => NoClaim),
      dark: MACHINES.mapBy(m => false),
      permitsFull: MACHINES.mapBy(m => false),
      local: MACHINES.mapBy(m => 0),
      reported: MACHINES.mapBy(m => false),
      started: Set(),
      clock: 0,
      recordedAt: -1,
      readAt: MACHINES.mapBy(m => -1),
      heldAtRead: MACHINES.mapBy(m => false),
      now: MACHINES.mapBy(m => false),
      bids: Set(),
    },
  }

  // Whether machine `m` queued the job itself, with no claim from the pool.
  def ownJob(m: str): bool =
    st.entry.get(m) != NoEntry and st.step.get(m) == NoClaim

  // Whether `m`'s claim holds job room for the job, apart from its entry:
  // from its bid until admission starts the job (`held_jobs`).
  def holdsRoom(s: State, m: str): bool =
    Set(Bidding, Claimed, Won).contains(s.step.get(m)) and s.entry.get(m) != Admitted

  // The jobs `m`'s admission counts: those it runs, the job if it started
  // it here, and the claim's held room.
  def jobsIn(s: State, m: str): int =
    s.local.get(m)
      + (if (s.entry.get(m) == Admitted) 1 else 0)
      + (if (holdsRoom(s, m)) 1 else 0)

  def hasRoom(m: str): bool = jobsIn(st, m) < MAX_JOBS

  def setEntry(s: State, m: str, entry: Entry, space: int): State = { ...s,
    entry: s.entry.set(m, entry),
    space: s.space.set(m, space),
  }

  // ---- The hub

  // A report of `m`'s poll that lists the job (`merge_report`): the hub
  // keeps the labels `m`'s runner polled for, and the pool adds the job, in
  // the space `m` queued it in if it did. A copy `m` queued itself stays its
  // claim, in its space, where the pool lacks the job or no machine claims
  // it; `m` drops its copy of a job another machine claims. One `m` admitted
  // stays its claim. A row `m` recorded before the report read its claims,
  // which it then held neither as an entry nor as a claim, waits again, as
  // when the reply that granted it never came. The code orders both by the
  // pool's revisions, the read by the latest one its machine heard of before
  // it polled.
  action reportListed(m: str): bool = all {
    st.hubUp,
    st.forge == Listed,
    st.readAt.get(m) >= 0,
    val lost = st.row == Recorded(m) and not(st.heldAtRead.get(m))
      and st.recordedAt < st.readAt.get(m)
    val own = ownJob(m)
    val admitted = st.entry.get(m) == Admitted
    val added = st.row == NoRow
    val keeps = own and (added or st.row == Waiting)
    val drops = own and not(admitted) and not(keeps)
    val number = if (keeps) st.space.get(m)
      else if (added) st.nextNumber
      else st.number
    val row = if (lost) Waiting
      else if (keeps) Recorded(m)
      else if (added) Waiting
      else st.row
    st' = { ...(if (drops) setEntry(st, m, NoEntry, 0) else st),
      row: row,
      number: number,
      nextNumber: if (added and not(own)) st.nextNumber + 1 else st.nextNumber,
      clock: st.clock + 1,
      recordedAt: if (keeps) st.clock else if (lost) -1 else st.recordedAt,
      readAt: st.readAt.set(m, -1),
      reported: st.reported.set(m, true),
    },
  }

  // A report of `m`'s poll that leaves the job out, as the forge no longer
  // lists it: the pool removes it with its space, which frees its number.
  action reportUnlisted(m: str): bool = all {
    st.hubUp,
    st.forge != Listed,
    st.row != NoRow,
    st' = { ...st, row: NoRow, number: 0 },
  }

  // The hub grants the job to one of its bidders (`arbitrate_job`), which
  // records its space.
  action grant(m: str): bool = all {
    st.hubUp,
    st.row == Waiting,
    st.step.get(m) == Bidding,
    st.bids.contains(m),
    st' = { ...st, row: Granted(m), step: st.step.set(m, Claimed), bids: Set() },
  }

  // `shoal queue start` has the hub grant the waiting job to `m`, whose
  // runner its reports say takes the job, whatever room `m` has
  // (`start_pooled_now`). Every bid for the job then loses.
  action startNow(m: str): bool = all {
    st.hubUp,
    st.row == Waiting,
    st.reported.get(m),
    Set(NoClaim, Bidding).contains(st.step.get(m)),
    st.entry.get(m) == NoEntry,
    st' = { ...st,
      row: Granted(m),
      step: st.step.set(m, Claimed),
      now: st.now.set(m, true),
      bids: Set(),
    },
  }

  action hubGoes = all {
    st.hubUp,
    st' = { ...st, hubUp: false, bids: Set() },
  }

  action hubComes = all {
    not(st.hubUp),
    st' = { ...st, hubUp: true },
  }

  // ---- The forge

  action otherRunnerTakes = all {
    st.forge == Listed,
    st' = { ...st, forge: Taken(OTHER) },
  }

  action runCancelled = all {
    st.forge == Listed,
    st' = { ...st, forge: Cancelled },
  }

  // ---- A machine

  // `m` reads its claims into its report (`report_jobs`), which may then
  // stay in flight past a timeout while `m` bids and confirms.
  action readReport(m: str): bool = all {
    st.readAt.get(m) < 0,
    st' = { ...st,
      clock: st.clock + 1,
      readAt: st.readAt.set(m, st.clock),
      heldAtRead: st.heldAtRead.set(m,
        st.entry.get(m) != NoEntry or st.step.get(m) != NoClaim),
    },
  }

  // A poll in no hub, or whose hub does not answer, queues the job here in
  // a space of its own (`queue_new_jobs`).
  action queueHere(m: str): bool = all {
    not(st.hubUp),
    st.forge == Listed,
    st.entry.get(m) == NoEntry,
    st.step.get(m) == NoClaim,
    st' = { ...setEntry(st, m, InQueue, st.nextNumber), nextNumber: st.nextNumber + 1 },
  }

  // A poll finds the forge no longer lists the job, which leaves the queue
  // here with its space (`forget_unlisted_jobs`).
  action forgetUnlisted(m: str): bool = all {
    st.forge != Listed,
    st.entry.get(m) == InQueue,
    st' = setEntry(st, m, NoEntry, 0),
  }

  // Once the hub answers its report, `m` records its claim of the copy it
  // queued itself, which the pool keeps as its claim (`keep_queued_claims`).
  action keepClaim(m: str): bool = all {
    ownJob(m),
    st.entry.get(m) == InQueue,
    st.row == Recorded(m),
    st' = { ...st, step: st.step.set(m, Queued) },
  }

  // `m`'s admission picks the job the hub offers it, which the hub offers
  // only once it holds `m`'s labels, and holds the job's room while `m` bids
  // for it (`hold_pooled`). A machine that goes dark or found its permits
  // full bids for nothing.
  action bid(m: str): bool = all {
    st.hubUp,
    st.row == Waiting,
    st.reported.get(m),
    not(st.dark.get(m)),
    not(st.permitsFull.get(m)),
    st.step.get(m) == NoClaim,
    st.entry.get(m) == NoEntry,
    hasRoom(m),
    st' = { ...st, step: st.step.set(m, Bidding), bids: st.bids.union(Set(m)) },
  }

  // The hub answers lost `m`'s kept bid for a job that waits no more, as
  // `m` bids again (`settled_bid`, `arbitrate_bids`).
  action answerLost(m: str): bool = all {
    st.hubUp,
    st.row != Waiting,
    st.bids.contains(m),
    st' = { ...st, bids: st.bids.exclude(Set(m)) },
  }

  // `m`'s bid loses, as the hub granted another machine or the job left the
  // pool, or never reached the hub, which frees its room (`drop_bid`): the
  // hub keeps no bid of `m` then.
  action loseBid(m: str): bool = all {
    st.step.get(m) == Bidding,
    or { not(st.hubUp), st.row != Waiting },
    not(st.bids.contains(m)),
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // `m` queues the job it won in the pool's space under its number, in the
  // room its claim holds (`queue_claimed_job`).
  action queueWon(m: str): bool = all {
    st.step.get(m) == Claimed,
    st.row == Granted(m),
    st' = { ...setEntry(st, m, InQueue, st.number), step: st.step.set(m, Won) },
  }

  // `m` confirms it queued the job, which keeps the row as its claim.
  action confirm(m: str): bool = all {
    st.hubUp,
    st.step.get(m) == Won,
    st.row == Granted(m),
    st' = { ...st, row: Recorded(m), clock: st.clock + 1, recordedAt: st.clock },
  }

  // Admission starts the job here, before the forge's runner takes it. A
  // won job starts in the room its claim held; any other needs room. A
  // claim stays until the runner launches (`Runner::claimed_job`).
  action admit(m: str): bool = all {
    st.forge == Listed,
    st.entry.get(m) == InQueue,
    not(st.dark.get(m)),
    not(st.permitsFull.get(m)),
    or { st.step.get(m) == Won, hasRoom(m) },
    st' = setEntry(st, m, Admitted, st.space.get(m)),
  }

  // `shoal queue start` starts the job it had the hub grant `m` once `m`
  // queued it, whatever the limits (`start_job_now`), unless admission
  // started it first.
  action startQueuedNow(m: str): bool = all {
    st.now.get(m),
    st.forge == Listed,
    st.entry.get(m) == InQueue,
    st' = setEntry(st, m, Admitted, st.space.get(m)),
  }

  // The start launches the forge's runner, which settles the claim: the
  // job stays on `m` from then on.
  action launch(m: str): bool = all {
    st.entry.get(m) == Admitted,
    st.step.get(m) != NoClaim,
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // The runner `m` launched takes the job from the forge, which gives it
  // to one runner.
  action runnerTakes(m: str): bool = all {
    st.forge == Listed,
    st.entry.get(m) == Admitted,
    st.step.get(m) == NoClaim,
    st' = { ...st, forge: Taken(m), started: st.started.union(Set(m)) },
  }

  // `m` gives back at once a job it claimed that waits here and cannot
  // start: it goes dark, or its permit pool filled between the grant and
  // the runner's claim. It gives back a job it queued itself as it waits,
  // since no bid held room for it. It takes the entry out here first
  // (`drop_claimed_job`).
  action dropClaimed(m: str): bool = all {
    Set(Claimed, Won, Queued).contains(st.step.get(m)),
    st.entry.get(m) == InQueue,
    or { st.dark.get(m), st.permitsFull.get(m), st.step.get(m) == Queued },
    st' = setEntry(st, m, NoEntry, 0),
  }

  // `m` gives the job back to the pool, which keeps its number, and
  // forgets its claim (`release_job`): one that left its queue, a bid or a
  // grant not queued yet as `m` goes dark, or a claim not queued yet whose
  // grant the hub no longer holds.
  action release(m: str): bool = all {
    st.hubUp,
    st.entry.get(m) == NoEntry,
    or {
      Set(Won, Queued).contains(st.step.get(m)),
      Set(Bidding, Claimed).contains(st.step.get(m)) and st.dark.get(m),
      st.step.get(m) == Claimed and st.row != Granted(m),
    },
    st' = { ...st,
      row: if (st.row == Recorded(m) or st.row == Granted(m)) Waiting else st.row,
      recordedAt: if (st.row == Recorded(m)) -1 else st.recordedAt,
      step: st.step.set(m, NoClaim),
      // Giving the claim back withdraws its bid (`record_unclaim`).
      bids: st.bids.exclude(Set(m)),
    },
  }

  action goDark(m: str): bool = all {
    not(st.dark.get(m)),
    st' = { ...st, dark: st.dark.set(m, true) },
  }

  // The runner finds the repository's permit pool full, as another job
  // took its last permit, or a permit frees.
  action permitsFill(m: str): bool = all {
    not(st.permitsFull.get(m)),
    st' = { ...st, permitsFull: st.permitsFull.set(m, true) },
  }

  action permitsFree(m: str): bool = all {
    st.permitsFull.get(m),
    st' = { ...st, permitsFull: st.permitsFull.set(m, false) },
  }

  // Admission starts another job of `m`'s own, in room no claim holds.
  action localStarts(m: str): bool = all {
    not(st.dark.get(m)),
    hasRoom(m),
    st' = { ...st, local: st.local.set(m, st.local.get(m) + 1) },
  }

  action localEnds(m: str): bool = all {
    st.local.get(m) > 0,
    st' = { ...st, local: st.local.set(m, st.local.get(m) - 1) },
  }

  // The job's start fails or is stopped here before its runner launches, as
  // its checkout fails or `shoal stop` stops it, which passes it over and
  // takes its entry out (`pass_over_claimed`). A claimed job's claim stays,
  // so the job goes back to the pool.
  action startEnds(m: str): bool = all {
    or {
      st.entry.get(m) == InQueue,
      st.entry.get(m) == Admitted and st.step.get(m) != NoClaim,
    },
    st' = setEntry(st, m, NoEntry, 0),
  }

  // The runner's job ends, and its workspace goes with its space.
  action jobEnds(m: str): bool = all {
    st.entry.get(m) == Admitted,
    st' = setEntry(st, m, NoEntry, 0),
  }

  action step = any {
    hubGoes,
    hubComes,
    otherRunnerTakes,
    runCancelled,
    nondet m = MACHINES.oneOf()
    any {
      readReport(m),
      reportListed(m),
      reportUnlisted(m),
      grant(m),
      startNow(m),
      queueHere(m),
      forgetUnlisted(m),
      keepClaim(m),
      bid(m),
      answerLost(m),
      loseBid(m),
      queueWon(m),
      confirm(m),
      admit(m),
      startQueuedNow(m),
      launch(m),
      runnerTakes(m),
      dropClaimed(m),
      release(m),
      goDark(m),
      permitsFill(m),
      permitsFree(m),
      localStarts(m),
      localEnds(m),
      startEnds(m),
      jobEnds(m),
    },
  }

  // ---- Invariants

  // The forge's runner takes the job on one machine at most.
  val startsOnce = st.started.size() <= 1

  // While the hub answers, the job waits in one queue at a time: the
  // pool's, or the one machine's that claimed it.
  val oneQueue = MACHINES.filter(m =>
    Set(Won, Queued).contains(st.step.get(m)) and st.entry.get(m) == InQueue
  ).size() <= 1

  // A job the pool lets any machine bid for waits in no machine's queue as
  // that machine's claim.
  val pooledWaitsNowhereElse = st.row == Waiting implies
    MACHINES.forall(m => not(Set(Won, Queued).contains(st.step.get(m)) and st.entry.get(m) != NoEntry))

  // A machine that queued a job it claimed keeps the pool's number for it.
  val claimKeepsTheNumber = MACHINES.forall(m =>
    (Set(Won, Queued).contains(st.step.get(m)) and st.entry.get(m) == InQueue and st.row != NoRow)
      implies st.space.get(m) == st.number)

  // The pool keeps a number for each row, and none without one.
  val rowHoldsANumber = (st.row == NoRow) iff (st.number == 0)

  // A machine holds a claimed job only while its admission had room for
  // it: the room its claim holds counts with its other jobs, within its
  // limit, unless `shoal queue start` asked for the job past it.
  val claimsHoldRoom = MACHINES.forall(m =>
    jobsIn(st, m) <= MAX_JOBS + (if (st.now.get(m)) 1 else 0))

  // Only a machine the hub holds labels of bids for the job.
  val bidsOnlyByReporters = MACHINES.forall(m =>
    st.step.get(m) == Bidding implies st.reported.get(m))

  // The job's bid window keeps a bid only of a machine whose claim still
  // bids, so a grant never goes to room the machine gave back.
  val keptBidsClaim = MACHINES.forall(m => st.bids.contains(m) implies st.step.get(m) == Bidding)

  val invariants = and {
    keptBidsClaim,
    startsOnce,
    oneQueue,
    pooledWaitsNowhereElse,
    claimKeepsTheNumber,
    rowHoldsANumber,
    claimsHoldRoom,
    bidsOnlyByReporters,
  }

  // ---- Scenarios

  // Two machines report one job, which the pool keeps once with one
  // number; both bid, and the one the hub grants runs it under that number
  // in the room its bid held.
  run aJobPoolsOnceAndRunsUnderItsNumberTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .expect(st.row == Waiting and st.number == 1)
      .then(bid("m1"))
      .then(bid("m2"))
      .then(grant("m2"))
      .then(loseBid("m1"))
      .then(queueWon("m2"))
      .then(confirm("m2"))
      .expect(st.space.get("m2") == 1 and st.entry.get("m1") == NoEntry)
      .then(admit("m2"))
      .then(launch("m2"))
      .then(runnerTakes("m2"))
      .expect(st.started == Set("m2") and invariants)

  // A machine whose runner never reported the job's repository gets no
  // offer of it.
  run aMachineThatNeverReportedBidsForNothingTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m2"))
      .fail()

  // A won job whose machine's admission then starts its own work keeps its
  // room: the local work takes none of it, and the job waits there without
  // going back.
  run aWonJobKeepsItsRoomTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(queueWon("m1"))
      .then(localStarts("m1"))
      .fail()

  // A machine that goes dark gives back the job it won, which waits in the
  // pool with its number for the other machine.
  run aDarkClaimerGivesTheJobBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(goDark("m1"))
      .then(dropClaimed("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and st.number == 1)
      .then(bid("m2"))
      .then(grant("m2"))
      .then(queueWon("m2"))
      .expect(st.space.get("m2") == 1 and invariants)

  // A machine that goes dark while it bids gives the job back before it
  // queues it.
  run aDarkBidderGivesTheGrantBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(goDark("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and st.step.get("m1") == NoClaim and invariants)

  // The permit pool fills between the grant and the runner's claim: the
  // machine gives the job back at once and bids no more while its permits
  // stay busy.
  run aPermitRaceGivesTheJobBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(queueWon("m1"))
      .then(permitsFill("m1"))
      .then(dropClaimed("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and invariants)
      .then(bid("m1"))
      .fail()

  // A won job stopped after admission, before its runner launches, keeps
  // its claim until the machine gives it back, and then waits in the pool
  // with its number.
  run aStoppedStartGivesTheJobBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(admit("m1"))
      .then(startEnds("m1"))
      .expect(st.step.get("m1") == Won and invariants)
      .then(release("m1"))
      .expect(st.row == Waiting and st.number == 1 and invariants)

  // A job another runner took leaves the pool with its number.
  run aJobAnotherRunnerTookLeavesThePoolTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(otherRunnerTakes)
      .then(reportUnlisted("m2"))
      .expect(st.row == NoRow and st.number == 0)

  // A job a machine queued while the hub was away goes to the pool with its
  // space and number once the hub answers, as that machine's claim. While
  // it waits there, the machine gives it back, so the machines bid for it.
  run aJobQueuedWithoutTheHubGoesToThePoolTest =
    init
      .then(hubGoes)
      .then(queueHere("m1"))
      .then(hubComes)
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .expect(st.row == Recorded("m1") and st.number == 1 and st.entry.get("m1") == InQueue)
      .then(keepClaim("m1"))
      .then(dropClaimed("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and st.number == 1 and invariants)
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(bid("m2"))
      .then(grant("m2"))
      .then(queueWon("m2"))
      .expect(st.space.get("m2") == 1 and invariants)

  // A grant whose job leaves the pool before its machine queued it frees
  // the room its claim held.
  run aGrantWhoseJobLeftFreesItsRoomTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(runCancelled)
      .then(reportUnlisted("m1"))
      .then(release("m1"))
      .expect(st.step.get("m1") == NoClaim and jobsIn(st, "m1") == 0 and invariants)

  // A job a machine queued while the hub was away, whose report's reply
  // never came, keeps no claim there; once its start fails, the machine's
  // next report gives it back to the pool.
  run aGrantALostReplyLeftWaitsAgainTest =
    init
      .then(hubGoes)
      .then(queueHere("m1"))
      .then(hubComes)
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(startEnds("m1"))
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .expect(st.row == Waiting and st.number == 1 and invariants)

  // A copy a machine queued while the hub was away and admitted, which the
  // forge still lists, takes over the row the pool holds for another
  // machine to bid for, so no other machine wins it meanwhile.
  run anAdmittedCopyTakesOverAWaitingRowTest =
    init
      .then(hubGoes)
      .then(queueHere("m1"))
      .then(hubComes)
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(admit("m1"))
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .expect(st.row == Recorded("m1") and st.number == st.space.get("m1") and invariants)

  // A report a timeout left in flight, which read the machine's claims
  // before it won the job, leaves the grant the machine recorded since.
  run aReportReadBeforeAGrantLeavesItTest =
    init
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(reportListed("m1"))
      .expect(st.row == Recorded("m1") and invariants)

  // `shoal queue start` has the hub grant the job to a machine whose room
  // its own jobs fill, over another machine's bid, and starts it there past
  // the limits once that machine queued it.
  run aJobStartedNowStartsPastTheLimitsTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(localStarts("m1"))
      .then(bid("m2"))
      .then(startNow("m1"))
      .then(loseBid("m2"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(startQueuedNow("m1"))
      .then(launch("m1"))
      .then(runnerTakes("m1"))
      .expect(st.started == Set("m1") and jobsIn(st, "m1") == 2 and invariants)

  // Admission starts a job `shoal queue start` asked for before the
  // command does, and the runner takes it over; the job started as asked.
  run aJobAdmissionStartsFirstStartsOnceTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(startNow("m1"))
      .then(queueWon("m1"))
      .then(admit("m1"))
      .then(launch("m1"))
      .then(runnerTakes("m1"))
      .expect(st.started == Set("m1") and invariants)

  // A bidder that goes dark gives its claim back, which withdraws its bid,
  // so the window grants the job to a machine that still bids.
  run aBidGivenBackLeavesTheWindowTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(bid("m1"))
      .then(goDark("m1"))
      .then(release("m1"))
      .expect(not(st.bids.contains("m1")) and st.step.get("m1") == NoClaim)
      .then(bid("m2"))
      .then(grant("m2"))
      .expect(st.row == Granted("m2") and invariants)
}
