module approvals {

  type Kind = Action | Merge | Push

  type Status = Pending | Approved | Denied | Outdated | Withdrawn

  type Decider = ParentDecides | UserDecides

  type Approver = Nobody | TheGate | TheParent | TheUser

  type Notice = Unannounced | ToldParent | ToldUser

  // Models `GateStep`.
  type Gate = NoGate | Deciding | Allowed | Unapplied | Unjudged | Escalated

  type Request = {
    commit: int,
    status: Status,
    active: bool,
    routed: bool,
    decider: Decider,
    released: bool,
    gate: Gate,
    operation: int,
    approver: Approver,
    uses: int,
    usedElsewhere: bool,
    left: bool,
    told: Notice,
    decisionTold: bool,
  }

  type Stage = Reserved | Recorded | Started | Pushing | Landed | Failed | Ended

  type Worker = { request: int, stage: Stage }

  type State = {
    kind: Kind,
    gated: bool,
    parentAgent: bool,
    parentDirect: bool,
    moved: bool,
    passingOn: bool,
    parentElsewhere: bool,
    head: int,
    remote: int,
    requests: int -> Request,
    workers: int -> Worker,
    announcing: Set[int],
    carrying: Set[int],
    pushing: Set[int],
    inFlight: Set[int],
  }

  val MAX_COMMIT = 2
  val MAX_REQUESTS = 3
  val MAX_WORKERS = 3
  val KEYS = 0.to(MAX_REQUESTS - 1)
  val WORKERS = 0.to(MAX_WORKERS - 1)

  var st: State

  pure def asked(commit: int): Request = {
    commit: commit,
    status: Pending,
    active: true,
    routed: false,
    decider: UserDecides,
    released: false,
    gate: NoGate,
    operation: -1,
    approver: Nobody,
    uses: 0,
    usedElsewhere: false,
    left: false,
    told: Unannounced,
    decisionTold: false,
  }

  pure def started(kind: Kind, gated: bool, parentAgent: bool, parentDirect: bool,
      parentElsewhere: bool): State = {
    kind: kind,
    gated: gated,
    parentAgent: parentAgent,
    parentDirect: parentDirect,
    moved: false,
    passingOn: false,
    parentElsewhere: parentElsewhere,
    head: 0,
    remote: -1,
    requests: Map(),
    workers: Map(),
    announcing: Set(),
    carrying: Set(),
    pushing: Set(),
    inFlight: Set(),
  }

  action initWith(kind: Kind, gated: bool, parentAgent: bool, parentDirect: bool): bool =
    st' = started(kind, gated, parentAgent, parentDirect, false)

  action init = {
    nondet kind = Set(Action, Merge, Push).oneOf()
    nondet gated = Set(true, false).oneOf()
    nondet parentAgent = Set(true, false).oneOf()
    nondet parentDirect = Set(true, false).oneOf()
    nondet parentElsewhere = Set(true, false).oneOf()
    st' = started(kind, gated, parentAgent, parentDirect, parentElsewhere)
  }


  pure def made(s: State, k: int): bool = s.requests.keys().contains(k)

  pure def pending(s: State, k: int): bool =
    made(s, k) and s.requests.get(k).status == Pending

  pure def current(s: State): Set[int] =
    s.requests.keys().filter(k => s.requests.get(k).active)

  // Models `ensure_not_pushing`.
  pure def runsPush(s: State, k: int): bool =
    s.pushing.contains(s.requests.get(k).operation)

  pure def awaitingLaunch(stage: Stage): bool = stage == Reserved or stage == Recorded

  pure def claimFree(s: State): bool =
    not(s.workers.keys().exists(w => awaitingLaunch(s.workers.get(w).stage)))


  pure def change(s: State, k: int, r: Request): State =
    { ...s, requests: s.requests.set(k, r) }

  // Models `close`.
  pure def closed(s: State, k: int, status: Status): State =
    change(s, k, { ...s.requests.get(k), status: status, active: false, left: true })

  // Models `retire`.
  pure def retired(s: State, k: int): State = {
    val r = s.requests.get(k)
    if (r.status == Pending or r.status == Approved or r.status == Denied)
      closed(s, k, Outdated)
    else s
  }

