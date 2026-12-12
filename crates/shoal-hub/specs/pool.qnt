// One start in the hub's pool, as docs/design/hub.md (The pool) describes
// it: the hub's row, its grant and the receipt of the caller's send, and on
// each machine that may claim it the claim's step, the space, its launch,
// what keeps the space there and the local work that shares its one heavy
// slot. Each action names the code it models in
// `crates/shoal-hub/src/pool`: the hub's records in `records.rs` and the
// claimer's steps in `worker.rs`, deciding as `decide.rs` does. A space
// that leaves its machine afterwards goes by a hand-over, which
// `handovers.qnt` models.
//
// Every step that waits on another machine is an action of its own, and
// the hub's half of a call may happen without the answer reaching the
// machine, so the simulator tries each crash and lost answer between them.
module pool {
  pure val MACHINES = Set("m1", "m2")
  // The machine whose start went to the pool first, which claims nothing.
  pure val CALLER = "caller"
  // No machine.
  pure val NONE = ""
  // The machine a move takes the space to, which claims it as it imports
  // the space.
  pure val DEST = "dest"
  // No answer: a machine heard none on its link yet.
  pure val UNHEARD = -1
  // No link: a machine's bid call the hub handled, or a bid the hub's
  // window keeps none of.
  pure val NO_LINK = -1
  // The hub's machine, which assigns the start's issue as it keeps the
  // start and owns that assignee until a claim hands it over.
  pure val HUB = "hub"

  // The pool's row of the start (`hub_pool`): waiting for a claim,
  // stopped, which no machine claims until `shoal resume`, or granted.
  type Row = NoRow | Waiting | Stopped | Granted(str)

  // A machine's claim of the start (`claims::Step`), none without one: its
  // admission's bid, which holds the start's slot, then the recording of a
  // won start.
  type Step = NoClaim | Bidding | Claimed | Recorded

  // The start's launch on a machine: none, waiting in the queue, or
  // admitted, which starts its agent.
  type Launch = NoLaunch | Queued | Admitted

  // What a machine's report says of the space, as the machine wrote it:
  // whether its summaries list the space, whether it had the space or kept
  // its removal record as one read found, and the hub's answer to its
  // previous report on the link that it heard.
  type Written = { has: bool, holds: bool, heard: int }

  // A machine's report: being written, once it read what it holds, or on
  // its way to the hub, which takes it later.
  type Report = NoReport | HeldRead(Written) | Sent(Written)

  type State = {
    row: Row,
    // The machines the pool keeps a receipt of a send from.
    receipts: Set[str],
    // The machine the hub keeps the space's number for, once it confirmed
    // it recorded the space, until it lists it (`keep_number_for_claim`).
    keptFor: str,
    // The machine whose claim of the space the hub keeps (`space_claims`),
    // and the revision the hub took it in.
    claimFor: str,
    claimedIn: int,
    // The hub's latest revision (`hub_revisions`), which each claim, each
    // confirmation that keeps one and each answer takes the next of.
    revision: int,
    // The machine that confirmed it recorded the space and has yet to list
    // it, which the hub must keep the number for while it has the space.
    owed: str,
    // The answer each machine last heard on its link.
    heard: str -> int,
    // The report each machine wrote that the hub has yet to take.
    report: str -> Report,
    // Whether each machine keeps the removal record of the space.
    removalRecord: str -> bool,
    // The machines whose latest report lists the space.
    listedOn: Set[str],
    step: str -> Step,
    space: str -> bool,
    launch: str -> Launch,
    paused: str -> bool,
    // Something keeps the space on its machine: a hold, a done mark or a
    // space below (`kept_here`).
    kept: str -> bool,
    // Whether the start's issue has its assignee, and the machines whose
    // records own it, which take it off as their start ends: the hub's
    // machine, which added it as it kept the start, the claimer that took
    // it on from the grant, and a machine whose start added it. A start
    // that finds it there adds none and owns none.
    assigned: bool,
    owners: Set[str],
    // The caller has yet to tell the hub it sends the start no more.
    callerSending: bool,
    // `queue cancel` took the start out of the pool.
    cancelled: bool,
    // A claimer refused the start, which left the pool (`give_up_grant`).
    refused: bool,
    // The user ended the start where it ran: cancelled its launch or
    // removed its space.
    ended: bool,
    // The user ended it while its grant was unconfirmed and its claim had
    // yet to record the launch, which the grant may run again (#4587).
    endedUnrecorded: bool,
    // `shoal move` took the space to another place, where it lives on.
    moved: bool,
    // Whether each machine runs heavy work of its own in its one heavy
    // slot.
    local: str -> bool,
    // Whether each machine's own work was paused to make room for the
    // start, so it holds no slot until it resumes.
    displaced: str -> bool,
    // Whether each machine's bid found its slot free; one that did not
    // starts the start only by displacing its own work, and holds no slot
    // while it bids.
    freeBid: str -> bool,
    // The machines the hub ever granted the start.
    grantedEver: Set[str],
    // The link each machine is on, counting the links it opened.
    link: str -> int,
    // The hub withdrew the bids of each machine's links below this one, as
    // it saw them end (`withdraw_link_bids`).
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
    // Whether the hub told each machine its bid lost.
    toldLost: str -> bool,
    // Whether the launch on each machine no longer starts at once: a pause
    // lapsed its at-once start, or the user started it again, so it waits
    // for room as any launch does.
    lapsed: str -> bool,
    // `shoal queue start` granted the start, which then starts regardless
    // of the limits.
    startedNow: bool,
  }

