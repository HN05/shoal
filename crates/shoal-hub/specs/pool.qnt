// The actions model `crates/shoal-hub/src/pool`: the hub's records in
// `records.rs` and the claimer's steps in `worker.rs`, deciding as
// `decide.rs` does.
module pool {
  pure val MACHINES = Set("m1", "m2")
  pure val CALLER = "caller"
  pure val NONE = ""
  pure val DEST = "dest"
  pure val UNHEARD = -1
  pure val HUB = "hub"
  // A claim of no bid, or a grant to none, as where the user asked for it.
  pure val NO_BID = 0

  // Models `hub_pool`.
  type Row = NoRow | Waiting | Stopped | Granted(str)

  // Models `claims::Step`.
  type Step = NoClaim | Bidding | Expired | Claimed | Returning | Recorded

  // A bid of a machine, on its way to the hub or in the start's window
  // (`window::Joining`).
  type Bid = { machine: str, id: int, revision: int, link: int }

  // A machine's word that it gives the grant for one of its bids back.
  type Return = { machine: str, bid: int }

  type Launch = NoLaunch | Queued | Admitted

  type Written = { has: bool, holds: bool, heard: int }

  type Report = NoReport | HeldRead(Written) | Sent(Written)

  // Models `PooledTask::follows`.
  type Source = NoSource | SourcePooled | SourceOn(str) | SourceGone

  type State = {
    row: Row,
    // The row is a space's that left its machine (Hand-over): no caller
    // sent it, and its winner imports the space rather than records it.
    handover: bool,
    blocked: bool,
    blockerRevision: int,
    bidRevision: str -> int,
    // Models `pooled_readiness`.
    clearedOn: Set[str],
    source: Source,
    receipts: Set[str],
    // Models `keep_number_for_claim`.
    keptFor: str,
    // Models `space_claims`.
    claimFor: str,
    claimedIn: int,
    // Models `hub_revisions`.
    revision: int,
    owed: str,
    heard: str -> int,
    report: str -> Report,
    removalRecord: str -> bool,
    listedOn: Set[str],
    step: str -> Step,
    space: str -> bool,
    launch: str -> Launch,
    paused: str -> bool,
    // Models `kept_here`.
    kept: str -> bool,
    assigned: bool,
    owners: Set[str],
    callerSending: bool,
    cancelled: bool,
    // Models `give_up_grant`.
    refused: bool,
    // The space handed over stayed on the machine it left, and its row went.
    stayed: bool,
    ended: bool,
    endedUnrecorded: bool,
    moved: bool,
    local: str -> bool,
    // The link each machine is on, counting the links it opened.
    link: str -> int,
    // The hub withdrew the bids of each machine's links below this one, as
    // it saw them end.
    endSeen: str -> int,
    // How many bids the machines made, which numbers each.
    made: int,
    // The bid each machine's claim names (`Claimed::bid`).
    attempt: str -> int,
    // The bid the row's grant names (`Granted::bid`).
    grantBid: int,
    // The bids on their way to the hub.
    calls: Set[Bid],
    // The bids the start's window keeps (`bids::Window`).
    window: Set[Bid],
    // The bids their machines withdrew.
    withdrawn: Set[int],
    // The returned grants on their way to the hub, which may come late.
    returns: Set[Return],
    lapsed: str -> bool,
    waitingHere: Set[str],
    startedNow: bool,
    // Models `pool::imports`: the space is there, its agents not yet queued.
    importing: str -> bool,
  }

  var st: State

  def entering(blocked: bool, source: Source, handover: bool): State = {
    row: Waiting,
    handover: handover,
    blocked: blocked,
    blockerRevision: 0,
    bidRevision: MACHINES.mapBy(_ => UNHEARD),
    clearedOn: Set(),
    source: source,
    receipts: if (handover) Set() else Set(CALLER),
    keptFor: NONE,
    claimFor: NONE,
    claimedIn: 0,
    revision: 0,
    owed: NONE,
    heard: MACHINES.mapBy(_ => UNHEARD),
    report: MACHINES.mapBy(_ => NoReport),
    removalRecord: MACHINES.mapBy(_ => false),
    listedOn: Set(),
    step: MACHINES.mapBy(_ => NoClaim),
    space: MACHINES.mapBy(_ => false),
    launch: MACHINES.mapBy(_ => NoLaunch),
    paused: MACHINES.mapBy(_ => false),
    kept: MACHINES.mapBy(_ => false),
    assigned: not(handover),
    owners: if (handover) Set() else Set(HUB),
    callerSending: not(handover),
    cancelled: false,
    refused: false,
    stayed: false,
    ended: false,
    endedUnrecorded: false,
    moved: false,
    local: MACHINES.mapBy(_ => false),
    link: MACHINES.mapBy(_ => 0),
    endSeen: MACHINES.mapBy(_ => 0),
    made: 0,
    attempt: MACHINES.mapBy(_ => NO_BID),
    grantBid: NO_BID,
    calls: Set(),
    window: Set(),
    withdrawn: Set(),
    returns: Set(),
    lapsed: MACHINES.mapBy(_ => false),
    waitingHere: Set(),
    startedNow: false,
    importing: MACHINES.mapBy(_ => false),
  }

  action init = any {
    {
      nondet blocked = Set(true, false).oneOf()
      nondet source = Set(NoSource, SourcePooled, SourceOn("m1")).oneOf()
      st' = entering(blocked, source, false)
    },
    initHandover,
  }

  action initWith(blocked: bool, source: Source): bool = st' = entering(blocked, source, false)