  // Models `check`.
  pure def recorded(s: State): State = {
    val k = s.requests.keys().size()
    if (k >= MAX_REQUESTS) s
    else { ...s, requests: s.requests.put(k, asked(s.head)), announcing: s.announcing.union(Set(k)) }
  }

  pure def used(s: State, k: int, at: int): State = {
    val r = s.requests.get(k)
    change(s, k, { ...r, uses: r.uses + 1, usedElsewhere: r.usedElsewhere or r.commit != at })
  }

  // Models `routing::decide`.
  pure def decided(s: State, k: int, status: Status, by: Approver): State = {
    val r = s.requests.get(k)
    change(s, k, { ...r, status: status, left: true, decisionTold: true,
      approver: if (status == Approved) by else r.approver })
  }

  pure def reservePush(s: State, k: int, by: Approver): State =
    if (s.head != s.requests.get(k).commit) retired(s, k)
    else {
      val w = s.workers.keys().size()
      val approved = change(s, k, { ...s.requests.get(k), approver: by })
      { ...approved,
        workers: s.workers.put(w, { request: k, stage: Reserved }),
        pushing: s.pushing.union(Set(w)),
      }
    }

  pure def workerRoom(s: State): bool = s.workers.keys().size() < MAX_WORKERS

  // Models `decide_approval`, `ensure_merge_current`.
  pure def approved(s: State, k: int, by: Approver): State =
    if (s.kind == Push) reservePush(s, k, by)
    else if (s.kind == Merge and s.head != s.requests.get(k).commit) retired(s, k)
    else decided(s, k, Approved, by)

  pure def denied(s: State, k: int): State =
    if (s.kind == Push) closed(s, k, Denied) else decided(s, k, Denied, Nobody)

  pure def mayDecide(s: State, k: int): bool =
    s.kind != Push or (claimFree(s) and not(runsPush(s, k)))

  // Models `nearest_holder`.
  pure def nearest(s: State): Decider =
    if (not(s.moved) and s.parentAgent and s.parentDirect) ParentDecides else UserDecides

  pure def noticeOf(decider: Decider): Notice =
    if (decider == ParentDecides) ToldParent else ToldUser

  // Models `routing::route`.
  pure def routedTo(r: Request, decider: Decider): Request =
    { ...r, routed: true, decider: decider, told: noticeOf(decider) }

  pure def routed(s: State, k: int, decider: Decider): State = {
    val sent = change(s, k, routedTo(s.requests.get(k), decider))
    if (decider == ParentDecides and s.parentElsewhere)
      { ...sent, inFlight: sent.inFlight.union(Set(k)) }
    else sent
  }


  // Models `request_action`.
  pure def actionAsks(s: State): State = {
    val cur = current(s)
    if (cur.exists(k => s.requests.get(k).status == Approved)) {
      val k = cur.filter(k => s.requests.get(k).status == Approved).getOnlyElement()
      used(usedUp(s, k), k, s.requests.get(k).commit)
    } else if (cur.exists(k => s.requests.get(k).status == Pending))
      { ...s, announcing: s.announcing.union(cur) }
    else if (cur != Set()) s
    else recorded(s)
  }

  // Models `release`, `use_up`.
  pure def usedUp(s: State, k: int): State =
    change(s, k, { ...s.requests.get(k), active: false })

  // Models `request_merge`.
  pure def mergeAsks(s: State): State = {
    val cur = current(s)
    val stale = cur.filter(k => s.requests.get(k).commit != s.head)
    val kept = stale.fold(s, (t, k) => retired(t, k))
    val same = cur.exclude(stale)
    if (same.exists(k => s.requests.get(k).status == Approved)) {
      val k = same.getOnlyElement()
      used(usedUp(kept, k), k, s.head)
    } else if (same.exists(k => s.requests.get(k).status == Pending))
      { ...kept, announcing: kept.announcing.union(same) }
    else if (same != Set()) kept
    else recorded(kept)
  }