  var st: State

  action init = all {
    st' = {
      row: Waiting,
      receipts: Set(CALLER),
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
      assigned: true,
      owners: Set(HUB),
      callerSending: true,
      cancelled: false,
      refused: false,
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
      startedNow: false,
    },
  }

  def grantedTo(m: str): bool = st.row == Granted(m)

  // Whether the start's bid window keeps a bid of `m`.
  def keepsBid(s: State, m: str): bool = s.bidOn.get(m) != NO_LINK

  // Whether the start holds `m`'s heavy slot: its agent runs there, or a
  // claim holds the slot from a bid that found it free, or from its grant,
  // until the launch starts, unless that launch's at-once start lapsed
  // (`PoolClaim::holds_slot`).
  def startHolds(s: State, m: str): bool = or {
    s.launch.get(m) == Admitted,
    s.step.get(m) == Bidding and s.freeBid.get(m),
    s.step.get(m) == Claimed,
    s.step.get(m) == Recorded and s.launch.get(m) == Queued and not(s.lapsed.get(m)),
  }

  // Whether `m`'s own work runs, rather than waits paused for the start.
  def runs(s: State, m: str): bool = s.local.get(m) and not(s.displaced.get(m))

  // The heavy slots `m` uses: its own work's, and the start's.
  def used(s: State, m: str): int =
    (if (runs(s, m)) 1 else 0) + (if (startHolds(s, m)) 1 else 0)

  // Whether `m` won the start, whose claim holds its slot until the launch
  // starts: the pass after the grant has its own work make room
  // (`claim_won`), so its slot may hold both until then.
  def makingRoom(s: State, m: str): bool = and {
    s.step.get(m) == Claimed or s.step.get(m) == Recorded,
    s.launch.get(m) != Admitted,
    startHolds(s, m),
  }

  // A start that runs on `m` adds the issue's assignee where it has none.
  def assignedOn(s: State, m: str): State =
    if (s.assigned) s else { ...s, assigned: true, owners: Set(m) }

  // Ending the start on `m` removes the assignee `m` owns.
  def unassignedOn(s: State, m: str): State =
    if (s.owners.contains(m)) { ...s, assigned: false, owners: s.owners.exclude(Set(m)) }
    else s

  // Whether the claimer `m` took on the assignee the hub's machine owns,
  // as it must before it confirms that it recorded the space.
  def tookOn(s: State, m: str): bool = s.owners.contains(HUB) implies s.owners.contains(m)

  // ---- The hub (`records.rs`)

  // `confirm`: the row granted to `m` goes. Where `m` recorded the space,
  // the hub keeps its number for `m` and counts `m`'s claim, while `m`
  // still holds it, from the next revision, and hands the assignee over to
  // `m`; where it did not, `m`'s claim goes and the hub's machine takes the
  // assignee off (`assignees::confirmed`).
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

  // `records::apply`: the report `r` of `m` lists the space under `m`
  // where its summaries list it, which spends `m`'s claim and ends the number the hub
  // kept for it.
  def listed(s: State, m: str, r: Written): State =
    if (r.has) { ...s,
      listedOn: s.listedOn.union(Set(m)),
      claimFor: if (s.claimFor == m) NONE else s.claimFor,
      keptFor: if (s.keptFor == m) NONE else s.keptFor,
      owed: if (s.owed == m) NONE else s.owed,
    }
    else { ...s, listedOn: s.listedOn.exclude(Set(m)) }

  // `space_claims::abandoned`: `m` no longer needs its claim, which the
  // hub took before the answer `m` heard as it wrote `r`, when it neither
  // listed the space nor had it or its removal record, and holds no grant
  // of it.
  def abandons(s: State, m: str, r: Written): bool = and {
    s.claimFor == m,
    not(r.has),
    not(r.holds),
    s.row != Granted(m),
    r.heard != UNHEARD,
    s.claimedIn < r.heard,
  }

  // `release_abandoned`: the claim goes with the number kept for it.
  def released(s: State, m: str, r: Written): State =
    if (abandons(s, m, r))
      { ...s, claimFor: NONE, keptFor: if (s.keptFor == m) NONE else s.keptFor }
    else s

  // Whether the start waits in the pool ungranted, stopped or not.
  def inPool(s: State): bool = s.row == Waiting or s.row == Stopped

  // `queue cancel` or `shoal rm` takes an ungranted start out of the pool,
  // and the hub's machine takes its assignee off.
  action cancel = all {
    inPool(st),
    st' = { ...unassignedOn(st, HUB), row: NoRow, cancelled: true },
  }

  // `shoal stop` keeps a waiting start in the pool, where no machine
  // claims it (`commands::Command::Stop`).
  action stop = all {
    st.row == Waiting,
    st' = { ...st, row: Stopped },
  }

  // `shoal resume` offers a stopped start to the machines again.
  action resumeStopped = all {
    st.row == Stopped,
    st' = { ...st, row: Waiting },
  }

  // The hub grants the waiting start to `m`, as a won bid or as `shoal
  // queue start` asks (`records::claim`). The machine records the grant as
  // it reads its grants, so a lost answer changes nothing more.
  def granted(s: State, m: str): State = { ...s,
    row: Granted(m),
    // Every bid of the window is answered: the winner's wins, the rest
    // lose.
    bidOn: MACHINES.mapBy(_ => NO_LINK),
    grantedEver: s.grantedEver.union(Set(m)),
    claimFor: m,
    claimedIn: s.revision + 1,
    revision: s.revision + 1,
  }

  // `arbitrate_bids`: the hub grants the start to a machine whose bid its
  // window keeps, one whose bid found its slot free ahead of one that must
  // displace (`arbitrate`); every other bid loses.
  action grant(m: str): bool = all {
    st.row == Waiting,
    keepsBid(st, m),
    st.freeBid.get(m) or MACHINES.forall(o => not(keepsBid(st, o) and st.freeBid.get(o))),
    st' = granted(st, m),
  }

  // `start_pooled_now`: `shoal queue start` grants the waiting start to
  // `m`, which starts it regardless of its limits.
  action startNow(m: str): bool = all {
    st.row == Waiting,
    st' = { ...granted(st, m), startedNow: true },
  }

  // ---- A machine's reports (`reports.rs`)

  // What the report `r` says so far.
  def written(r: Report): Written = match r {
    | HeldRead(w) => w
    | Sent(w) => w
    | NoReport => { has: false, holds: false, heard: UNHEARD }
  }

  def isHeldRead(r: Report): bool = match r { | HeldRead(_) => true | _ => false }
  def isSent(r: Report): bool = match r { | Sent(_) => true | _ => false }

  // A machine writes a report of its spaces once the hub answered its
  // previous one on the link. One read finds the spaces it has with the
  // removal records it keeps (`held`); the summaries are a read of their
  // own, so the space may come or go in between.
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

  // The hub takes the report (`record_report`) and answers it in the next
  // revision, which the machine hears unless the link drops first.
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

  // The machine finds its link dropped, with any report on it; the next
  // link's first report heard no answer. A bid call waiting on it either
  // never `left` the machine, which the hub never hears, or went without an
  // answer, so the hub may yet keep its bid.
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

  // The hub sees the machine's links end, which may come after the machine
  // found them dropped, and withdraws the bids that came on them
  // (`withdraw_link_bids`).
  action hubEndsLink(m: str): bool = all {
    st.endSeen.get(m) < st.link.get(m),
    val stale = keepsBid(st, m) and st.bidOn.get(m) < st.link.get(m)
    st' = { ...st,
      endSeen: st.endSeen.set(m, st.link.get(m)),
      bidOn: if (stale) st.bidOn.set(m, NO_LINK) else st.bidOn,
    },
  }

  // `shoal restore` brings a removed space back from its record, without
  // its launch.
  action restore(m: str): bool = all {
    st.removalRecord.get(m),
    not(st.space.get(m)),
    st.row == NoRow,
    st' = { ...st,
      space: st.space.set(m, true),
      removalRecord: st.removalRecord.set(m, false),
    },
  }

  // The machine's removal record of the space expires.
  action forgetRemoval(m: str): bool = all {
    st.removalRecord.get(m),
    st' = { ...st, removalRecord: st.removalRecord.set(m, false) },
  }

  // The caller tells the hub it sends the start no more (`sent_task`).
  action callerSent = all {
    st.callerSending,
    st' = { ...st, callerSending: false, receipts: st.receipts.exclude(Set(CALLER)) },
  }

  // ---- A claimer's bid (`dispatch::hold_pooled`, `settle_bids`)

  // Its admission picks the waiting start, under its gate, where the start
  // holds none of its slot: it records a claim, then bids. A bid that
  // finds the slot free holds it; one beside the machine's own work says
  // it must displace that work, which it leaves running
  // (`Target::bid`).
  action bid(m: str): bool = all {
    st.row == Waiting,
    st.step.get(m) == NoClaim,
    not(st.paused.get(m)),
    not(startHolds(st, m)),
    st' = { ...st,
      step: st.step.set(m, Bidding),
      freeBid: st.freeBid.set(m, not(runs(st, m))),
      calling: st.calling.set(m, st.link.get(m)),
      waiting: st.waiting.set(m, true),
      mayKeep: st.mayKeep.set(m, false),
      toldLost: st.toldLost.set(m, false),
    },
  }

  // A claim whose bid the hub answered pending, or whose call failed, bids
  // again on the machine's next look at the pool (`settle_bids`).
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

  // The hub handles `m`'s bid call (`record_bid`). A call from a link it
  // saw end joins no window (`join_window`). Else the window keeps the bid
  // of a waiting start, and the call may answer pending, which leaves the
  // claim bidding; a bid on a start that waits no more ends at once,
  // withdrawing the machine's kept bid (`settled_bid`). The machine hears
  // the answer only where it still waits on that link and the answer is
  // `answered`; else the hub may keep its bid for all it knows.
  action keepBid(m: str, answered: bool): bool = all {
    st.calling.get(m) != NO_LINK,
    val open = st.calling.get(m) >= st.endSeen.get(m)
    val kept = if (not(open)) st.bidOn.get(m)
      else if (st.row == Waiting) st.calling.get(m)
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

  // A claim drops, which frees its slot, once the hub told it its bid
  // lost, or once its bid's call never left and the hub keeps no earlier
  // bid of it for all the machine knows (`decide::after_bid`). One whose
  // answer was lost keeps it and asks again, since the hub may have
  // granted it.
  action dropBid(m: str): bool = all {
    st.step.get(m) == Bidding,
    not(grantedTo(m)),
    not(st.waiting.get(m)),
    st.toldLost.get(m) or not(st.mayKeep.get(m)),
    st' = { ...st, step: st.step.set(m, NoClaim), freeBid: st.freeBid.set(m, false) },
  }

  // The pass after a grant has the machine's own work give its slot back
  // to the won start (`claim_won`, `give_memory_back`).
  action makeRoom(m: str): bool = all {
    makingRoom(st, m),
    runs(st, m),
    st' = { ...st, displaced: st.displaced.set(m, true) },
  }

  // Displaced work resumes once its slot is free again.
  action resume(m: str): bool = all {
    st.displaced.get(m),
    used(st, m) == 0,
    st' = { ...st, displaced: st.displaced.set(m, false) },
  }

  // ---- Its own work

  // Its admission starts heavy work of its own where its slot is free.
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

  // It records its claim before anything else: a won bid's moves on, and
  // a grant `shoal queue start` made records one.
  action recordClaim(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == NoClaim or st.step.get(m) == Bidding,
    st' = { ...st, step: st.step.set(m, Claimed) },
  }

  // `Record::Run`: the start records the space and queues its launch; a
  // crash may cut it off between the two.
  action runStart(m: str, whole: bool): bool = all {
    grantedTo(m),
    st.step.get(m) == Claimed,
    not(st.space.get(m)),
    st' = { ...assignedOn(st, m),
      space: st.space.set(m, true),
      launch: st.launch.set(m, if (whole) Queued else NoLaunch),
    },
  }

  // `Record::Again`: a space a crash cut off before its launch goes, to be
  // run again. A space something keeps stays instead (`Record::Again` with
  // `kept_here`), and from then on the claim's `Claimed` step refuses
  // `shoal done` (`claimed_space_unsettled`).
  action runAgain(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == Claimed,
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    not(st.kept.get(m)),
    st' = { ...unassignedOn(st, m), space: st.space.set(m, false) },
  }

  // A space a crash cut off that something keeps stays without its launch:
  // the grant settles, then the claim goes (`keep_cut_off`).
  action keepCutOff(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == Claimed,
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    st.kept.get(m),
    tookOn(st, m),
    st' = { ...confirmed(st, m, true), step: st.step.set(m, NoClaim) },
  }

  // The claimer takes on the assignee its grant carries, once it recorded
  // the space, before it confirms (`take_on_assignees`); a crash after it
  // leaves both machines owning it until the confirmation.
  action takeOn(m: str): bool = all {
    grantedTo(m),
    st.space.get(m),
    or { st.step.get(m) == Recorded, st.launch.get(m) != NoLaunch, st.kept.get(m) },
    st.owners.contains(HUB),
    not(st.owners.contains(m)),
    st' = { ...st, owners: st.owners.union(Set(m)) },
  }

  // The claim records that its launch was queued, also once a crash cut
  // off the run after it queued the launch.
  action recordRecorded(m: str): bool = all {
    st.step.get(m) == Claimed,
    st.space.get(m),
    st.launch.get(m) != NoLaunch,
    st' = { ...st, step: st.step.set(m, Recorded) },
  }

  // It confirms a grant whose claim recorded the launch; a lost answer
  // leaves it to confirm again.
  action confirmRecorded(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == Recorded,
    tookOn(st, m),
    st' = confirmed(st, m, true),
  }

  // `give_up_grant`: the claimer's daemon refused the start, which it
  // recorded nothing of; the grant goes, keeping no number.
  action refuse(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == Claimed,
    not(st.space.get(m)),
    st' = { ...confirmed(st, m, false), step: st.step.set(m, NoClaim), refused: true },
  }

  // ---- The claimer's space

  // The launch starts as soon as its preparation lets it, in the slot
  // its claim held, once the pass before it made room
  // (`start_released_at_once`); one whose at-once start lapsed waits for
  // room. A start `shoal queue start` made starts regardless.
  action admit(m: str): bool = all {
    st.space.get(m),
    st.launch.get(m) == Queued,
    not(st.paused.get(m)),
    not(runs(st, m)) or (st.startedNow and not(st.lapsed.get(m))),
    st' = { ...st, launch: st.launch.set(m, Admitted) },
  }

  // The user cancels the launch where it waits, or removes the space
  // before its agent started.
  action endHere(m: str): bool = all {
    st.space.get(m),
    st.launch.get(m) != Admitted,
    val removes = st.launch.get(m) != Queued
    st' = { ...if (removes) unassignedOn(st, m) else st,
      launch: st.launch.set(m, NoLaunch),
      space: if (removes) st.space.set(m, false) else st.space,
      kept: if (removes) st.kept.set(m, false) else st.kept,
      removalRecord: if (removes) st.removalRecord.set(m, true) else st.removalRecord,
      ended: true,
      endedUnrecorded: st.endedUnrecorded or (grantedTo(m) and st.step.get(m) != Recorded),
    },
  }

  // The user starts an agent in the space again, as `shoal start --in`
  // does, once its launch is gone. The new launch waits for room as any
  // does: only the launch a grant recorded starts at once.
  action startAgain(m: str): bool = all {
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    st' = { ...assignedOn(st, m),
      launch: st.launch.set(m, Queued),
      lapsed: st.lapsed.set(m, true),
      ended: false,
    },
  }

  // `shoal move` takes the space, with its launch, to where it lives on,
  // whose import claims it.
  // Its record refuses a space whose claim a crash cut off at `Claimed`,
  // which a recording run again replaces (`claimed_space_unsettled`).
  action moveAway(m: str): bool = all {
    st.space.get(m),
    st.step.get(m) != Claimed,
    st' = { ...st,
      space: st.space.set(m, false),
      launch: st.launch.set(m, NoLaunch),
      kept: st.kept.set(m, false),
      claimFor: DEST,
      claimedIn: st.revision + 1,
      revision: st.revision + 1,
      moved: true,
    },
  }

  // A pause lets the at-once start of a waiting launch lapse
  // (`lapse_at_once`).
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

  // A hold, a done mark or a space below comes to the space. `shoal done`
  // refuses a space a recording run again replaces, in the transaction that
  // would record it (`claimed_space_unsettled`); the removal refuses the
  // others.
  action keep(m: str): bool = all {
    st.space.get(m),
    not(st.kept.get(m)),
    st' = { ...st, kept: st.kept.set(m, true) },
  }

  // ---- Settling a claim (`settle`, `apply_settle`)

  // `Settle::Forget`: a claim a crash cut off before its launch was queued
  // goes without confirming once the hub holds no grant of it; while one
  // stands, the claim stays, and the grant runs its start again.
  action forgetCutOff(m: str): bool = all {
    st.step.get(m) == Claimed,
    not(grantedTo(m)),
    not(st.space.get(m)) or st.launch.get(m) == NoLaunch,
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  // `Settle::Settled`: a claim whose agent started, or whose recorded
  // launch or space went, confirms its grant, then goes. A crash between
  // the two leaves the claim to settle again.
  action settleConfirm(m: str): bool = all {
    settles(m),
    not(st.space.get(m)) or tookOn(st, m),
    st' = confirmed(st, m, st.space.get(m)),
  }

  action settleForget(m: str): bool = all {
    settles(m),
    not(grantedTo(m)),
    st' = { ...st, step: st.step.set(m, NoClaim) },
  }

  def settles(m: str): bool = or {
    st.step.get(m) == Claimed and st.launch.get(m) == Admitted,
    st.step.get(m) == Recorded and st.launch.get(m) != Queued,
  }

  action step = any {
    cancel,
    stop,
    resumeStopped,
    callerSent,
    nondet m = MACHINES.oneOf()
    nondet answered = Set(true, false).oneOf()
    any {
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
    },
  }

  // ---- Invariants

  // A claim keeps every limit of its machine: the start and the machine's
  // own work never share its one heavy slot, save a start `shoal queue
  // start` made regardless of the limits, and a won start whose launch
  // waits while the machine's own work makes room.
  val slotKept = st.startedNow or MACHINES.forall(m => used(st, m) <= 1 or makingRoom(st, m))

  // A bid pauses nothing: only a machine the hub granted the start had its
  // own work make room for it.
  val lostBidPausedNothing = MACHINES.forall(m => st.displaced.get(m) implies st.grantedEver.contains(m))

  // The start's agent runs on one machine at most.
  val oneAgent = MACHINES.filter(m => st.launch.get(m) == Admitted).size() <= 1

  // A start that waits in the pool has no space on any machine, and one
  // granted to a machine none on another.
  val oneRecord = MACHINES.forall(m => st.space.get(m) implies match st.row {
    | Waiting => false
    | Stopped => false
    | Granted(g) => g == m
    | NoRow => true
  })

  // A cancelled start never comes back, to the pool or to a machine.
  val cancelStands = st.cancelled implies and {
    st.row == NoRow,
    MACHINES.forall(m => not(st.space.get(m))),
  }

  // The start is never lost: unless someone ended it, the pool, a claim or
  // a space keeps it.
  val neverLost = (st.cancelled or st.refused or st.ended or st.moved) or or {
    st.row != NoRow,
    MACHINES.exists(m => st.step.get(m) != NoClaim or st.space.get(m)),
  }

  // A start that waits in the pool, or waits or runs on a machine, keeps
  // its issue's assignee.
  val assignedWhileOn = and {
    inPool(st) implies st.assigned,
    MACHINES.forall(m => (st.space.get(m) and st.launch.get(m) != NoLaunch) implies st.assigned),
  }

  // A machine owns the assignee: the one whose records end it takes it off.
  val assigneeOwned = st.assigned implies st.owners.size() > 0

  // The hub's machine keeps no assignee of a start that left the pool
  // without a claim: it took it off, unless a claimer took it on.
  val leftReleases = or { st.cancelled, st.refused } implies not(st.owners.contains(HUB))

  // Once the claimer confirms it recorded the space, the hub's machine
  // keeps no record of the assignee.
  val handedOver = MACHINES.forall(m =>
    (st.space.get(m) and st.row == NoRow) implies not(st.owners.contains(HUB)))

  // A start the user ended where it ran never runs again, nor waits in the
  // pool, save one ended before its claim recorded the launch (#4587).
  val endStands = (st.ended and not(st.endedUnrecorded)) implies and {
    not(inPool(st)),
    MACHINES.forall(m => st.launch.get(m) == NoLaunch),
  }

  // A start a move took on is never offered again.
  val moveStands = st.moved implies not(inPool(st))

  // A stopped start runs nowhere: no machine holds a claim or a launch of
  // it.
  val stopHolds = st.row == Stopped implies
    MACHINES.forall(m => st.launch.get(m) == NoLaunch and st.step.get(m) != Claimed and st.step.get(m) != Recorded)

  // A recording run again removes no space something keeps here.
  val keptStays = MACHINES.forall(m =>
    (st.kept.get(m) and st.step.get(m) == Claimed) implies st.space.get(m))

  // The hub keeps the number of a space its machine confirmed and has yet
  // to list while the machine has it or its removal record, whatever report
  // reaches it late and whatever changes between the report's reads.
  val numberKept = MACHINES.forall(m =>
    ((st.space.get(m) or st.removalRecord.get(m)) and st.owed == m) implies st.keptFor == m)

  // A confirmation leaves the claim of the machine the space moved to.
  val moveKeepsClaim = st.moved implies st.claimFor == DEST

  // The start's bid window keeps a bid only of a machine whose claim still
  // bids, so a grant never goes to room the machine released.
  val keptBidsClaim = MACHINES.forall(m => keepsBid(st, m) implies st.step.get(m) == Bidding)

  val invariants = and {
    keptBidsClaim,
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
  }

  // ---- Scenarios

  // A machine bids for the start, wins it, records it and runs its agent.
  run aClaimedStartRunsWhereItIsClaimedTest =
    init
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

  // A stopped start goes to a machine once it is resumed.
  run aResumedStartIsClaimedTest =
    init
      .then(stop)
      .then(resumeStopped)
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .expect(st.row == Granted("m1"))

  // A bid that a stop overtakes loses, and frees its claim.
  run aStopOvertakesABidTest =
    init
      .then(bid("m1"))
      .then(stop)
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .expect(st.row == Stopped and st.step.get("m1") == NoClaim)

  // Removing a stopped start takes its assignee off.
  run aRemovedStoppedStartTakesItsAssigneeOffTest =
    init
      .then(stop)
      .then(cancel)
      .expect(not(st.assigned) and st.row == NoRow)

  // A cancelled start's assignee goes with it.
  run aCancelledStartTakesItsAssigneeOffTest =
    init
      .then(cancel)
      .expect(not(st.assigned))

  // A claimer that refuses the start leaves the hub to take its assignee
  // off.
  run aRefusedStartTakesItsAssigneeOffTest =
    init
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(refuse("m1"))
      .expect(not(st.assigned) and st.owners == Set())

  // A launch the user cancels before the grant is confirmed stays
  // cancelled: the grant only confirms.
  run aCancelledLaunchStaysCancelledTest =
    init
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

  // A space whose recording a crash cut off, and that something kept since,
  // is not recorded again.
  run aKeptSpaceIsNotRecordedAgainTest =
    init
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(grant("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", false))
      .then(keep("m1"))
      .then(takeOn("m1"))
      .then(keepCutOff("m1"))
      .expect(st.space.get("m1") and st.row == NoRow and st.step.get("m1") == NoClaim)

  // A space removed before any report listed it gives up its claim and
  // number once its removal record goes: the second report on a link has
  // heard an answer later than the claim.
  run aSpaceRemovedBeforeItsFirstListingReleasesItsNumberTest =
    init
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

  // A report written before the machine recorded the space, which the hub
  // takes after the confirmation, releases nothing.
  run aReportWrittenBeforeTheConfirmationKeepsTheNumberTest =
    init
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

  // A space removed while a report reads its summaries, and restored
  // before the hub takes it, keeps its claim and number: the report's one
  // read of what it holds found the space.
  run aSpaceRemovedAndRestoredWhileAReportIsWrittenKeepsItsNumberTest =
    init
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

  // A won start prepares in the slot its bid held: the machine's own work
  // finds no room until its agent starts.
  run aWonStartPreparesInTheSlotItsBidHeldTest =
    init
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

  // A machine whose own work fills its slot bids without pausing it, loses
  // to a machine with a free slot, and keeps its work running.
  run aBidBesideRunningWorkLosesToAFreeSlotAndPausesNothingTest =
    init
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

  // A won start beside the machine's own work has that work make room,
  // then starts.
  run aWonStartMakesRoomThenStartsTest =
    init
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

  // A bid another machine's grant beat drops its claim, which frees its
  // slot for the machine's own work.
  run aLostBidFreesItsSlotTest =
    init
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

  // A bid the hub answered pending stays in its window, and wins once the
  // window grants it; the machine bids again meanwhile.
  run aPendingBidWinsFromItsWindowTest =
    init
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .expect(keepsBid(st, "m1") and st.step.get("m1") == Bidding)
      .then(grant("m1"))
      .expect(st.row == Granted("m1") and not(keepsBid(st, "m1")))

  // The hub withdraws the bid that came on a link once it sees the link
  // end, and the claim, whose bid stood pending, bids again on its new
  // link.
  run anEndedLinkWithdrawsItsBidTest =
    init
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(dropLink("m1", false))
      .then(hubEndsLink("m1"))
      .expect(not(keepsBid(st, "m1")) and st.step.get("m1") == Bidding)
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .expect(st.bidOn.get("m1") == 1)

  // A bid call the hub handles once it saw its link end joins no window.
  run aCallFromAnEndedLinkJoinsNoWindowTest =
    init
      .then(bid("m1"))
      .then(dropLink("m1", true))
      .then(hubEndsLink("m1"))
      .then(keepBid("m1", true))
      .expect(not(keepsBid(st, "m1")) and st.step.get("m1") == Bidding)

  // A claim whose bid stood pending keeps its slot when a later call never
  // reaches the hub, which may not yet have seen the link end and still
  // keeps that bid.
  run aPendingBidHoldsItsClaimThroughACallThatNeverLeftTest =
    init
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(dropLink("m1", false))
      .then(rebid("m1"))
      .then(dropLink("m1", false))
      .expect(keepsBid(st, "m1") and st.mayKeep.get("m1"))
      .then(dropBid("m1").fail())

  // A bid whose call never reached the hub drops its claim at once.
  run aBidThatNeverLeftDropsItsClaimTest =
    init
      .then(bid("m1"))
      .then(dropLink("m1", false))
      .then(dropBid("m1"))
      .expect(st.step.get("m1") == NoClaim)

  // A bid on a stopped start ends at once and takes the machine's kept bid
  // with it, so after `shoal resume` the window keeps none of it.
  run aStoppedStartKeepsNoBidOnceItResumesTest =
    init
      .then(bid("m1"))
      .then(keepBid("m1", true))
      .then(stop)
      .then(rebid("m1"))
      .then(keepBid("m1", true))
      .then(dropBid("m1"))
      .then(resumeStopped)
      .expect(st.row == Waiting and not(keepsBid(st, "m1")) and st.step.get("m1") == NoClaim)
}