  action initHandover = st' = entering(false, NoSource, true)

  action initFree = initWith(false, NoSource)

  def grantedTo(m: str): bool = st.row == Granted(m)

  def keepsBid(s: State, m: str): bool = s.window.exists(b => b.machine == m)

  // The grant goes to the bid the claim of `m` names.
  def grantedClaim(m: str): bool = grantedTo(m) and st.grantBid == st.attempt.get(m)

  // Models `PoolClaim::holds_slot`.
  def startHolds(s: State, m: str): bool = or {
    s.launch.get(m) == Admitted,
    s.step.get(m) == Bidding,
    s.step.get(m) == Claimed,
    s.step.get(m) == Recorded and s.launch.get(m) == Queued and not(s.lapsed.get(m)),
  }

  def used(s: State, m: str): int =
    (if (s.local.get(m)) 1 else 0) + (if (startHolds(s, m)) 1 else 0)

  def assignedOn(s: State, m: str): State =
    if (s.assigned) s else { ...s, assigned: true, owners: Set(m) }

  def unassignedOn(s: State, m: str): State =
    if (s.owners.contains(m)) { ...s, assigned: false, owners: s.owners.exclude(Set(m)) }
    else s

  def tookOn(s: State, m: str): bool = s.owners.contains(HUB) implies s.owners.contains(m)

  // ---- The hub (`records.rs`)

  // Models `assignees::confirmed`.
  def confirmed(s: State, m: str, recorded: bool): State =
    if (s.row != Granted(m)) s
    else { ...if (recorded) { ...s, owners: s.owners.exclude(Set(HUB)) } else unassignedOn(s, HUB),
      row: NoRow,
      receipts: s.receipts.exclude(Set(m)),
      keptFor: if (recorded) m else s.keptFor,
      owed: if (recorded) m else s.owed,
      claimFor: if (not(recorded) and s.claimFor == m) NONE else s.claimFor,
      claimedIn: if (recorded and s.claimFor == m) s.revision + 1 else s.claimedIn,
      revision: if (recorded) s.revision + 1 else s.revision,
    }

  // Models `records::apply`.
  def listed(s: State, m: str, r: Written): State =
    if (r.has) { ...s,
      listedOn: s.listedOn.union(Set(m)),
      claimFor: if (s.claimFor == m) NONE else s.claimFor,
      keptFor: if (s.keptFor == m) NONE else s.keptFor,
      owed: if (s.owed == m) NONE else s.owed,
    }
    else { ...s, listedOn: s.listedOn.exclude(Set(m)) }

  // Models `space_claims::abandoned`.
  def abandons(s: State, m: str, r: Written): bool = and {
    s.claimFor == m,
    not(r.has),
    not(r.holds),
    s.row != Granted(m),
    r.heard != UNHEARD,
    s.claimedIn < r.heard,
  }

  // Models `release_abandoned`.
  def released(s: State, m: str, r: Written): State =
    if (abandons(s, m, r))
      { ...s, claimFor: NONE, keptFor: if (s.keptFor == m) NONE else s.keptFor }
    else s

  // Models `decide::offers`, `decide::following_machine`.
  def copiesOn(s: State, m: str): bool = match s.source {
    | NoSource => true
    | SourcePooled => false
    | SourceOn(o) => o == m
    | SourceGone => true
  }

  // Models `hold_back_blocked`.
  def mayBid(s: State, m: str): bool = and {
    copiesOn(s, m),
    not(s.blocked) or s.clearedOn.contains(m),
  }

  // Models `pooled_readiness`.
  action clearBlockers(m: str): bool = all {
    st.blocked,
    not(st.clearedOn.contains(m)),
    st' = { ...st, clearedOn: st.clearedOn.union(Set(m)) },
  }

  action sourceClaimed(m: str): bool = all {
    st.source == SourcePooled,
    st' = { ...st, source: SourceOn(m) },
  }

  action sourceGone = all {
    st.source != NoSource,
    st.source != SourceGone,
    st' = { ...st, source: SourceGone },
  }

  def inPool(s: State): bool = s.row == Waiting or s.row == Stopped

  action editBlockers(waits: bool): bool = all {
    inPool(st),
    st' = { ...st, blocked: waits, blockerRevision: st.blockerRevision + 1, clearedOn: Set() },
  }

  action cancel = all {
    not(st.handover),
    inPool(st),
    st' = { ...unassignedOn(st, HUB), row: NoRow, cancelled: true },
  }

  // Models `commands::Command::Stop`.
  action stop = all {
    not(st.handover),
    st.row == Waiting,
    st' = { ...st, row: Stopped },
  }

  action resumeStopped = all {
    st.row == Stopped,
    st' = { ...st, row: Waiting },
  }

  // Models `records::claim_at`: the window answers every bid.
  // A hand-over's grant takes no directory claim: its import does.
  def granted(s: State, m: str, bid: int): State = {
    val won = { ...s, row: Granted(m), grantBid: bid, window: Set() }
    if (s.handover) won
    else { ...won, claimFor: m, claimedIn: s.revision + 1, revision: s.revision + 1 }
  }

  def currentBid(s: State, m: str): bool = and {
    s.step.get(m) == Bidding,
    s.bidRevision.get(m) == s.blockerRevision,
  }

  // Models `arbitrate_bids`.
  action grant(m: str): bool = all {
    st.row == Waiting,
    st.window.exists(b => b.machine == m and b.revision == st.blockerRevision),
    nondet b = st.window.filter(b => b.machine == m).oneOf()
    st' = granted(st, m, b.id),
  }

