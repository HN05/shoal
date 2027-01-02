// The actions model the hub's merge and records in
// `crates/shoal-hub/src/pool/jobs.rs`, its offers and bids in `offers.rs`
// and `bids.rs`, the claimer's steps in `worker.rs`, deciding as
// `decide.rs` and `jobs/decide.rs` do, admission in
// `crates/shoal-agents/src/queue/limits.rs`, and the runner's polls and
// claims in `crates/shoal-runner/src/jobs`.
module pool_jobs {
  pure val MACHINES = Set("m1", "m2")
  pure val NONE = ""
  pure val OTHER = "other"
  pure val MAX_JOBS = 1

  type Forge = Listed | Taken(str) | Cancelled

  // Models `hub_pool`, `hub_pool_jobs`.
  type Row = NoRow | Waiting | Granted(str) | Recorded(str)

  // Models `claims::Step`.
  type Step = NoClaim | Bidding | Expired | Claimed | Won | Queued

  type Entry = NoEntry | InQueue | Admitted

  type State = {
    forge: Forge,
    row: Row,
    number: int,
    nextNumber: int,
    hubUp: bool,
    entry: str -> Entry,
    space: str -> int,
    step: str -> Step,
    dark: str -> bool,
    permitsFull: str -> bool,
    local: str -> int,
    reported: str -> bool,
    started: Set[str],
    clock: int,
    // Models `PooledJob::recorded_at`.
    recordedAt: int,
    readAt: str -> int,
    heldAtRead: str -> bool,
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

  def ownJob(m: str): bool =
    st.entry.get(m) != NoEntry and st.step.get(m) == NoClaim

  // Models `held_jobs`.
  def holdsRoom(s: State, m: str): bool =
    Set(Bidding, Claimed, Won).contains(s.step.get(m)) and s.entry.get(m) != Admitted

  def jobsIn(s: State, m: str): int =
    s.local.get(m)
      + (if (s.entry.get(m) == Admitted) 1 else 0)
      + (if (holdsRoom(s, m)) 1 else 0)

  def hasRoom(m: str): bool = jobsIn(st, m) < MAX_JOBS

  def setEntry(s: State, m: str, entry: Entry, space: int): State = { ...s,
    entry: s.entry.set(m, entry),
    space: s.space.set(m, space),
  }


  // Models `merge_report`.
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

  action reportUnlisted(m: str): bool = all {
    st.hubUp,
    st.forge != Listed,
    st.row != NoRow,
    st' = { ...st, row: NoRow, number: 0 },
  }

  // Models `arbitrate_job`.
  action grant(m: str): bool = all {
    st.hubUp,
    st.row == Waiting,
    st.bids.contains(m),
    st' = { ...st, row: Granted(m), bids: Set() },
  }

  // Models `AfterBid::Win`: the answer comes while the bid holds room.
  action hearWon(m: str): bool = all {
    st.hubUp,
    st.row == Granted(m),
    st.step.get(m) == Bidding,
    st' = { ...st, step: st.step.set(m, Claimed) },
  }

  // Models `claims::expire`: the answer did not come in three seconds, or
  // the daemon restarted.
  action expire(m: str): bool = all {
    st.step.get(m) == Bidding,
    st' = { ...st, step: st.step.set(m, Expired) },
  }

  // Models `record_granted` reading a grant whose claim is gone: the job
  // started here before the hub heard so, or its start ended.
  action rereadGrant(m: str): bool = all {
    st.hubUp,
    st.row == Granted(m),
    st.step.get(m) == NoClaim,
    st.entry.get(m) != InQueue,
    st' = if (st.entry.get(m) == Admitted)
      { ...st, row: Recorded(m), clock: st.clock + 1, recordedAt: st.clock }
    else { ...st, step: st.step.set(m, Expired) },
  }

  // Models `admit_late`.
  action admitLate(m: str): bool = all {
    st.hubUp,
    st.row == Granted(m),
    st.step.get(m) == Expired,
    not(st.dark.get(m)),
    not(st.permitsFull.get(m)),
    hasRoom(m),
    st' = { ...st, step: st.step.set(m, Claimed) },
  }

  // Models `start_pooled_now`.
  action startNow(m: str): bool = all {
    st.hubUp,
    st.row == Waiting,
    st.reported.get(m),
    Set(NoClaim, Bidding, Expired).contains(st.step.get(m)),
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


  action otherRunnerTakes = all {
    st.forge == Listed,
    st' = { ...st, forge: Taken(OTHER) },
  }

  action runCancelled = all {
    st.forge == Listed,
    st' = { ...st, forge: Cancelled },
  }


  // Models `report_jobs`.
  action readReport(m: str): bool = all {
    st.readAt.get(m) < 0,
    st' = { ...st,
      clock: st.clock + 1,
      readAt: st.readAt.set(m, st.clock),
      heldAtRead: st.heldAtRead.set(m,
        st.entry.get(m) != NoEntry or st.step.get(m) != NoClaim),
    },
  }

  // Models `queue_new_jobs`.
  action queueHere(m: str): bool = all {
    not(st.hubUp),
    st.forge == Listed,
    st.entry.get(m) == NoEntry,
    st.step.get(m) == NoClaim,
    st' = { ...setEntry(st, m, InQueue, st.nextNumber), nextNumber: st.nextNumber + 1 },
  }

  // Models `forget_unlisted_jobs`.
  action forgetUnlisted(m: str): bool = all {
    st.forge != Listed,
    st.entry.get(m) == InQueue,
    st' = setEntry(st, m, NoEntry, 0),
  }

  // Models `keep_queued_claims`.
  action keepClaim(m: str): bool = all {
    ownJob(m),
    st.entry.get(m) == InQueue,
    st.row == Recorded(m),
    st' = { ...st, step: st.step.set(m, Queued) },
  }

  // Models `hold_pooled`.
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

  // Models `arbitrate_bids` losing the bids for a job that waits no more or
  // whose window closed without an eligible one, and `record_withdrawal`.
  action answerLost(m: str): bool = all {
    st.hubUp,
    st.bids.contains(m),
    st' = { ...st, bids: st.bids.exclude(Set(m)) },
  }

  // Models `claims::lose`.
  action loseBid(m: str): bool = all {
    st.hubUp,
    Set(Bidding, Expired).contains(st.step.get(m)),
    st.row != Granted(m),
    not(st.bids.contains(m)),
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // Models `queue_claimed_job`.
  action queueWon(m: str): bool = all {
    st.step.get(m) == Claimed,
    st.row == Granted(m),
    st' = { ...setEntry(st, m, InQueue, st.number), step: st.step.set(m, Won) },
  }

  action confirm(m: str): bool = all {
    st.hubUp,
    st.step.get(m) == Won,
    st.row == Granted(m),
    st' = { ...st, row: Recorded(m), clock: st.clock + 1, recordedAt: st.clock },
  }

  // Models `Runner::claimed_job`.
  action admit(m: str): bool = all {
    st.forge == Listed,
    st.entry.get(m) == InQueue,
    not(st.dark.get(m)),
    not(st.permitsFull.get(m)),
    or { st.step.get(m) == Won, hasRoom(m) },
    st' = setEntry(st, m, Admitted, st.space.get(m)),
  }

  // Models `start_job_now`.
  action startQueuedNow(m: str): bool = all {
    st.now.get(m),
    st.forge == Listed,
    st.entry.get(m) == InQueue,
    st' = setEntry(st, m, Admitted, st.space.get(m)),
  }

  action launch(m: str): bool = all {
    st.entry.get(m) == Admitted,
    st.step.get(m) != NoClaim,
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  action runnerTakes(m: str): bool = all {
    st.forge == Listed,
    st.entry.get(m) == Admitted,
    st.step.get(m) == NoClaim,
    st' = { ...st, forge: Taken(m), started: st.started.union(Set(m)) },
  }

  // Models `drop_claimed_job`.
  action dropClaimed(m: str): bool = all {
    Set(Claimed, Won, Queued).contains(st.step.get(m)),
    st.entry.get(m) == InQueue,
    or { st.dark.get(m), st.permitsFull.get(m), st.step.get(m) == Queued },
    st' = setEntry(st, m, NoEntry, 0),
  }

  // Models `return_task`.
  action release(m: str): bool = all {
    st.hubUp,
    st.entry.get(m) == NoEntry,
    or {
      Set(Won, Queued).contains(st.step.get(m)),
      Set(Bidding, Expired, Claimed).contains(st.step.get(m)) and st.dark.get(m),
      st.step.get(m) == Expired and st.row == Granted(m),
      st.step.get(m) == Claimed and st.row != Granted(m),
    },
    st' = { ...st,
      row: if (st.row == Recorded(m) or st.row == Granted(m)) Waiting else st.row,
      recordedAt: if (st.row == Recorded(m)) -1 else st.recordedAt,
      step: st.step.set(m, NoClaim),
      // Models `record_return`, which withdraws the claim's bid.
      bids: st.bids.exclude(Set(m)),
    },
  }

  action goDark(m: str): bool = all {
    not(st.dark.get(m)),
    st' = { ...st, dark: st.dark.set(m, true) },
  }

  action permitsFill(m: str): bool = all {
    not(st.permitsFull.get(m)),
    st' = { ...st, permitsFull: st.permitsFull.set(m, true) },
  }

  action permitsFree(m: str): bool = all {
    st.permitsFull.get(m),
    st' = { ...st, permitsFull: st.permitsFull.set(m, false) },
  }

  action localStarts(m: str): bool = all {
    not(st.dark.get(m)),
    hasRoom(m),
    st' = { ...st, local: st.local.set(m, st.local.get(m) + 1) },
  }

  action localEnds(m: str): bool = all {
    st.local.get(m) > 0,
    st' = { ...st, local: st.local.set(m, st.local.get(m) - 1) },
  }

  // Models `pass_over_claimed`.
  action startEnds(m: str): bool = all {
    or {
      st.entry.get(m) == InQueue,
      st.entry.get(m) == Admitted and st.step.get(m) != NoClaim,
    },
    st' = setEntry(st, m, NoEntry, 0),
  }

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
      hearWon(m),
      expire(m),
      rereadGrant(m),
      admitLate(m),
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


  val startsOnce = st.started.size() <= 1

  val oneQueue = MACHINES.filter(m =>
    Set(Won, Queued).contains(st.step.get(m)) and st.entry.get(m) == InQueue
  ).size() <= 1

  val pooledWaitsNowhereElse = st.row == Waiting implies
    MACHINES.forall(m => not(Set(Won, Queued).contains(st.step.get(m)) and st.entry.get(m) != NoEntry))

  val claimKeepsTheNumber = MACHINES.forall(m =>
    (Set(Won, Queued).contains(st.step.get(m)) and st.entry.get(m) == InQueue and st.row != NoRow)
      implies st.space.get(m) == st.number)

  val rowHoldsANumber = (st.row == NoRow) iff (st.number == 0)

  val claimsHoldRoom = MACHINES.forall(m =>
    jobsIn(st, m) <= MAX_JOBS + (if (st.now.get(m)) 1 else 0))

  val bidsOnlyByReporters = MACHINES.forall(m =>
    Set(Bidding, Expired).contains(st.step.get(m)) implies st.reported.get(m))

  // The window keeps a bid only of a machine whose claim waits for its
  // outcome, so no bid the machine settled wins.
  val keptBidsClaim = MACHINES.forall(m =>
    st.bids.contains(m) implies Set(Bidding, Expired).contains(st.step.get(m)))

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
      .then(hearWon("m2"))
      .then(loseBid("m1"))
      .then(queueWon("m2"))
      .then(confirm("m2"))
      .expect(st.space.get("m2") == 1 and st.entry.get("m1") == NoEntry)
      .then(admit("m2"))
      .then(launch("m2"))
      .then(runnerTakes("m2"))
      .expect(st.started == Set("m2") and invariants)

  run aMachineThatNeverReportedBidsForNothingTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m2"))
      .fail()

  run aWonJobKeepsItsRoomTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(queueWon("m1"))
      .then(localStarts("m1"))
      .fail()

  run aDarkClaimerGivesTheJobBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(goDark("m1"))
      .then(dropClaimed("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and st.number == 1)
      .then(bid("m2"))
      .then(grant("m2"))
      .then(hearWon("m2"))
      .then(queueWon("m2"))
      .expect(st.space.get("m2") == 1 and invariants)

  run aDarkBidderGivesTheGrantBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(goDark("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and st.step.get("m1") == NoClaim and invariants)

  run aPermitRaceGivesTheJobBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(queueWon("m1"))
      .then(permitsFill("m1"))
      .then(dropClaimed("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and invariants)
      .then(bid("m1"))
      .fail()

  run aStoppedStartGivesTheJobBackTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(admit("m1"))
      .then(startEnds("m1"))
      .expect(st.step.get("m1") == Won and invariants)
      .then(release("m1"))
      .expect(st.row == Waiting and st.number == 1 and invariants)

  run aJobAnotherRunnerTookLeavesThePoolTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(otherRunnerTakes)
      .then(reportUnlisted("m2"))
      .expect(st.row == NoRow and st.number == 0)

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
      .then(hearWon("m2"))
      .then(queueWon("m2"))
      .expect(st.space.get("m2") == 1 and invariants)

  run aGrantWhoseJobLeftFreesItsRoomTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(runCancelled)
      .then(reportUnlisted("m1"))
      .then(release("m1"))
      .expect(st.step.get("m1") == NoClaim and jobsIn(st, "m1") == 0 and invariants)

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

  run aReportReadBeforeAGrantLeavesItTest =
    init
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(reportListed("m1"))
      .expect(st.row == Recorded("m1") and invariants)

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
      .then(hearWon("m2"))
      .expect(st.row == Granted("m2") and invariants)

  run aBidKeepsItsRoomFromLocalWorkTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(localStarts("m1"))
      .fail()

  run anExpiredBidLeavesItsRoomToLocalWorkTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(hubGoes)
      .then(expire("m1"))
      .then(localStarts("m1"))
      .expect(jobsIn(st, "m1") == 1 and st.step.get("m1") == Expired and invariants)
      .then(hubComes)
      .then(loseBid("m1"))
      .expect(st.row == Waiting and st.step.get("m1") == NoClaim)

  run aGrantAtExpiryCannotTakeOverTheBidTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(expire("m1"))
      .then(hearWon("m1"))
      .fail()

  run aLostWinningReplyStartsTheJobOnceTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(expire("m1"))
      .expect(jobsIn(st, "m1") == 0)
      .then(admitLate("m1"))
      .then(queueWon("m1"))
      .then(confirm("m1"))
      .then(admit("m1"))
      .then(launch("m1"))
      .then(runnerTakes("m1"))
      .expect(st.started == Set("m1") and invariants)

  run aStartedJobWhoseConfirmationWasLostStaysTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(hearWon("m1"))
      .then(queueWon("m1"))
      .then(admit("m1"))
      .then(launch("m1"))
      .expect(st.row == Granted("m1") and not(hasRoom("m1")))
      .then(rereadGrant("m1"))
      .expect(st.row == Recorded("m1") and st.entry.get("m1") == Admitted and invariants)

  run aLateWinTakesNoRoomLocalWorkHoldsTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(expire("m1"))
      .then(localStarts("m1"))
      .then(admitLate("m1"))
      .fail()

  run aReturnedLateWinKeepsItsNumberTest =
    init
      .then(readReport("m1"))
      .then(reportListed("m1"))
      .then(readReport("m2"))
      .then(reportListed("m2"))
      .then(bid("m1"))
      .then(grant("m1"))
      .then(expire("m1"))
      .then(localStarts("m1"))
      .then(release("m1"))
      .expect(st.row == Waiting and st.number == 1)
      .then(bid("m2"))
      .then(grant("m2"))
      .then(hearWon("m2"))
      .then(queueWon("m2"))
      .expect(st.space.get("m2") == 1 and invariants)
}