  // Models `propose_push`.
  pure def pushAsks(s: State): State = {
    val cur = current(s)
    val same = cur.filter(k => s.requests.get(k).commit == s.head)
    if (same != Set()) s
    else recorded(cur.fold(s, (t, k) => retired(t, k)))
  }

  // Models `ensure_workspace_not_pushing`.
  action agentAsks = all {
    if (st.kind == Push)
      all {
        claimFree(st),
        st.requests.keys().forall(k => not(pending(st, k) and runsPush(st, k))),
        st' = pushAsks(st),
      }
    else if (st.kind == Merge) st' = mergeAsks(st)
    else st' = actionAsks(st),
  }

  action agentCommits = all {
    st.head < MAX_COMMIT,
    st' = { ...st, head: st.head + 1 },
  }

  // Models `record_withdrawal`.
  action agentWithdraws(k: int): bool = all {
    pending(st, k),
    mayDecide(st, k),
    st' = closed(st, k, Withdrawn),
  }


  // Models `notify_approval`, `announce_again`.
  pure def announced(s: State, k: int): State = {
    val r = s.requests.get(k)
    val rest = { ...s, announcing: s.announcing.exclude(Set(k)) }
    if (r.status != Pending or r.gate == Deciding) rest
    else if (r.routed) routed(rest, k, r.decider)
    else if (r.gate == NoGate and r.operation == -1 and s.gated) change(rest, k, { ...r, gate: Deciding })
    else routed(rest, k, nearest(s))
  }

  action announce(k: int): bool = all {
    st.announcing.contains(k),
    st' = announced(st, k),
  }

  // Models `escalate_approval`.
  action parentEscalates(k: int): bool = all {
    pending(st, k),
    st.parentAgent,
    st.requests.get(k).routed,
    st.requests.get(k).decider == ParentDecides,
    st' = change(st, k, routedTo(st.requests.get(k), UserDecides)),
  }

  action parentMachineTakes(k: int): bool = all {
    st.inFlight.contains(k),
    st' = { ...st, inFlight: st.inFlight.exclude(Set(k)) },
  }

  // Models `hand_back_refused`.
  action parentMachineRefuses(k: int): bool = all {
    st.inFlight.contains(k),
    val rest = { ...st, inFlight: st.inFlight.exclude(Set(k)) }
    val r = st.requests.get(k)
    st' = if (pending(st, k) and r.routed and r.decider == ParentDecides)
        change(rest, k, routedTo(r, UserDecides))
      else rest,
  }

  // Models `release_decided_by`.
  action parentStops = all {
    st.parentAgent,
    val released = st.requests.keys().mapBy(k => {
      val r = st.requests.get(k)
      if (r.status == Pending and r.decider == ParentDecides)
        { ...r, decider: UserDecides, released: true }
      else r
    })
    st' = { ...st, parentAgent: false, requests: released },
  }

  // Models `pass_on_released`, `pass_on_left_released`.
  action releasedPassesOn(k: int): bool = all {
    pending(st, k),
    st.requests.get(k).released,
    st' = change(st, k, { ...routedTo(st.requests.get(k), UserDecides), released: false }),
  }

  action parentStarts = all {
    not(st.parentAgent),
    st' = { ...st, parentAgent: true },
  }

  // Models `tree::reparent`.
  action reparents = all {
    not(st.moved),
    st' = { ...st, moved: true, passingOn: true },
  }

  // Models `pass_on_moved`.
  action movedRequestsPassOn = all {
    st.passingOn,
    val passed = st.requests.keys().mapBy(k => {
      val r = st.requests.get(k)
      if (r.status == Pending and r.routed and r.decider == ParentDecides) routedTo(r, UserDecides) else r
    })
    st' = { ...st, passingOn: false, requests: passed },
  }


  // Models `decide_approval`.
  action userDecides(k: int, approve: bool): bool = all {
    pending(st, k),
    mayDecide(st, k),
    (approve and st.kind == Push) implies workerRoom(st),
    st' = if (approve) approved(st, k, TheUser) else denied(st, k),
  }