  // Models `arbitrate_bids` losing every bid: the start takes none, or its
  // window closed without an eligible one.
  action closeWindow = all {
    st.window != Set(),
    st' = { ...st, window: Set() },
  }

  // Models `start_pooled_now`.
  action startNow(m: str): bool = all {
    not(st.handover),
    st.row == Waiting,
    copiesOn(st, m),
    st' = { ...granted(st, m, NO_BID), startedNow: true },
  }

  // ---- A machine's reports (`reports.rs`)

  def written(r: Report): Written = match r {
    | HeldRead(w) => w
    | Sent(w) => w
    | NoReport => { has: false, holds: false, heard: UNHEARD }
  }

  def isHeldRead(r: Report): bool = match r { | HeldRead(_) => true | _ => false }
  def isSent(r: Report): bool = match r { | Sent(_) => true | _ => false }

  action readHeld(m: str): bool = all {
    st.report.get(m) == NoReport,
    val w = { has: false, holds: st.space.get(m) or st.removalRecord.get(m), heard: st.heard.get(m) }
    st' = { ...st, report: st.report.set(m, HeldRead(w)) },
  }

  action readSpaces(m: str): bool = all {
    isHeldRead(st.report.get(m)),
    val w = { ...written(st.report.get(m)), has: st.space.get(m) }
    st' = { ...st, report: st.report.set(m, Sent(w)) },
  }

