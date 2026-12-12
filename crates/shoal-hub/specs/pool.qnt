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
  // No link: a bid call the hub handled, or a bid the window keeps none of.
  pure val NO_LINK = -1

  // Models `hub_pool`.
  type Row = NoRow | Waiting | Stopped | Granted(str)

  // Models `claims::Step`.
  type Step = NoClaim | Bidding | Claimed | Recorded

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
    displaced: str -> bool,
    freeBid: str -> bool,
    grantedEver: Set[str],
    // The link each machine is on, counting the links it opened.
    link: str -> int,
    // The hub withdrew the bids of each machine's links below this one, as
    // it saw them end.
    endSeen: str -> int,
    // The link each machine's latest bid call went on, while the hub has
    // yet to handle it.
    calling: str -> int,
    // The link the start's bid window keeps each machine's bid from
    // (`bids::Window`), which outlives the call that brought it.
    bidOn: str -> int,
    // Whether each machine's bid call waits for its outcome.
    waiting: str -> bool,
    // Whether each machine knows the hub may keep a bid of its claim: one
    // it answered pending, or whose answer never came (`MaybeKept`).
    mayKeep: str -> bool,
    toldLost: str -> bool,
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
    displaced: MACHINES.mapBy(_ => false),
    freeBid: MACHINES.mapBy(_ => false),
    grantedEver: Set(),
    link: MACHINES.mapBy(_ => 0),
    endSeen: MACHINES.mapBy(_ => 0),
    calling: MACHINES.mapBy(_ => NO_LINK),
    bidOn: MACHINES.mapBy(_ => NO_LINK),
    waiting: MACHINES.mapBy(_ => false),
    mayKeep: MACHINES.mapBy(_ => false),
    toldLost: MACHINES.mapBy(_ => false),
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

  def keepsBid(s: State, m: str): bool = s.bidOn.get(m) != NO_LINK

  // Models `PoolClaim::holds_slot`.
  def startHolds(s: State, m: str): bool = or {
    s.launch.get(m) == Admitted,
    s.step.get(m) == Bidding and s.freeBid.get(m),
    s.step.get(m) == Claimed,
    s.step.get(m) == Recorded and s.launch.get(m) == Queued and not(s.lapsed.get(m)),
  }

  def runs(s: State, m: str): bool = s.local.get(m) and not(s.displaced.get(m))

  def used(s: State, m: str): int =
    (if (runs(s, m)) 1 else 0) + (if (startHolds(s, m)) 1 else 0)

  // Models `claim_won`.
  def makingRoom(s: State, m: str): bool = and {
    s.step.get(m) == Claimed or s.step.get(m) == Recorded,
    s.launch.get(m) != Admitted,
    startHolds(s, m),
  }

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

  // Models `records::claim`.
  // A hand-over's grant takes no directory claim: its import does.
  def granted(s: State, m: str): State =
    if (s.handover) { ...s,
      row: Granted(m),
      // The window answers every bid: the winner's wins, the rest lose.
      bidOn: MACHINES.mapBy(_ => NO_LINK),
      grantedEver: s.grantedEver.union(Set(m)),
    }
    else { ...s,
      row: Granted(m),
      bidOn: MACHINES.mapBy(_ => NO_LINK),
      grantedEver: s.grantedEver.union(Set(m)),
      claimFor: m,
      claimedIn: s.revision + 1,
      revision: s.revision + 1,
    }

  def currentBid(s: State, m: str): bool = and {
    s.step.get(m) == Bidding,
    s.bidRevision.get(m) == s.blockerRevision,
  }

  // Models `arbitrate_bids`.
  action grant(m: str): bool = all {
    st.row == Waiting,
    keepsBid(st, m),
    currentBid(st, m),
    st.freeBid.get(m) or MACHINES.forall(o => not(keepsBid(st, o) and currentBid(st, o) and st.freeBid.get(o))),
    st' = granted(st, m),
  }

  // Models `start_pooled_now`.
  action startNow(m: str): bool = all {
    not(st.handover),
    st.row == Waiting,
    copiesOn(st, m),
    st' = { ...granted(st, m), startedNow: true },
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

  // The machine finds its link dropped. A bid call waiting on it either
  // never `left` the machine, which the hub never hears, or went without
  // an answer, so the hub may yet keep its bid.
  action dropLink(m: str, left: bool): bool = all {
    val cut = st.waiting.get(m) and st.calling.get(m) == st.link.get(m)
    st' = { ...st,
      report: st.report.set(m, NoReport),
      heard: st.heard.set(m, UNHEARD),
      link: st.link.set(m, st.link.get(m) + 1),
      waiting: st.waiting.set(m, false),
      calling: if (cut and not(left)) st.calling.set(m, NO_LINK) else st.calling,
      mayKeep: if (cut and left) st.mayKeep.set(m, true) else st.mayKeep,
    },
  }

  // Models `withdraw_link_bids`: the hub sees the machine's links end,
  // which may come after the machine found them dropped.
  action hubEndsLink(m: str): bool = all {
    st.endSeen.get(m) < st.link.get(m),
    val stale = keepsBid(st, m) and st.bidOn.get(m) < st.link.get(m)
    st' = { ...st,
      endSeen: st.endSeen.set(m, st.link.get(m)),
      bidOn: if (stale) st.bidOn.set(m, NO_LINK) else st.bidOn,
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

  // ---- A claimer's bid (`dispatch::hold_pooled`, `settle_bids`)

  // Models `Target::bid`.
  action bid(m: str): bool = all {
    st.row == Waiting,
    mayBid(st, m),
    st.step.get(m) == NoClaim,
    not(st.paused.get(m)),
    not(startHolds(st, m)),
    st' = { ...st,
      step: st.step.set(m, Bidding),
      bidRevision: st.bidRevision.set(m, st.blockerRevision),
      freeBid: st.freeBid.set(m, not(runs(st, m))),
      calling: st.calling.set(m, st.link.get(m)),
      waiting: st.waiting.set(m, true),
      mayKeep: st.mayKeep.set(m, false),
      toldLost: st.toldLost.set(m, false),
    },
  }

  // Models `settle_bids` after a pending answer or a failed call.
  action rebid(m: str): bool = all {
    st.step.get(m) == Bidding,
    not(st.waiting.get(m)),
    not(st.toldLost.get(m)),
    st.calling.get(m) == NO_LINK,
    not(grantedTo(m)),
    st' = { ...st,
      calling: st.calling.set(m, st.link.get(m)),
      waiting: st.waiting.set(m, true),
    },
  }

  // Models `record_bid`: a call from a link the hub saw end joins no
  // window (`join_window`); else the window keeps the bid of a waiting
  // start made under its blocker revision, and any other bid ends,
  // withdrawing the machine's kept bid (`settled_bid`,
  // `reject_ineligible`). The machine hears the answer only where it still
  // waits on that link and the answer is `answered`.
  action keepBid(m: str, answered: bool): bool = all {
    st.calling.get(m) != NO_LINK,
    val open = st.calling.get(m) >= st.endSeen.get(m)
    val kept = if (not(open)) st.bidOn.get(m)
      else if (st.row == Waiting and st.bidRevision.get(m) == st.blockerRevision) st.calling.get(m)
      else NO_LINK
    val listening = st.waiting.get(m) and st.calling.get(m) == st.link.get(m)
    val hears = listening and answered and open
    st' = { ...st,
      calling: st.calling.set(m, NO_LINK),
      bidOn: st.bidOn.set(m, kept),
      waiting: if (listening) st.waiting.set(m, false) else st.waiting,
      mayKeep: if (not(listening)) st.mayKeep
        else st.mayKeep.set(m, not(hears) or kept != NO_LINK),
      toldLost: if (hears and kept == NO_LINK and not(grantedTo(m))) st.toldLost.set(m, true)
        else st.toldLost,
    },
  }

  // Models `decide::after_bid`: a claim drops once the hub told it its bid
  // lost, or once its call never left and no earlier bid of it may stand.
  action dropBid(m: str): bool = all {
    st.step.get(m) == Bidding,
    not(grantedTo(m)),
    not(st.waiting.get(m)),
    st.toldLost.get(m) or not(st.mayKeep.get(m)),
    st' = { ...st, step: st.step.set(m, NoClaim), freeBid: st.freeBid.set(m, false) },
  }

  // Models `claim_won`, `give_memory_back`.
  action makeRoom(m: str): bool = all {
    makingRoom(st, m),
    runs(st, m),
    st' = { ...st, displaced: st.displaced.set(m, true) },
  }

  action resume(m: str): bool = all {
    st.displaced.get(m),
    used(st, m) == 0,
    st' = { ...st, displaced: st.displaced.set(m, false) },
  }


  action localStart(m: str): bool = all {
    not(st.local.get(m)),
    not(st.paused.get(m)),
    used(st, m) == 0,
    st' = { ...st, local: st.local.set(m, true) },
  }

  action localEnd(m: str): bool = all {
    st.local.get(m),
    st' = { ...st, local: st.local.set(m, false), displaced: st.displaced.set(m, false) },
  }

  // ---- A claimer recording its grant (`record_granted`)

  action recordClaim(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == NoClaim or st.step.get(m) == Bidding,
    st' = { ...st, step: st.step.set(m, Claimed) },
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
    not(runs(st, m)) or (st.startedNow and not(st.lapsed.get(m))),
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
    sourceGone,
    nondet m = MACHINES.oneOf()
    nondet answered = Set(true, false).oneOf()
    any {
      clearBlockers(m),
      sourceClaimed(m),
      bid(m),
      rebid(m),
      keepBid(m, answered),
      hubEndsLink(m),
      grant(m),
      startNow(m),
      dropBid(m),
      makeRoom(m),
      resume(m),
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


  val slotKept = st.startedNow or MACHINES.forall(m => used(st, m) <= 1 or makingRoom(st, m))

  val lostBidPausedNothing = MACHINES.forall(m => st.displaced.get(m) implies st.grantedEver.contains(m))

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

  // The window keeps a bid only of a machine whose claim still bids, so a
  // grant never goes to room the machine released.
  val keptBidsClaim = MACHINES.forall(m => keepsBid(st, m) implies st.step.get(m) == Bidding)

  val invariants = and {
    keptBidsClaim,
    blockedHoldsNothing,
    bidsHeld,
    grantsCurrent,
    startsClear,
    copyFollows,
    slotKept,
    lostBidPausedNothing,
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
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .expect(grantsCurrent and not(inPool(st)))

  run aStoppedStartKeepsAnEditUntilResumeTest =
    initWith(true, NoSource)
      .then(stop)
      .then(editBlockers(false))
      .expect(st.row == Stopped)
      .then(resumeStopped)
      .then(bid("m2"))
      .then(keepBid("m2", true))
      .then(grant("m2"))
      .expect(grantsCurrent)

  run aBlockedStartGoesWhereItsBlockersClearedTest =
    initWith(true, NoSource)
      .expect(MACHINES.forall(m => not(mayBid(st, m))))
      .then(clearBlockers("m2"))
      .expect(mayBid(st, "m2") and not(mayBid(st, "m1")))
      .then(bid("m2"))
      .then(keepBid("m2", true))
      .then(grant("m2"))
      .expect(st.row == Granted("m2"))

  run aCopyFollowsItsWorkspaceOutOfThePoolTest =
    initWith(false, SourcePooled)
      .expect(MACHINES.forall(m => not(mayBid(st, m))))
      .then(sourceClaimed("m2"))
      .expect(mayBid(st, "m2") and not(mayBid(st, "m1")))
      .then(bid("m2"))
      .then(keepBid("m2", true))
      .then(grant("m2"))
      .expect(st.row == Granted("m2"))

  run aBlockedClaimWaitsForTheSlotItReleasedTest =
    initFree
      .then(bid("m1"))
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .expect(st.row == Granted("m1"))

  run aStopOvertakesABidTest =
    initFree
      .then(bid("m1"))
      .then(stop)
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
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
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(refuse("m1"))
      .expect(not(st.assigned) and st.owners == Set())

  run aCancelledLaunchStaysCancelledTest =
    initFree
      .then(bid("m1"))
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .expect(used(st, "m1") == 1)
      .then(admit("m1"))
      .then(takeOn("m1"))
      .then(confirmRecorded("m1"))
      .expect(used(st, "m1") == 1 and st.row == NoRow)

  run aBidBesideRunningWorkLosesToAFreeSlotAndPausesNothingTest =
    initFree
      .then(localStart("m1"))
      .then(bid("m1"))
      .then(bid("m2"))
      .expect(runs(st, "m1") and not(st.freeBid.get("m1")) and st.freeBid.get("m2"))
      .then(keepBid("m1", true))
      .then(keepBid("m2", true))
      .then(grant("m2"))
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .expect(runs(st, "m1") and not(st.displaced.get("m1")))

  run aWonStartMakesRoomThenStartsTest =
    initFree
      .then(localStart("m1"))
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .expect(runs(st, "m1") and makingRoom(st, "m1"))
      .then(makeRoom("m1"))
      .then(admit("m1"))
      .expect(st.launch.get("m1") == Admitted and not(runs(st, "m1")))

  run aLostBidFreesItsSlotTest =
    initFree
      .then(bid("m1"))
      .then(bid("m2"))
      .then(keepBid("m1", true))
      .then(keepBid("m2", true))
      .then(grant("m2"))
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .then(localStart("m1"))
      .expect(used(st, "m1") == 1 and st.step.get("m1") == NoClaim)

  run aPendingBidWinsFromItsWindowTest =
    initFree
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .expect(keepsBid(st, "m1") and st.step.get("m1") == Bidding)
      .then(grant("m1"))
      .expect(st.row == Granted("m1") and not(keepsBid(st, "m1")))

  run anEndedLinkWithdrawsItsBidTest =
    initFree
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(dropLink("m1", false))
      .then(hubEndsLink("m1"))
      .expect(not(keepsBid(st, "m1")) and st.step.get("m1") == Bidding)
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .expect(st.bidOn.get("m1") == 1)

  run aCallFromAnEndedLinkJoinsNoWindowTest =
    initFree
      .then(bid("m1"))
      .then(dropLink("m1", true))
      .then(hubEndsLink("m1"))
      .then(keepBid("m1", true))
      .expect(not(keepsBid(st, "m1")) and st.step.get("m1") == Bidding)

  // The hub may see the link end after the machine's next call never left.
  run aPendingBidHoldsItsClaimThroughACallThatNeverLeftTest =
    initFree
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(dropLink("m1", false))
      .then(rebid("m1"))
      .then(dropLink("m1", false))
      .expect(keepsBid(st, "m1") and st.mayKeep.get("m1"))
      .then(dropBid("m1").fail())

  run aBidThatNeverLeftDropsItsClaimTest =
    initFree
      .then(bid("m1"))
      .then(dropLink("m1", false))
      .then(dropBid("m1"))
      .expect(st.step.get("m1") == NoClaim)

  run aStoppedStartKeepsNoBidOnceItResumesTest =
    initFree
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(stop)
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .then(resumeStopped)
      .expect(st.row == Waiting and not(keepsBid(st, "m1")) and st.step.get("m1") == NoClaim)

  run aHandedOverSpaceStartsInItsWinnersSlotTest =
    initHandover
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(importHandedOver("m1"))
      .then(queueHandedOver("m1"))
      .then(admit("m1"))
      .then(handedOverArrives("m1"))
      .then(settleHandover("m1"))
      .expect(st.launch.get("m1") == Admitted and st.row == NoRow
        and st.step.get("m1") == NoClaim and invariants)

  run aHandedOverSpaceDisplacesTheWinnersOwnWorkTest =
    initHandover
      .then(localStart("m1"))
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(importHandedOver("m1"))
      .then(queueHandedOver("m1"))
      .then(makeRoom("m1"))
      .then(admit("m1"))
      .expect(st.launch.get("m1") == Admitted and st.displaced.get("m1") and invariants)

  // A report that ends the grant mid-import leaves the claim its slot.
  run aReportDuringTheImportKeepsTheSlotTest =
    initHandover
      .then(bid("m1"))
      .then(keepBid("m1", true))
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
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .expect(st.row == NoRow and st.step.get("m1") == NoClaim and invariants)

  run aHandedOverSpaceTakesNoCancelTest =
    initHandover
      .then(cancel)
      .fail()
}