  // Models `decide_routed_approval`.
  action parentDecides(k: int, approve: bool): bool = all {
    pending(st, k),
    mayDecide(st, k),
    st.parentAgent,
    st.requests.get(k).routed,
    st.requests.get(k).decider == ParentDecides,
    approve implies st.parentDirect,
    (approve and st.kind == Push) implies workerRoom(st),
    st' = if (approve) approved(st, k, TheParent) else denied(st, k),
  }


  pure def withGate(s: State, k: int): bool = and {
    pending(s, k),
    s.requests.get(k).gate == Deciding,
    s.kind == Push implies claimFree(s),
  }

  // Models `gated::allow`.
  action gateAllows(k: int): bool = all {
    withGate(st, k),
    st' = { ...change(st, k, { ...st.requests.get(k), gate: Allowed }),
      carrying: st.carrying.union(Set(k)) },
  }

  // Models `gated::deny`.
  action gateDenies(k: int): bool = all {
    withGate(st, k),
    st' = closed(st, k, Denied),
  }

  // Models `gated::escalate`.
  action gateEscalates(k: int): bool = all {
    withGate(st, k),
    st' = { ...change(st, k, { ...st.requests.get(k), gate: Escalated }),
      announcing: st.announcing.union(Set(k)) },
  }

  // Models `carry_out_allow`.
  action gateCarriesOut(k: int): bool = all {
    st.carrying.contains(k),
    st.kind == Push implies (claimFree(st) and workerRoom(st)),
    val rest = { ...st, carrying: st.carrying.exclude(Set(k)) }
    st' = if (not(pending(st, k))) rest
      else if (st.kind == Push and runsPush(st, k))
        { ...change(rest, k, { ...st.requests.get(k), gate: Unapplied }),
          announcing: st.announcing.union(Set(k)) }
      else approved(rest, k, TheGate),
  }


  pure def staged(s: State, w: int, stage: Stage): State =
    { ...s, workers: s.workers.set(w, { ...s.workers.get(w), stage: stage }) }

  action operationRecorded(w: int): bool = all {
    st.pushing.contains(w),
    st.workers.get(w).stage == Reserved,
    val k = st.workers.get(w).request
    val r = st.requests.get(k)
    val gate = if (r.gate == Deciding) Unjudged else r.gate
    st' = change(staged(st, w, Recorded), k, { ...r, operation: w, gate: gate }),
  }

  action launchFails(w: int): bool = all {
    st.pushing.contains(w),
    val worker = st.workers.get(w)
    val k = worker.request
    val dropped = { ...staged(st, w, Ended), pushing: st.pushing.exclude(Set(w)) }
    all {
      awaitingLaunch(worker.stage),
      st' = if (worker.stage == Reserved) dropped
        else change(dropped, k, { ...st.requests.get(k), operation: -1 }),
    },
  }

  action launchWorker(w: int): bool = all {
    st.pushing.contains(w),
    st.workers.get(w).stage == Recorded,
    st' = staged(st, w, Started),
  }

  // Models `push_approved`, `PushStarted`.
  action pushStarts(w: int): bool = all {
    st.workers.keys().contains(w),
    st.workers.get(w).stage == Started,
    st' = staged(st, w, if (st.pushing.contains(w)) Pushing else Ended),
  }

  action pushLands(w: int): bool = all {
    st.workers.keys().contains(w),
    st.workers.get(w).stage == Pushing,
    val k = st.workers.get(w).request
    val commit = st.requests.get(k).commit
    all {
      st.remote <= commit,
      val moved = if (st.remote < commit) used(st, k, commit) else st
      st' = { ...staged(moved, w, Landed), remote: commit },
    },
  }

  action pushFails(w: int): bool = all {
    st.workers.keys().contains(w),
    st.workers.get(w).stage == Pushing,
    st' = staged(st, w, Failed),
  }

  // Models `Pushed`.
  action pushReports(w: int): bool = all {
    claimFree(st),
    st.workers.keys().contains(w),
    val worker = st.workers.get(w)
    val k = worker.request
    val reported = and {
      st.requests.get(k).operation == w,
      worker.stage == Failed or st.pushing.contains(w),
    }
    val ended = { ...staged(st, w, Ended), pushing: st.pushing.exclude(Set(w)) }
    all {
      worker.stage == Landed or worker.stage == Failed,
      st' = if (not(reported and pending(st, k))) ended
        else if (worker.stage == Landed)
          closed(change(ended, k, { ...st.requests.get(k), operation: -1 }), k, Approved)
        else change(ended, k, { ...st.requests.get(k), operation: -1 }),
    },
  }


  // Models `forget_pushes`, `carry_out_stranded_allows`.
  action daemonRestarts = all {
    val forgotten = st.requests.keys().mapBy(k => {
      val r = st.requests.get(k)
      if (r.status == Pending) { ...r, operation: -1 } else r
    })
    val stranded = forgotten.keys().filter(k => {
      val r = forgotten.get(k)
      r.status == Pending and r.gate == Allowed
    })
    val workers = st.workers.keys().mapBy(w => {
      val worker = st.workers.get(w)
      if (awaitingLaunch(worker.stage)) { ...worker, stage: Ended } else worker
    })
    st' = { ...st, workers: workers, requests: forgotten, announcing: Set(),
      carrying: stranded, pushing: Set() },
  }

  action step = any {
    agentAsks,
    agentCommits,
    parentStops,
    parentStarts,
    reparents,
    movedRequestsPassOn,
    daemonRestarts,
    nondet k = KEYS.oneOf()
    any {
      agentWithdraws(k),
      announce(k),
      releasedPassesOn(k),
      parentMachineTakes(k),
      parentMachineRefuses(k),
      parentEscalates(k),
      gateAllows(k),
      gateDenies(k),
      gateEscalates(k),
      gateCarriesOut(k),
      nondet approve = Set(true, false).oneOf()
      any { userDecides(k, approve), parentDecides(k, approve) },
    },
    nondet w = WORKERS.oneOf()
    any { operationRecorded(w), launchFails(w), launchWorker(w),
      pushStarts(w), pushLands(w), pushFails(w), pushReports(w) },
  }


  pure def every(s: State, holds: Request => bool): bool =
    s.requests.keys().forall(k => holds(s.requests.get(k)))

  val approvalUsedOnce = every(st, r => r.uses <= 1)

  val usedAtItsCommit = every(st, r => not(r.usedElsewhere))

  val usedOnlyWhenApproved = every(st, r => r.uses > 0 implies and {
    r.approver != Nobody,
    r.approver == TheParent implies st.parentDirect,
    r.approver == TheGate implies st.gated,
  })

  val pushesOnlyApprovedCommits =
    st.remote == -1
      or st.requests.keys().exists(k => {
        val r = st.requests.get(k)
        r.commit == st.remote and r.approver != Nobody
      })

  val oneCurrentRequest = current(st).size() <= 1

  val decidedStaysDecided = every(st, r => r.left implies r.status != Pending)

  val gateDecidesFirst = every(st, r => r.gate == Deciding implies not(r.routed))

  val routedToAnAgent = every(st, r =>
    (r.status == Pending and r.routed and r.decider == ParentDecides) implies st.parentAgent)

  val announcedToItsDecider = every(st, r =>
    (r.status == Pending and r.routed and r.decider == ParentDecides) implies r.told == ToldParent)

  val decisionsAreTold = every(st, r =>
    (r.status == Approved or r.status == Denied) and st.kind != Push and r.gate != Deciding
      implies r.decisionTold)

  val aRunningPushKeepsItsRequest = st.pushing.forall(w => pending(st, st.workers.get(w).request))

  val aPushLeavesTheGate = every(st, r =>
    (r.status == Pending and r.gate == Deciding) implies r.operation == -1)

  val aMoveLeavesNoRequestWithTheOldParent = (st.moved and not(st.passingOn)) implies
    every(st, r => (r.status == Pending and r.routed) implies r.decider != ParentDecides)

  val aReleasedRequestWaitsAboveItsParent = every(st, r =>
    (r.status == Pending and r.released) implies r.decider == UserDecides)

  val aKnownPushNeedsItsRecord = st.pushing.forall(w => {
    val worker = st.workers.get(w)
    worker.stage != Reserved implies st.requests.get(worker.request).operation == w
  })

  val invariants = and {
    aKnownPushNeedsItsRecord,
    aReleasedRequestWaitsAboveItsParent,
    aMoveLeavesNoRequestWithTheOldParent,
    approvalUsedOnce,
    usedAtItsCommit,
    usedOnlyWhenApproved,
    pushesOnlyApprovedCommits,
    oneCurrentRequest,
    decidedStaysDecided,
    gateDecidesFirst,
    routedToAnAgent,
    announcedToItsDecider,
    decisionsAreTold,
    aRunningPushKeepsItsRequest,
    aPushLeavesTheGate,
  }


  run aRefusedAnnouncementGoesToTheUserTest =
    (st' = started(Action, false, true, true, true))
      .then(agentAsks)
      .then(announce(0))
      .expect(st.inFlight.contains(0))
      .then(parentMachineRefuses(0))
      .expect(st.requests.get(0).decider == UserDecides and st.requests.get(0).told == ToldUser)

  run aLateRefusalLeavesAWithdrawnRequestTest =
    (st' = started(Action, false, true, true, true))
      .then(agentAsks)
      .then(announce(0))
      .then(agentWithdraws(0))
      .then(parentMachineRefuses(0))
      .expect(st.requests.get(0).status == Withdrawn and st.requests.get(0).told == ToldParent)

  run anApprovedMergeMergesOnceTest =
    initWith(Merge, false, true, true)
      .then(agentAsks)
      .then(announce(0))
      .expect(st.requests.get(0).decider == ParentDecides)
      .then(parentDecides(0, true))
      .then(agentAsks)
      .expect(st.requests.get(0).uses == 1)
      .then(agentAsks)
      .expect(st.requests.get(0).uses == 1 and pending(st, 1) and invariants)

  run aNewCommitOutdatesAMergeTest =
    initWith(Merge, false, false, false)
      .then(agentAsks)
      .then(announce(0))
      .then(agentCommits)
      .then(userDecides(0, true))
      .expect(st.requests.get(0).status == Outdated)
      .then(agentAsks)
      .then(announce(1))
      .then(userDecides(1, true))
      .then(agentCommits)
      .then(agentAsks)
      .expect(st.requests.get(1).status == Outdated and st.requests.get(1).uses == 0
        and pending(st, 2) and invariants)

  run aFailedWriteOrLaunchLeavesThePushPendingTest =
    initWith(Push, false, false, false)
      .then(agentAsks)
      .then(userDecides(0, true))
      .then(launchFails(0))
      .expect(mayDecide(st, 0) and st.pushing == Set() and invariants)
      .then(userDecides(0, true))
      .then(operationRecorded(1))
      .then(launchFails(1))
      .expect(mayDecide(st, 0) and st.requests.get(0).operation == -1 and invariants)

  run aRestartBeforeLaunchDropsTheReservationTest =
    initWith(Push, false, false, false)
      .then(agentAsks)
      .then(userDecides(0, true))
      .then(operationRecorded(0))
      .then(daemonRestarts)
      .expect(st.workers.get(0).stage == Ended and mayDecide(st, 0) and invariants)

  run theGateLeavesAPushTheUserStartedTest =
    initWith(Push, true, false, false)
      .then(agentAsks)
      .then(announce(0))
      .expect(st.requests.get(0).gate == Deciding)
      .then(userDecides(0, true))
      .expect(not(withGate(st, 0)))
      .then(operationRecorded(0))
      .expect(st.requests.get(0).gate == Unjudged and not(withGate(st, 0)))
      .then(launchWorker(0))
      .then(pushStarts(0))
      .then(pushLands(0))
      .then(pushReports(0))
      .expect(st.requests.get(0).status == Approved and st.remote == 0 and invariants)

  run aFailedPushTheUserStartedWaitsForTheUserTest =
    initWith(Push, true, false, false)
      .then(agentAsks)
      .then(announce(0))
      .then(userDecides(0, true))
      .then(operationRecorded(0))
      .then(launchWorker(0))
      .then(pushStarts(0))
      .then(pushFails(0))
      .then(pushReports(0))
      .expect(pending(st, 0) and st.requests.get(0).gate == Unjudged)
      .expect(not(withGate(st, 0)) and mayDecide(st, 0) and invariants)

  run aLateAnnouncementLeavesAPushOffTheGateTest =
    initWith(Push, true, false, false)
      .then(agentAsks)
      .then(userDecides(0, true))
      .then(operationRecorded(0))
      .then(announce(0))
      .expect(st.requests.get(0).gate == NoGate and not(withGate(st, 0)) and invariants)

  run aRestartCarriesOutAnAllowWhosePushItForgotTest =
    initWith(Push, true, false, false)
      .then(agentAsks)
      .then(announce(0))
      .then(gateAllows(0))
      .then(gateCarriesOut(0))
      .then(operationRecorded(0))
      .then(launchWorker(0))
      .then(pushStarts(0))
      .then(daemonRestarts)
      .expect(st.carrying == Set(0) and st.requests.get(0).operation == -1)
      .then(gateCarriesOut(0))
      .then(operationRecorded(1))
      .then(launchWorker(1))
      .then(pushStarts(1))
      .then(pushLands(1))
      .then(pushReports(1))
      .expect(st.requests.get(0).status == Approved and st.remote == 0 and invariants)

  run aLostPushLeavesTheNewPushTest =
    initWith(Push, false, false, false)
      .then(agentAsks)
      .then(announce(0))
      .then(userDecides(0, true))
      .then(operationRecorded(0))
      .then(launchWorker(0))
      .then(pushStarts(0))
      .then(daemonRestarts)
      .then(userDecides(0, true))
      .then(operationRecorded(1))
      .then(launchWorker(1))
      .then(pushFails(0))
      .then(pushReports(0))
      .expect(st.requests.get(0).operation == 1 and runsPush(st, 0))
      .then(pushStarts(1))
      .then(pushLands(1))
      .then(pushReports(1))
      .expect(st.requests.get(0).status == Approved and st.remote == 0 and invariants)

  run aStrandedAllowIsCarriedOutAfterARestartTest =
    initWith(Merge, true, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(gateAllows(0))
      .then(daemonRestarts)
      .expect(st.carrying == Set(0))
      .then(gateCarriesOut(0))
      .expect(st.requests.get(0).status == Approved and st.requests.get(0).approver == TheGate)
      .then(agentAsks)
      .expect(st.requests.get(0).uses == 1 and invariants)

  run anEscalationReachesTheUserTest =
    initWith(Action, true, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(gateEscalates(0))
      .then(announce(0))
      .expect(st.requests.get(0).routed and st.requests.get(0).decider == ParentDecides)
      .then(parentEscalates(0))
      .expect(st.requests.get(0).decider == UserDecides)
      .then(userDecides(0, true))
      .then(agentAsks)
      .expect(st.requests.get(0).uses == 1 and not(st.requests.get(0).active) and invariants)

  run aStoppedParentPassesItsRequestsOnTest =
    initWith(Action, false, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(parentStops)
      .expect(st.requests.get(0).decider == UserDecides and invariants)
      .then(parentStarts)
      .expect(st.requests.get(0).decider == UserDecides)

  run aMovedRequestPassesOnAfterARestartTest =
    initWith(Action, false, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(reparents)
      .then(daemonRestarts)
      .expect(st.passingOn and st.requests.get(0).decider == ParentDecides)
      .then(movedRequestsPassOn)
      .expect(st.requests.get(0).decider == UserDecides and st.requests.get(0).told == ToldUser and invariants)

  run aReleasedRequestPassesOnAfterARestartTest =
    initWith(Action, false, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(parentStops)
      .then(daemonRestarts)
      .expect(st.requests.get(0).released and st.requests.get(0).decider == UserDecides)
      .then(parentStarts)
      .then(releasedPassesOn(0))
      .expect(not(st.requests.get(0).released) and st.requests.get(0).decider == UserDecides
        and st.requests.get(0).told == ToldUser and invariants)
}