  // Models `record_report`.
  action takeReport(m: str, answered: bool): bool = all {
    isSent(st.report.get(m)),
    val r = written(st.report.get(m))
    val taken = released(listed(st, m, r), m, r)
    st' = { ...taken,
      report: st.report.set(m, NoReport),
      revision: st.revision + 1,
      heard: st.heard.set(m, if (answered) st.revision + 1 else UNHEARD),
    },
  }

  // The machine finds its link dropped. A bid call that never `left` it is
  // one the hub never hears, so the claim goes. One that went without an
  // answer leaves the bid's outcome open.
  action dropLink(m: str, left: bool): bool = all {
    val bidding = st.step.get(m) == Bidding
    val unsent = bidding and not(left) and st.calls.exists(b => b.id == st.attempt.get(m))
    st' = { ...st,
      report: st.report.set(m, NoReport),
      heard: st.heard.set(m, UNHEARD),
      link: st.link.set(m, st.link.get(m) + 1),
      calls: if (unsent) st.calls.filter(b => b.id != st.attempt.get(m)) else st.calls,
      step: if (unsent) st.step.set(m, NoClaim)
        else if (bidding) st.step.set(m, Expired)
        else st.step,
    },
  }

  // Models `withdraw_link_bids`: the hub sees the machine's links end,
  // which may come after the machine found them dropped.
  action hubEndsLink(m: str): bool = all {
    st.endSeen.get(m) < st.link.get(m),
    st' = { ...st,
      endSeen: st.endSeen.set(m, st.link.get(m)),
      window: st.window.filter(b => b.machine != m or b.link >= st.link.get(m)),
    },
  }

  action restore(m: str): bool = all {
    st.removalRecord.get(m),
    not(st.space.get(m)),
    st.row == NoRow,
    st' = { ...st,
      space: st.space.set(m, true),
      removalRecord: st.removalRecord.set(m, false),
    },
  }

  action forgetRemoval(m: str): bool = all {
    st.removalRecord.get(m),
    st' = { ...st, removalRecord: st.removalRecord.set(m, false) },
  }

  // Models `sent_task`.
  action callerSent = all {
    st.callerSending,
    st' = { ...st, callerSending: false, receipts: st.receipts.exclude(Set(CALLER)) },
  }

  // ---- A claimer's bid (`pool::bidding`)

  // Models `Target::bid`: only free room takes a bid.
  action bid(m: str): bool = all {
    st.row == Waiting,
    mayBid(st, m),
    st.step.get(m) == NoClaim,
    not(st.paused.get(m)),
    used(st, m) == 0,
    val id = st.made + 1
    val made = { machine: m, id: id, revision: st.blockerRevision, link: st.link.get(m) }
    st' = { ...st,
      made: id,
      step: st.step.set(m, Bidding),
      attempt: st.attempt.set(m, id),
      bidRevision: st.bidRevision.set(m, st.blockerRevision),
      calls: st.calls.union(Set(made)),
    },
  }

  // Models `join_window`: a bid its machine withdrew, or from a link the
  // hub saw end, joins no window.
  action hubBid(m: str): bool = all {
    st.calls.exists(b => b.machine == m),
    nondet b = st.calls.filter(b => b.machine == m).oneOf()
    val joins = and {
      st.row == Waiting,
      b.link >= st.endSeen.get(m),
      not(st.withdrawn.contains(b.id)),
      b.revision == st.blockerRevision,
    }
    st' = { ...st,
      calls: st.calls.exclude(Set(b)),
      window: if (joins) st.window.filter(o => o.machine != m).union(Set(b)) else st.window,
    },
  }

  // Models `AfterBid::Lose`.
  action hearLost(m: str): bool = all {
    st.step.get(m) == Bidding,
    not(grantedTo(m)),
    st.calls.union(st.window).forall(b => b.id != st.attempt.get(m)),
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // Models `claims::expire`: the hold ends three seconds after it began,
  // whatever became of the call, and at once after a restart.
  action expire(m: str): bool = all {
    st.step.get(m) == Bidding,
    st' = { ...st, step: st.step.set(m, Expired) },
  }

  // Models `record_withdrawal`: the hub hears it over the machine's open
  // link. The machine hears `answered` that its bid lost.
  action withdraw(m: str, answered: bool): bool = all {
    st.step.get(m) == Expired,
    val id = st.attempt.get(m)
    st' = { ...st,
      endSeen: st.endSeen.set(m, st.link.get(m)),
      window: st.window.filter(b => b.id != id),
      withdrawn: st.withdrawn.union(Set(id)),
      step: if (answered and not(grantedTo(m))) st.step.set(m, NoClaim) else st.step,
    },
  }

  // Models `admit_late`: a win that came late takes free room again.
  action admitLate(m: str): bool = all {
    grantedClaim(m),
    st.step.get(m) == Expired,
    not(st.paused.get(m)),
    used(st, m) == 0,
    st' = { ...st, step: st.step.set(m, Claimed) },
  }

  // Models `return_task`.
  action giveBack(m: str): bool = all {
    not(st.handover),
    grantedClaim(m),
    st.step.get(m) == Expired,
    st' = { ...st,
      step: st.step.set(m, Returning),
      returns: st.returns.union(Set({ machine: m, bid: st.attempt.get(m) })),
    },
  }

  action giveBackAgain(m: str): bool = all {
    grantedClaim(m),
    st.step.get(m) == Returning,
    st' = { ...st, returns: st.returns.union(Set({ machine: m, bid: st.attempt.get(m) })) },
  }

  // Models `give_back`, which may hear one return `again`.
  action hubReturn(m: str, again: bool): bool = all {
    st.returns.exists(r => r.machine == m),
    nondet r = st.returns.filter(r => r.machine == m).oneOf()
    val ends = grantedTo(m) and st.grantBid == r.bid
    st' = { ...st,
      returns: if (again) st.returns else st.returns.exclude(Set(r)),
      row: if (ends) Waiting else st.row,
      claimFor: if (ends and st.claimFor == m) NONE else st.claimFor,
    },
  }

  action loseReturn(m: str): bool = all {
    st.returns.exists(r => r.machine == m),
    nondet r = st.returns.filter(r => r.machine == m).oneOf()
    st' = { ...st, returns: st.returns.exclude(Set(r)) },
  }

  action forgetReturned(m: str): bool = all {
    st.step.get(m) == Returning,
    not(grantedClaim(m)),
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // Models `Event::Refused`: a hand-over's winner has no room for it.
  action refuseHandover(m: str): bool = all {
    st.handover,
    grantedClaim(m),
    st.step.get(m) == Expired,
    st' = { ...st, step: st.step.set(m, NoClaim), row: Waiting },
  }

  action localStart(m: str): bool = all {
    not(st.local.get(m)),
    not(st.paused.get(m)),
    used(st, m) == 0,
    st' = { ...st, local: st.local.set(m, true) },
  }

  action localEnd(m: str): bool = all {
    st.local.get(m),
    st' = { ...st, local: st.local.set(m, false) },
  }

  // ---- A claimer recording its grant (`record_granted`)

  // Models `claims::grant`: a claim whose bid holds no room any more takes
  // the grant only through admission. The user's grant needs none.
  action recordClaim(m: str): bool = all {
    grantedTo(m),
    match st.step.get(m) {
      | NoClaim => true
      | Bidding => true
      | Expired => not(grantedClaim(m))
      | Returning => not(grantedClaim(m))
      | _ => false
    },
    val late = st.step.get(m) == NoClaim and st.grantBid != NO_BID
    st' = { ...st,
      step: st.step.set(m, if (late) Expired else Claimed),
      attempt: st.attempt.set(m, st.grantBid),
    },
  }

  // Models `Record::Run`.
  action runStart(m: str, whole: bool): bool = all {
    not(st.handover),
    grantedTo(m),
    st.step.get(m) == Claimed,
    not(st.space.get(m)),
    st' = { ...assignedOn(st, m),
      space: st.space.set(m, true),
      launch: st.launch.set(m, if (whole) Queued else NoLaunch),
    },
  }

  // Models `Record::Again`, `kept_here`, `claimed_space_unsettled`.
  action runAgain(m: str): bool = all {
    not(st.handover),
    grantedTo(m),
    st.step.get(m) == Claimed,
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    not(st.kept.get(m)),
    st' = { ...unassignedOn(st, m), space: st.space.set(m, false) },
  }

  // Models `keep_cut_off`.
  action keepCutOff(m: str): bool = all {
    not(st.handover),
    grantedTo(m),
    st.step.get(m) == Claimed,
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    st.kept.get(m),
    tookOn(st, m),
    st' = { ...confirmed(st, m, true), step: st.step.set(m, NoClaim) },
  }

  // Models `take_on_assignees`.
  action takeOn(m: str): bool = all {
    grantedTo(m),
    st.space.get(m),
    or { st.step.get(m) == Recorded, st.launch.get(m) != NoLaunch, st.kept.get(m) },
    st.owners.contains(HUB),
    not(st.owners.contains(m)),
    st' = { ...st, owners: st.owners.union(Set(m)) },
  }

  action recordRecorded(m: str): bool = all {
    not(st.handover),
    st.step.get(m) == Claimed,
    st.space.get(m),
    st.launch.get(m) != NoLaunch,
    st' = { ...st, step: st.step.set(m, Recorded) },
  }

  action confirmRecorded(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == Recorded,
    tookOn(st, m),
    st' = confirmed(st, m, true),
  }

  // Models `give_up_grant`.
  action refuse(m: str): bool = all {
    not(st.handover),
    grantedTo(m),
    st.step.get(m) == Claimed,
    not(st.space.get(m)),
    st' = { ...confirmed(st, m, false), step: st.step.set(m, NoClaim), refused: true },
  }


  // Models `release_blocked_reservations`.
  action dependency(m: str, waits: bool): bool = all {
    st.step.get(m) == Recorded,
    st.launch.get(m) == Queued,
    st' = { ...st,
      waitingHere: if (waits) st.waitingHere.union(Set(m)) else st.waitingHere.exclude(Set(m)),
      lapsed: if (waits) st.lapsed.set(m, true) else st.lapsed,
    },
  }

  // Models `start_released_at_once`.
  action admit(m: str): bool = all {
    st.space.get(m),
    st.launch.get(m) == Queued,
    mayBid(st, m),
    not(st.waitingHere.contains(m)),
    not(st.paused.get(m)),
    not(st.local.get(m)) or (st.startedNow and not(st.lapsed.get(m))),
    st' = { ...st, launch: st.launch.set(m, Admitted) },
  }

  action endHere(m: str): bool = all {
    not(st.importing.get(m)),
    st.space.get(m),
    st.launch.get(m) != Admitted,
    val removes = st.launch.get(m) != Queued
    st' = { ...if (removes) unassignedOn(st, m) else st,
      launch: st.launch.set(m, NoLaunch),
      waitingHere: st.waitingHere.exclude(Set(m)),
      space: if (removes) st.space.set(m, false) else st.space,
      kept: if (removes) st.kept.set(m, false) else st.kept,
      removalRecord: if (removes) st.removalRecord.set(m, true) else st.removalRecord,
      ended: true,
      endedUnrecorded: st.endedUnrecorded or (grantedTo(m) and st.step.get(m) != Recorded),
    },
  }

  action startAgain(m: str): bool = all {
    not(st.importing.get(m)),
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    st' = { ...assignedOn(st, m),
      launch: st.launch.set(m, Queued),
      lapsed: st.lapsed.set(m, true),
      ended: false,
    },
  }

  // Models `claimed_space_unsettled`.
  action moveAway(m: str): bool = all {
    st.space.get(m),
    st.step.get(m) != Claimed,
    st' = { ...st,
      space: st.space.set(m, false),
      launch: st.launch.set(m, NoLaunch),
      waitingHere: st.waitingHere.exclude(Set(m)),
      kept: st.kept.set(m, false),
      claimFor: DEST,
      claimedIn: st.revision + 1,
      revision: st.revision + 1,
      moved: true,
    },
  }

  // Models `lapse_at_once`.
  action pause(m: str): bool = all {
    not(st.paused.get(m)),
    val waiting = st.space.get(m) and st.launch.get(m) == Queued
    st' = { ...st,
      paused: st.paused.set(m, true),
      lapsed: if (waiting) st.lapsed.set(m, true) else st.lapsed,
    },
  }

  action unpause(m: str): bool = all {
    st.paused.get(m),
    st' = { ...st, paused: st.paused.set(m, false) },
  }

  // Models `claimed_space_unsettled`.
  action keep(m: str): bool = all {
    st.space.get(m),
    not(st.kept.get(m)),
    st' = { ...st, kept: st.kept.set(m, true) },
  }

  // ---- Settling a claim (`settle`, `apply_settle`)

  // Models `Settle::Forget`.
  action forgetCutOff(m: str): bool = all {
    not(st.handover),
    st.step.get(m) == Claimed,
    not(grantedTo(m)),
    not(st.space.get(m)) or st.launch.get(m) == NoLaunch,
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // Models `Settle::Settled`.
  action settleConfirm(m: str): bool = all {
    not(st.handover),
    settles(m),
    not(st.space.get(m)) or tookOn(st, m),
    st' = confirmed(st, m, st.space.get(m)),
  }

  action settleForget(m: str): bool = all {
    not(st.handover),
    settles(m),
    not(grantedTo(m)),
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // Models `continue_here`: the import records the space before its setup.
  // `importing` stands for the workspace that stays preparing, whichever
  // daemon run started the import, until the import queues its agents.
  action importHandedOver(m: str): bool = all {
    st.handover,
    grantedTo(m),
    st.step.get(m) == Claimed,
    not(st.space.get(m)),
    st' = { ...st, space: st.space.set(m, true), importing: st.importing.set(m, true) },
  }

  // The import's restore queues the agent, which admission then starts in
  // the claim's slot; the claim keeps the slot until it starts.
  action queueHandedOver(m: str): bool = all {
    st.importing.get(m),
    st' = { ...st, launch: st.launch.set(m, Queued), importing: st.importing.set(m, false) },
  }

  // The winner's answer or its report that lists the space ends the
  // hand-over, in the write that takes the row out of the pool.
  action handedOverArrives(m: str): bool = all {
    st.handover,
    grantedTo(m),
    st.space.get(m),
    st' = { ...st, row: NoRow },
  }

  // Its machine came back before a machine won it, or the winner did not
  // import it.
  action handedOverStays = all {
    st.handover,
    match st.row {
      | Waiting => true
      | Granted(g) => not(st.space.get(g))
      | _ => false
    },
    st' = { ...st, row: NoRow, stayed: true },
  }

  // Models `settle_handover`: no grant and no import keep the claim, and
  // the agent left its waiting launch. A restart keeps `importing`, as
  // `arrival` reads it from the space's record.
  action settleHandover(m: str): bool = all {
    st.handover,
    st.step.get(m) == Claimed,
    not(grantedTo(m)),
    not(st.importing.get(m)),
    st.launch.get(m) != Queued,
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  def settles(m: str): bool = or {
    st.step.get(m) == Claimed and st.launch.get(m) == Admitted,
    st.step.get(m) == Recorded and st.launch.get(m) != Queued,
  }

  action step = any {
    cancel,
    editBlockers(true),
    editBlockers(false),
    stop,
    resumeStopped,
    callerSent,
    closeWindow,
    sourceGone,
    nondet m = MACHINES.oneOf()
    nondet answered = Set(true, false).oneOf()
    any {
      clearBlockers(m),
      sourceClaimed(m),
      bid(m),
      hubBid(m),
      hearLost(m),
      expire(m),
      withdraw(m, answered),
      admitLate(m),
      giveBack(m),
      giveBackAgain(m),
      hubReturn(m, answered),
      loseReturn(m),
      forgetReturned(m),
      refuseHandover(m),
      hubEndsLink(m),
      grant(m),
      startNow(m),
      localStart(m),
      localEnd(m),
      readHeld(m),
      readSpaces(m),
      restore(m),
      takeReport(m, answered),
      dropLink(m, answered),
      forgetRemoval(m),
      recordClaim(m),
      runStart(m, answered),
      runAgain(m),
      recordRecorded(m),
      dependency(m, answered),
      takeOn(m),
      confirmRecorded(m),
      refuse(m),
      admit(m),
      endHere(m),
      pause(m),
      unpause(m),
      keep(m),
      forgetCutOff(m),
      settleConfirm(m),
      settleForget(m),
      keepCutOff(m),
      startAgain(m),
      moveAway(m),
      importHandedOver(m),
      queueHandedOver(m),
      handedOverArrives(m),
      settleHandover(m),
    },
    handedOverStays,
  }


  val slotKept = st.startedNow or MACHINES.forall(m => used(st, m) <= 1)

  val oneAgent = MACHINES.filter(m => st.launch.get(m) == Admitted).size() <= 1

  val oneRecord = MACHINES.forall(m => st.space.get(m) implies match st.row {
    | Waiting => false
    | Stopped => false
    | Granted(g) => g == m
    | NoRow => true
  })

  val cancelStands = st.cancelled implies and {
    st.row == NoRow,
    MACHINES.forall(m => not(st.space.get(m))),
  }

  val neverLost = (st.cancelled or st.refused or st.stayed or st.ended or st.moved) or or {
    st.row != NoRow,
    MACHINES.exists(m => st.step.get(m) != NoClaim or st.space.get(m)),
  }

  val assignedWhileOn = not(st.handover) implies and {
    inPool(st) implies st.assigned,
    MACHINES.forall(m => (st.space.get(m) and st.launch.get(m) != NoLaunch) implies st.assigned),
  }

  // A space handed over starts its agent in the slot its winner's claim
  // holds, though a report may end the grant while the import runs.
  val handedOverStartsInItsSlot = st.handover implies MACHINES.forall(m =>
    ((st.importing.get(m) or st.launch.get(m) == Queued) and not(st.lapsed.get(m)))
      implies startHolds(st, m))

  val assigneeOwned = st.assigned implies st.owners.size() > 0

  val leftReleases = or { st.cancelled, st.refused } implies not(st.owners.contains(HUB))

  val handedOver = MACHINES.forall(m =>
    (st.space.get(m) and st.row == NoRow) implies not(st.owners.contains(HUB)))

  val endStands = (st.ended and not(st.endedUnrecorded)) implies and {
    not(inPool(st)),
    MACHINES.forall(m => st.launch.get(m) == NoLaunch),
  }

  val moveStands = st.moved implies not(inPool(st))

  val stopHolds = st.row == Stopped implies
    MACHINES.forall(m => st.launch.get(m) == NoLaunch and st.step.get(m) != Claimed and st.step.get(m) != Recorded)

  val keptStays = MACHINES.forall(m =>
    (st.kept.get(m) and st.step.get(m) == Claimed) implies st.space.get(m))

  val numberKept = MACHINES.forall(m =>
    ((st.space.get(m) or st.removalRecord.get(m)) and st.owed == m) implies st.keptFor == m)

  val moveKeepsClaim = st.moved implies st.claimFor == DEST

  val bidsHeld = MACHINES.forall(m => currentBid(st, m) implies mayBid(st, m))

  val grantsCurrent = MACHINES.forall(m => (grantedTo(m) and not(st.startedNow)) implies
    st.bidRevision.get(m) == st.blockerRevision and mayBid(st, m))

  val startsClear = MACHINES.forall(m => st.launch.get(m) == Admitted implies mayBid(st, m))

  val copyFollows = MACHINES.forall(m => st.launch.get(m) == Admitted implies copiesOn(st, m))

  val blockedHoldsNothing = st.waitingHere.forall(m => not(startHolds(st, m)))

  // The window keeps a bid only of a machine whose claim waits for its
  // outcome, so no attempt the machine settled wins.
  val keptBidsClaim = st.window.forall(b => and {
    st.step.get(b.machine) == Bidding or st.step.get(b.machine) == Expired,
    st.attempt.get(b.machine) == b.id,
  })

  // A return the hub has yet to hear ends no grant its machine holds.
  val returnsSpareHeldGrants = st.returns.forall(r =>
    (grantedTo(r.machine) and st.grantBid == r.bid) implies st.step.get(r.machine) == Returning)

  val invariants = and {
    keptBidsClaim,
    returnsSpareHeldGrants,
    blockedHoldsNothing,
    bidsHeld,
    grantsCurrent,
    startsClear,
    copyFollows,
    slotKept,
    numberKept,
    moveKeepsClaim,
    keptStays,
    moveStands,
    stopHolds,
    oneAgent,
    oneRecord,
    cancelStands,
    endStands,
    neverLost,
    assignedWhileOn,
    assigneeOwned,
    leftReleases,
    handedOver,
    handedOverStartsInItsSlot,
  }


  run aReplacementRequiresAnotherClearanceAndBidTest =
    initWith(true, NoSource)
      .then(clearBlockers("m1"))
      .then(bid("m1"))
      .then(editBlockers(true))
      .expect(not(mayBid(st, "m1")))
      .then(clearBlockers("m1"))
      .expect(not(currentBid(st, "m1")))
      .then(hubBid("m1"))
      .then(hearLost("m1"))
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .expect(grantsCurrent and not(inPool(st)))

  run aStoppedStartKeepsAnEditUntilResumeTest =
    initWith(true, NoSource)
      .then(stop)
      .then(editBlockers(false))
      .expect(st.row == Stopped)
      .then(resumeStopped)
      .then(bid("m2"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .expect(grantsCurrent)

  run aBlockedStartGoesWhereItsBlockersClearedTest =
    initWith(true, NoSource)
      .expect(MACHINES.forall(m => not(mayBid(st, m))))
      .then(clearBlockers("m2"))
      .expect(mayBid(st, "m2") and not(mayBid(st, "m1")))
      .then(bid("m2"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .expect(st.row == Granted("m2"))

  run aCopyFollowsItsWorkspaceOutOfThePoolTest =
    initWith(false, SourcePooled)
      .expect(MACHINES.forall(m => not(mayBid(st, m))))
      .then(sourceClaimed("m2"))
      .expect(mayBid(st, "m2") and not(mayBid(st, "m1")))
      .then(bid("m2"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .expect(st.row == Granted("m2"))

  run aBlockedClaimWaitsForTheSlotItReleasedTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .expect(startHolds(st, "m1"))
      .then(dependency("m1", true))
      .then(localStart("m1"))
      .then(dependency("m1", false))
      .expect(used(st, "m1") == 1 and st.launch.get("m1") == Queued)
      .then(localEnd("m1"))
      .then(admit("m1"))
      .expect(st.launch.get("m1") == Admitted and used(st, "m1") == 1)

  run aClaimedStartRunsWhereItIsClaimedTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .then(admit("m1"))
      .expect(st.row == NoRow and st.launch.get("m1") == Admitted and st.owners == Set("m1"))

  run aResumedStartIsClaimedTest =
    initFree
      .then(stop)
      .then(resumeStopped)
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .expect(st.row == Granted("m1"))

  run aStopOvertakesABidTest =
    initFree
      .then(bid("m1"))
      .then(stop)
      .then(hubBid("m1"))
      .then(hearLost("m1"))
      .expect(st.row == Stopped and st.step.get("m1") == NoClaim)

  run aRemovedStoppedStartTakesItsAssigneeOffTest =
    initFree
      .then(stop)
      .then(cancel)
      .expect(not(st.assigned) and st.row == NoRow)

  run aCancelledStartTakesItsAssigneeOffTest =
    initFree
      .then(cancel)
      .expect(not(st.assigned))

  run aRefusedStartTakesItsAssigneeOffTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(refuse("m1"))
      .expect(not(st.assigned) and st.owners == Set())

  run aCancelledLaunchStaysCancelledTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(endHere("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .then(settleForget("m1"))
      .expect(st.row == NoRow and st.launch.get("m1") == NoLaunch)

  run aKeptSpaceIsNotRecordedAgainTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", false))
      .then(keep("m1"))
      .then(takeOn("m1"))
      .then(keepCutOff("m1"))
      .expect(st.space.get("m1") and st.row == NoRow and st.step.get("m1") == NoClaim)

  run aSpaceRemovedBeforeItsFirstListingReleasesItsNumberTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .then(endHere("m1"))
      .then(endHere("m1"))
      .then(forgetRemoval("m1"))
      .then(readHeld("m1"))
      .then(readSpaces("m1"))
      .then(takeReport("m1", true))
      .then(readHeld("m1"))
      .then(readSpaces("m1"))
      .then(takeReport("m1", true))
      .expect(st.keptFor == NONE and st.claimFor == NONE)

  run aReportWrittenBeforeTheConfirmationKeepsTheNumberTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(readHeld("m1"))
      .then(readSpaces("m1"))
      .then(takeReport("m1", true))
      .then(readHeld("m1"))
      .then(readSpaces("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .then(takeReport("m1", true))
      .expect(st.keptFor == "m1" and st.claimFor == "m1")

  run aSpaceRemovedAndRestoredWhileAReportIsWrittenKeepsItsNumberTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(readHeld("m1"))
      .then(readSpaces("m1"))
      .then(takeReport("m1", true))
      .then(readHeld("m1"))
      .then(readSpaces("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .then(endHere("m1"))
      .then(takeReport("m1", true))
      .then(readHeld("m1"))
      .then(endHere("m1"))
      .then(readSpaces("m1"))
      .then(restore("m1"))
      .then(takeReport("m1", true))
      .expect(st.keptFor == "m1" and st.claimFor == "m1")

  run aWonStartPreparesInTheSlotItsBidHeldTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .expect(used(st, "m1") == 1)
      .then(admit("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .expect(used(st, "m1") == 1 and st.row == NoRow)

  run aMachineWithoutRoomBidsForNothingTest =
    initFree
      .then(localStart("m1"))
      .then(bid("m1"))
      .fail()

  run aLostBidFreesItsSlotTest =
    initFree
      .then(bid("m1"))
      .then(bid("m2"))
      .then(hubBid("m1"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .then(hearLost("m1"))
      .then(localStart("m1"))
      .expect(used(st, "m1") == 1 and st.step.get("m1") == NoClaim)

  run anUnansweredBidFreesItsSlotTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(expire("m1"))
      .then(localStart("m1"))
      .expect(st.step.get("m1") == Expired and used(st, "m1") == 1)
      .then(withdraw("m1", true))
      .expect(st.step.get("m1") == NoClaim and not(keepsBid(st, "m1")))
      .then(bid("m2"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .expect(st.row == Granted("m2") and invariants)

  run aGrantSeenFirstAfterRestartStillNeedsAdmissionTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(expire("m1"))
      .expect(grantedClaim("m1") and used(st, "m1") == 0 and invariants)
      .then(recordClaim("m1"))
      .fail()

  run aLateWinStartsOnceItHasRoomTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(expire("m1"))
      .then(localStart("m1"))
      .then(grant("m1"))
      .then(withdraw("m1", true))
      .expect(st.step.get("m1") == Expired and invariants)
      .then(localEnd("m1"))
      .then(admitLate("m1"))
      .then(runStart("m1", true))
      .expect(used(st, "m1") == 1 and invariants)

  run aLateWinWithoutRoomGoesBackToThePoolTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(expire("m1"))
      .then(localStart("m1"))
      .then(grant("m1"))
      .then(giveBack("m1"))
      .then(hubReturn("m1", false))
      .then(forgetReturned("m1"))
      .expect(st.row == Waiting and st.step.get("m1") == NoClaim)
      .then(bid("m2"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .then(recordClaim("m2"))
      .then(runStart("m2", true))
      .expect(not(st.space.get("m1")) and invariants)

  run aDelayedReturnLeavesANewerGrantTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(expire("m1"))
      .then(grant("m1"))
      .then(giveBack("m1"))
      .then(hubReturn("m1", true))
      .then(forgetReturned("m1"))
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(hubReturn("m1", false))
      .expect(st.row == Granted("m1") and st.step.get("m1") == Claimed and invariants)

  run aReturningGrantIsNotTakenUpAgainTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(expire("m1"))
      .then(grant("m1"))
      .then(giveBack("m1"))
      .then(recordClaim("m1"))
      .fail()

  run aWithdrawnBidThatComesLateWinsNothingTest =
    initFree
      .then(bid("m1"))
      .then(expire("m1"))
      .then(withdraw("m1", true))
      .then(hubBid("m1"))
      .expect(not(keepsBid(st, "m1")) and invariants)

  run anEndedLinkWithdrawsItsBidTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(dropLink("m1", true))
      .then(hubEndsLink("m1"))
      .expect(not(keepsBid(st, "m1")) and st.step.get("m1") == Expired)

  run aCallFromAnEndedLinkJoinsNoWindowTest =
    initFree
      .then(bid("m1"))
      .then(dropLink("m1", true))
      .then(hubEndsLink("m1"))
      .then(hubBid("m1"))
      .expect(not(keepsBid(st, "m1")) and st.step.get("m1") == Expired)

  run aBidThatNeverLeftDropsItsClaimTest =
    initFree
      .then(bid("m1"))
      .then(dropLink("m1", false))
      .expect(st.step.get("m1") == NoClaim)

  run aStoppedStartKeepsNoBidOnceItResumesTest =
    initFree
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(stop)
      .then(closeWindow)
      .then(hearLost("m1"))
      .then(resumeStopped)
      .expect(st.row == Waiting and not(keepsBid(st, "m1")) and st.step.get("m1") == NoClaim)

  run aHandedOverSpaceStartsInItsWinnersSlotTest =
    initHandover
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(importHandedOver("m1"))
      .then(queueHandedOver("m1"))
      .then(admit("m1"))
      .then(handedOverArrives("m1"))
      .then(settleHandover("m1"))
      .expect(st.launch.get("m1") == Admitted and st.row == NoRow
        and st.step.get("m1") == NoClaim and invariants)

  run aHandedOverSpaceItsWinnerHasNoRoomForGoesElsewhereTest =
    initHandover
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(expire("m1"))
      .then(localStart("m1"))
      .then(grant("m1"))
      .then(refuseHandover("m1"))
      .then(bid("m2"))
      .then(hubBid("m2"))
      .then(grant("m2"))
      .expect(st.row == Granted("m2") and invariants)

  // A report that ends the grant mid-import leaves the claim its slot.
  run aReportDuringTheImportKeepsTheSlotTest =
    initHandover
      .then(bid("m1"))
      .then(hubBid("m1"))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(importHandedOver("m1"))
      .then(handedOverArrives("m1"))
      .expect(st.step.get("m1") == Claimed and invariants)
      .then(settleHandover("m1"))
      .fail()

  run aHandedOverSpaceThatStaysLeavesThePoolTest =
    initHandover
      .then(bid("m1"))
      .then(handedOverStays)
      .then(hubBid("m1"))
      .then(hearLost("m1"))
      .expect(st.row == NoRow and st.step.get("m1") == NoClaim and invariants)

  run aHandedOverSpaceTakesNoCancelTest =
    initHandover
      .then(cancel)
      .fail()
}
