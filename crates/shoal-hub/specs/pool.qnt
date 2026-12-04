// One start in the hub's pool, as docs/design/hub.md (The pool) describes
// it: the hub's row, its grant and the receipt of the caller's send, and on
// each machine that may claim it the claim's step, the space, its launch
// and what keeps the space there. Each action names the code it models in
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

  // The pool's row of the start (`hub_pool`).
  type Row = NoRow | Waiting | Granted(str)

  // A machine's claim of the start (`claims::Step`), none without one.
  type Step = NoClaim | Claimed | Recorded

  // The start's launch on a machine: none, waiting in the queue, or
  // admitted, which starts its agent.
  type Launch = NoLaunch | Queued | Admitted

  type State = {
    row: Row,
    // The machines the pool keeps a receipt of a send from.
    receipts: Set[str],
    // The machine the hub keeps the space's number for, once it confirmed
    // it recorded the space, until it lists it (`keep_number_for_claim`).
    keptFor: str,
    // The machines whose latest report lists the space.
    listedOn: Set[str],
    step: str -> Step,
    space: str -> bool,
    launch: str -> Launch,
    paused: str -> bool,
    // Something keeps the space on its machine: a hold, a done mark or a
    // space below (`kept_here`).
    kept: str -> bool,
    // Whether the start's issue has its assignee, and the machine whose
    // start added it, which owns it: a start that finds it there adds none
    // and owns none.
    assigned: bool,
    assignedBy: str,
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
  }

  var st: State

  action init = all {
    st' = {
      row: Waiting,
      receipts: Set(CALLER),
      keptFor: NONE,
      listedOn: Set(),
      step: MACHINES.mapBy(_ => NoClaim),
      space: MACHINES.mapBy(_ => false),
      launch: MACHINES.mapBy(_ => NoLaunch),
      paused: MACHINES.mapBy(_ => false),
      kept: MACHINES.mapBy(_ => false),
      assigned: false,
      assignedBy: NONE,
      callerSending: true,
      cancelled: false,
      refused: false,
      ended: false,
      endedUnrecorded: false,
      moved: false,
    },
  }

  def grantedTo(m: str): bool = st.row == Granted(m)

  // A start that runs on `m` adds the issue's assignee where it has none.
  def assignedOn(s: State, m: str): State =
    if (s.assigned) s else { ...s, assigned: true, assignedBy: m }

  // Removing the space on `m` removes the assignee its start added.
  def unassignedOn(s: State, m: str): State =
    if (s.assignedBy == m) { ...s, assigned: false, assignedBy: NONE } else s

  // ---- The hub (`records.rs`)

  // `confirm`: the row granted to `m` goes, and where `m` recorded the
  // space the hub keeps its number for `m`.
  def confirmed(s: State, m: str, recorded: bool): State =
    if (s.row != Granted(m)) s
    else { ...s,
      row: NoRow,
      receipts: s.receipts.exclude(Set(m)),
      keptFor: if (recorded) m else s.keptFor,
    }

  // `queue cancel` takes a waiting start out of the pool.
  action cancel = all {
    st.row == Waiting,
    st' = { ...st, row: NoRow, cancelled: true },
  }

  // `claim`: the hub grants the waiting start to `m`, which admits new work
  // and has no claim of it (`claim_next`). The machine records the grant
  // as it reads its grants, so a lost answer changes nothing more.
  action claim(m: str): bool = all {
    st.row == Waiting,
    st.step.get(m) == NoClaim,
    not(st.paused.get(m)),
    st' = { ...st, row: Granted(m) },
  }

  // A machine reports its spaces, which lists the space under it while it
  // has it; a listing ends the number the hub kept for it.
  action report(m: str): bool = all {
    st' = { ...st,
      listedOn: if (st.space.get(m)) st.listedOn.union(Set(m)) else st.listedOn.exclude(Set(m)),
      keptFor: if (st.space.get(m) and st.keptFor == m) NONE else st.keptFor,
    },
  }

  // The caller tells the hub it sends the start no more (`sent_task`).
  action callerSent = all {
    st.callerSending,
    st' = { ...st, callerSending: false, receipts: st.receipts.exclude(Set(CALLER)) },
  }

  // ---- A claimer recording its grant (`record_granted`)

  // It records its claim before anything else.
  action recordClaim(m: str): bool = all {
    grantedTo(m),
    st.step.get(m) == NoClaim,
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
    st' = { ...confirmed(st, m, true), step: st.step.set(m, NoClaim) },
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

  action admit(m: str): bool = all {
    st.space.get(m),
    st.launch.get(m) == Queued,
    not(st.paused.get(m)),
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
      ended: true,
      endedUnrecorded: st.endedUnrecorded or (grantedTo(m) and st.step.get(m) != Recorded),
    },
  }

  // The user starts an agent in the space again, as `shoal start --in`
  // does, once its launch is gone.
  action startAgain(m: str): bool = all {
    st.space.get(m),
    st.launch.get(m) == NoLaunch,
    st' = { ...assignedOn(st, m), launch: st.launch.set(m, Queued), ended: false },
  }

  // `shoal move` takes the space, with its launch, to where it lives on.
  // Its record refuses a space whose claim a crash cut off at `Claimed`,
  // which a recording run again replaces (`claimed_space_unsettled`).
  action moveAway(m: str): bool = all {
    st.space.get(m),
    st.step.get(m) != Claimed,
    st' = { ...st,
      space: st.space.set(m, false),
      launch: st.launch.set(m, NoLaunch),
      kept: st.kept.set(m, false),
      moved: true,
    },
  }

  action pause(m: str): bool = all {
    not(st.paused.get(m)),
    st' = { ...st, paused: st.paused.set(m, true) },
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
    callerSent,
    nondet m = MACHINES.oneOf()
    nondet answered = Set(true, false).oneOf()
    any {
      claim(m),
      report(m),
      recordClaim(m),
      runStart(m, answered),
      runAgain(m),
      recordRecorded(m),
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

  // The start's agent runs on one machine at most.
  val oneAgent = MACHINES.filter(m => st.launch.get(m) == Admitted).size() <= 1

  // A start that waits in the pool has no space on any machine, and one
  // granted to a machine none on another.
  val oneRecord = MACHINES.forall(m => st.space.get(m) implies match st.row {
    | Waiting => false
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

  // A start that waits or runs on a machine keeps its issue's assignee.
  val assignedWhileOn = MACHINES.forall(m =>
    (st.space.get(m) and st.launch.get(m) != NoLaunch) implies st.assigned)

  // A start the user ended where it ran never runs again, nor waits in the
  // pool, save one ended before its claim recorded the launch (#4587).
  val endStands = (st.ended and not(st.endedUnrecorded)) implies and {
    st.row != Waiting,
    MACHINES.forall(m => st.launch.get(m) == NoLaunch),
  }

  // A start a move took on is never offered again.
  val moveStands = st.moved implies st.row != Waiting

  // A recording run again removes no space something keeps here.
  val keptStays = MACHINES.forall(m =>
    (st.kept.get(m) and st.step.get(m) == Claimed) implies st.space.get(m))

  val invariants = and {
    keptStays,
    moveStands,
    oneAgent,
    oneRecord,
    cancelStands,
    endStands,
    neverLost,
    assignedWhileOn,
  }

  // ---- Scenarios

  // A machine claims the start, records it and runs its agent.
  run aClaimedStartRunsWhereItIsClaimedTest =
    init
      .then(claim("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(confirmRecorded("m1"))
      .then(admit("m1"))
      .expect(st.row == NoRow and st.launch.get("m1") == Admitted)

  // A launch the user cancels before the grant is confirmed stays
  // cancelled: the grant only confirms.
  run aCancelledLaunchStaysCancelledTest =
    init
      .then(claim("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", true))
      .then(recordRecorded("m1"))
      .then(endHere("m1"))
      .then(confirmRecorded("m1"))
      .then(settleForget("m1"))
      .expect(st.row == NoRow and st.launch.get("m1") == NoLaunch)

  // A space whose recording a crash cut off, and that something kept since,
  // is not recorded again.
  run aKeptSpaceIsNotRecordedAgainTest =
    init
      .then(claim("m1"))
      .then(recordClaim("m1"))
      .then(runStart("m1", false))
      .then(keep("m1"))
      .then(keepCutOff("m1"))
      .expect(st.space.get("m1") and st.row == NoRow and st.step.get("m1") == NoClaim)
}
