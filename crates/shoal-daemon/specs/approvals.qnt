// An approval request, from the command that records it to the use its
// approval lets: routed to the space above or given to the gate, escalated,
// withdrawn, outdated by a new commit and carried out, across daemon
// crashes. It spans coordination, which records and routes requests, links,
// which runs an approved push, and reviews, whose gate decides them.
// docs/design/permissions.md says what an approval promises, and
// docs/design/spaces.md where a request goes.
//
// One workspace's agent runs one kind of command, which the trace picks: an
// action a permission holds back, a merge, or a push. Its parent may have an
// agent, which may hold the permission that governs the command, and the
// user decides what no space above may. The parent may run on another
// machine, which may refuse an announcement after the routing committed.
// Resource grants, which a workspace keeps for later acquisitions by design,
// issue and PR proposals, the `decide` permission, the hub's other routes
// and the gate's limit of three denials are left out. A reparent moves the
// workspace to the top level, away from its parent, once.
module approvals {
  // ---- The command and who decides it

  // What the agent asks to do: an action, which binds no commit, or a merge
  // or a push of the commit it binds.
  type Kind = Action | Merge | Push

  type Status = Pending | Approved | Denied | Outdated | Withdrawn

  // Whom a routed request waits for: the parent's agent, or the user, for
  // whom space 0 holds a request no space above may decide.
  type Decider = ParentDecides | UserDecides

  // Who approved a request, which lets its command proceed.
  type Approver = Nobody | TheGate | TheParent | TheUser

  // Whom the latest announcement of a request reached.
  type Notice = Unannounced | ToldParent | ToldUser

  // The gate's step, `GateStep`, or none for a request the gate never had.
  type Gate = NoGate | Deciding | Allowed | Unapplied | Unjudged | Escalated

  type Request = {
    // The commit it binds. An action's is the head it was asked at, which
    // binds nothing.
    commit: int,
    status: Status,
    // The command finds it again: `current` reads only active requests.
    active: bool,
    routed: bool,
    decider: Decider,
    // The parent's stop released it to the user, and its record names where
    // the walk for a new decider goes on, until it passes on.
    released: bool,
    gate: Gate,
    // The worker of the push its approval started, which its record names,
    // or -1 for none.
    operation: int,
    // Ghosts: who approved it, how often its command proceeded, whether one
    // of those uses was at another commit, whether it ever left pending,
    // whom it was announced to, and whether its decision was told to the
    // requester.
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
    // The requesting space's permission for the command is `gate`.
    gated: bool,
    parentAgent: bool,
    // The parent holds the permission that governs the command at `direct`.
    parentDirect: bool,
    // A reparent moved the workspace to the top level, so its parent is no
    // longer above it, and recorded the work of passing its requests on,
    // which the store keeps until the work ends.
    moved: bool,
    passingOn: bool,
    // The parent runs on another machine, so its announcements go through
    // the hub.
    parentElsewhere: bool,
    // The workspace's head, and the commit the remote's ref holds, -1 for
    // none. Commits follow one another, so a push of a lower commit than the
    // remote holds is no fast-forward.
    head: int,
    remote: int,
    // By key, in the order they were made.
    requests: int -> Request,
    workers: int -> Worker,
    // What the daemon keeps in memory, which a crash forgets: the requests a
    // command will announce, the gate's allows it will carry out, the push
    // operations it knows, including reservations.
    announcing: Set[int],
    carrying: Set[int],
    pushing: Set[int],
    // The announcements to the parent on another machine that the outbox
    // or the hub still holds, which survive a crash. Its machine may yet
    // refuse them.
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

  // ---- Reading the state

  pure def made(s: State, k: int): bool = s.requests.keys().contains(k)

  pure def pending(s: State, k: int): bool =
    made(s, k) and s.requests.get(k).status == Pending

  // `current`: the request the command finds again.
  pure def current(s: State): Set[int] =
    s.requests.keys().filter(k => s.requests.get(k).active)

  // `ensure_not_pushing`: the record names a push this daemon knows runs.
  pure def runsPush(s: State, k: int): bool =
    s.pushing.contains(s.requests.get(k).operation)

  // A push request's decision, withdrawal or replacement, and a push's end,
  // wait while an approval holds the space's item claim.
  pure def awaitingLaunch(stage: Stage): bool = stage == Reserved or stage == Recorded

  pure def claimFree(s: State): bool =
    not(s.workers.keys().exists(w => awaitingLaunch(s.workers.get(w).stage)))

  // ---- Changing the state

  pure def change(s: State, k: int, r: Request): State =
    { ...s, requests: s.requests.set(k, r) }

  // `RequestLifecycle`: `close` moves a request out of pending, or a
  // decided one to outdated, and leaves it no longer current.
  pure def closed(s: State, k: int, status: Status): State =
    change(s, k, { ...s.requests.get(k), status: status, active: false, left: true })

  // `retire`: a request that binds a commit that no longer applies.
  pure def retired(s: State, k: int): State = {
    val r = s.requests.get(k)
    if (r.status == Pending or r.status == Approved or r.status == Denied)
      closed(s, k, Outdated)
    else s
  }

  // `check` records a new request, which the command then announces. The
  // model makes no more than `MAX_REQUESTS`.
  pure def recorded(s: State): State = {
    val k = s.requests.keys().size()
    if (k >= MAX_REQUESTS) s
    else { ...s, requests: s.requests.put(k, asked(s.head)), announcing: s.announcing.union(Set(k)) }
  }

  // The command proceeds under request `k`'s approval, at commit `at`.
  pure def used(s: State, k: int, at: int): State = {
    val r = s.requests.get(k)
    change(s, k, { ...r, uses: r.uses + 1, usedElsewhere: r.usedElsewhere or r.commit != at })
  }

  // `routing::decide`: the lifecycle moves a pending request to its
  // decision, which leaves it current, so the command finds a denial. The
  // same write tells the requester.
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

  // An approval, the user's, a coordinator's or the gate's through
  // `decide_approval`: a merge whose branch moved since the request is
  // outdated instead (`ensure_merge_current`), and a push starts.
  pure def approved(s: State, k: int, by: Approver): State =
    if (s.kind == Push) reservePush(s, k, by)
    else if (s.kind == Merge and s.head != s.requests.get(k).commit) retired(s, k)
    else decided(s, k, Approved, by)

  // A denial: a push's request is a proposal, which goes once decided.
  pure def denied(s: State, k: int): State =
    if (s.kind == Push) closed(s, k, Denied) else decided(s, k, Denied, Nobody)

  // What a decision of a push's request needs: the item claim, and no push
  // of its own that this daemon knows runs.
  pure def mayDecide(s: State, k: int): bool =
    s.kind != Push or (claimFree(s) and not(runsPush(s, k)))

  // `nearest_holder`: the parent's agent where it is above the workspace
  // and holds the permission, else the user.
  pure def nearest(s: State): Decider =
    if (not(s.moved) and s.parentAgent and s.parentDirect) ParentDecides else UserDecides

  pure def noticeOf(decider: Decider): Notice =
    if (decider == ParentDecides) ToldParent else ToldUser

  // `routing::route`: the write that routes a request announces it to its
  // decider.
  pure def routedTo(r: Request, decider: Decider): Request =
    { ...r, routed: true, decider: decider, told: noticeOf(decider) }

  // Route request `k` to `decider`: an announcement to the parent on
  // another machine waits in the outbox, in the same write.
  pure def routed(s: State, k: int, decider: Decider): State = {
    val sent = change(s, k, routedTo(s.requests.get(k), decider))
    if (decider == ParentDecides and s.parentElsewhere)
      { ...sent, inFlight: sent.inFlight.union(Set(k)) }
    else sent
  }

  // ---- The agent's command

  // `request_action`, which takes an approval for the action: an approved
  // one is released, so the action proceeds once.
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

  // `release` and `use_up`: the command used the approval, so it no longer
  // finds the request.
  pure def usedUp(s: State, k: int): State =
    change(s, k, { ...s.requests.get(k), active: false })

  // `request_merge`: a request for another commit is retired, and the
  // approval of the same merge lets it proceed once.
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

  // `propose_push`: the same push waits for its request; any other push of
  // the ref retires the request before it.
  pure def pushAsks(s: State): State = {
    val cur = current(s)
    val same = cur.filter(k => s.requests.get(k).commit == s.head)
    if (same != Set()) s
    else recorded(cur.fold(s, (t, k) => retired(t, k)))
  }

  // The agent runs the command again, which asks for approval or proceeds
  // under one. A push asks under the item claim, and only while no push of
  // its own runs (`ensure_workspace_not_pushing`).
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

  // `record_withdrawal`: only a pending request, and not while its push
  // runs.
  action agentWithdraws(k: int): bool = all {
    pending(st, k),
    mayDecide(st, k),
    st' = closed(st, k, Withdrawn),
  }

  // ---- Where a request goes

  // `notify_approval`, after the command that recorded or found the
  // request: one still pending goes to the gate where the space's
  // permission is `gate`, else to the nearest party that may decide it. A
  // routed one is announced again where it is (`announce_again`).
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

  // `escalate_approval`: the parent passes a request routed to it on, to
  // the party above it, which is the user.
  action parentEscalates(k: int): bool = all {
    pending(st, k),
    st.parentAgent,
    st.requests.get(k).routed,
    st.requests.get(k).decider == ParentDecides,
    st' = change(st, k, routedTo(st.requests.get(k), UserDecides)),
  }

  // The parent's machine takes an announcement the hub carried.
  action parentMachineTakes(k: int): bool = all {
    st.inFlight.contains(k),
    st' = { ...st, inFlight: st.inFlight.exclude(Set(k)) },
  }

  // `hand_back_refused`, once the hub returns an announcement the parent's
  // machine refused: only a request that still waits for the parent goes
  // to the user, so a refusal after a decision, a withdrawal or a pass-on
  // changes nothing.
  action parentMachineRefuses(k: int): bool = all {
    st.inFlight.contains(k),
    val rest = { ...st, inFlight: st.inFlight.exclude(Set(k)) }
    val r = st.requests.get(k)
    st' = if (pending(st, k) and r.routed and r.decider == ParentDecides)
        change(rest, k, routedTo(r, UserDecides))
      else rest,
  }

  // `release_decided_by`: the parent's agent stops, and the write gives the
  // requests it had not decided to the user, each recording that it waits
  // to pass on.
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

  // `pass_on_released`, after the commit, or `pass_on_left_released`, from
  // the daemon's start: the walk goes on from above the parent, which leaves
  // the user, who stands for every party there, and the routing ends the
  // record.
  action releasedPassesOn(k: int): bool = all {
    pending(st, k),
    st.requests.get(k).released,
    st' = change(st, k, { ...routedTo(st.requests.get(k), UserDecides), released: false }),
  }

  action parentStarts = all {
    not(st.parentAgent),
    st' = { ...st, parentAgent: true },
  }

  // `tree::reparent`: the write that moves the workspace records the work of
  // passing its requests on.
  action reparents = all {
    not(st.moved),
    st' = { ...st, moved: true, passingOn: true },
  }

  // `pass_on_moved`, after the commit or from the daemon's start: a request
  // still pending with the parent, which is no longer above, passes on to
  // the user, and the work ends. A run that fails keeps the record and runs
  // again, so the spec models only the run that succeeds.
  action movedRequestsPassOn = all {
    st.passingOn,
    val passed = st.requests.keys().mapBy(k => {
      val r = st.requests.get(k)
      if (r.status == Pending and r.routed and r.decider == ParentDecides) routedTo(r, UserDecides) else r
    })
    st' = { ...st, passingOn: false, requests: passed },
  }

  // ---- Decisions

  // `decide_approval`: the user decides any pending request.
  action userDecides(k: int, approve: bool): bool = all {
    pending(st, k),
    mayDecide(st, k),
    (approve and st.kind == Push) implies workerRoom(st),
    st' = if (approve) approved(st, k, TheUser) else denied(st, k),
  }

  // `decide_routed_approval`: the parent's agent decides a request routed
  // to it, and approves only what it holds the permission for.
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

  // ---- The gate

  pure def withGate(s: State, k: int): bool = and {
    pending(s, k),
    s.requests.get(k).gate == Deciding,
    s.kind == Push implies claimFree(s),
  }

  // `gated::allow`; carrying the approval out is a step of its own.
  action gateAllows(k: int): bool = all {
    withGate(st, k),
    st' = { ...change(st, k, { ...st.requests.get(k), gate: Allowed }),
      carrying: st.carrying.union(Set(k)) },
  }

  // `gated::deny`, for a verdict or a failed run: the request is no longer
  // current, so asking again makes a new one.
  action gateDenies(k: int): bool = all {
    withGate(st, k),
    st' = closed(st, k, Denied),
  }

  // `gated::escalate`, after which the request is announced again.
  action gateEscalates(k: int): bool = all {
    withGate(st, k),
    st' = { ...change(st, k, { ...st.requests.get(k), gate: Escalated }),
      announcing: st.announcing.union(Set(k)) },
  }

  // `carry_out_allow`: the allow is approved as the user's approval would
  // be. One that fails while the request is pending, as when its push
  // still runs, is `unapplied` and announced; one decided meanwhile is not.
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

  // ---- The push an approval starts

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

  // `push_approved` reports `PushStarted` before it pushes, which a daemon
  // that does not know the operation refuses, ending the worker.
  action pushStarts(w: int): bool = all {
    st.workers.keys().contains(w),
    st.workers.get(w).stage == Started,
    st' = staged(st, w, if (st.pushing.contains(w)) Pushing else Ended),
  }

  // Git pushes the commit the request binds, where it fast-forwards the
  // remote's ref. A push that moves the ref is a use of the approval.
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

  // `finish_approved_push`, under the item claim, for the push the
  // request's record names: a landed push approves its pending request,
  // which goes as a decided proposal does; a failed one leaves it pending
  // without its push. A landed push first reports `Pushed`, which a daemon
  // that does not know the operation refuses, so that worker ends without
  // a report.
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

  // ---- The daemon

  // A crash forgets what the daemon keeps in memory, and workers go on. The
  // daemon that starts forgets the pushes pending requests name, since it
  // runs none of them (`forget_pushes`), then carries out the allows the
  // gate made whose approval started no push (`carry_out_stranded_allows`).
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

  // ---- Invariants

  pure def every(s: State, holds: Request => bool): bool =
    s.requests.keys().forall(k => holds(s.requests.get(k)))

  // An approval lets its command proceed once: an action or a merge runs
  // once, and a push moves the remote's ref once.
  val approvalUsedOnce = every(st, r => r.uses <= 1)

  // It proceeds only at the commit it binds.
  val usedAtItsCommit = every(st, r => not(r.usedElsewhere))

  // Only an approval lets a command proceed: the parent's only where it
  // holds the permission, and the gate's only where the space's permission
  // is `gate`.
  val usedOnlyWhenApproved = every(st, r => r.uses > 0 implies and {
    r.approver != Nobody,
    r.approver == TheParent implies st.parentDirect,
    r.approver == TheGate implies st.gated,
  })

  // The remote's ref holds only a commit an approval bound.
  val pushesOnlyApprovedCommits =
    st.remote == -1
      or st.requests.keys().exists(k => {
        val r = st.requests.get(k)
        r.commit == st.remote and r.approver != Nobody
      })

  // The command finds one request at most.
  val oneCurrentRequest = current(st).size() <= 1

  // A decided, withdrawn or outdated request never waits again.
  val decidedStaysDecided = every(st, r => r.left implies r.status != Pending)

  // The gate decides a request before any party sees it.
  val gateDecidesFirst = every(st, r => r.gate == Deciding implies not(r.routed))

  // A request routed to the parent waits for its agent.
  val routedToAnAgent = every(st, r =>
    (r.status == Pending and r.routed and r.decider == ParentDecides) implies st.parentAgent)

  // The parent's agent was told of every request that waits for it, in the
  // write that routed the request there, so no crash loses the notice. A
  // request the parent's stop released waits for the user to hear of it
  // once it is announced again.
  val announcedToItsDecider = every(st, r =>
    (r.status == Pending and r.routed and r.decider == ParentDecides) implies r.told == ToldParent)

  // A decision the user or the parent made tells the requester in the same
  // write. The gate tells of its denials itself, and a push's request is a
  // proposal, whose decision the push's worker reports.
  val decisionsAreTold = every(st, r =>
    (r.status == Approved or r.status == Denied) and st.kind != Push and r.gate != Deciding
      implies r.decisionTold)

  // While this daemon knows a push runs, nothing decides its request. A push
  // whose worker outlived a crash can still land after its request was
  // decided, as permissions.md says.
  val aRunningPushKeepsItsRequest = st.pushing.forall(w => pending(st, st.workers.get(w).request))

  // The gate decides no request whose push runs or may still end, which
  // would decide it or leave it to the user.
  val aPushLeavesTheGate = every(st, r =>
    (r.status == Pending and r.gate == Deciding) implies r.operation == -1)

  // Once a move's work ends, no request waits for the parent the workspace
  // left.
  val aMoveLeavesNoRequestWithTheOldParent = (st.moved and not(st.passingOn)) implies
    every(st, r => (r.status == Pending and r.routed) implies r.decider != ParentDecides)

  // A released request waits for the user until it passes on, and its pass-on
  // never takes it back to the parent it left.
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

  // ---- Scenarios

  // The parent's machine refuses an announcement it never delivered: the
  // request goes to the user.
  run aRefusedAnnouncementGoesToTheUserTest =
    (st' = started(Action, false, true, true, true))
      .then(agentAsks)
      .then(announce(0))
      .expect(st.inFlight.contains(0))
      .then(parentMachineRefuses(0))
      .expect(st.requests.get(0).decider == UserDecides and st.requests.get(0).told == ToldUser)

  // A refusal that arrives after the agent withdrew its request leaves it
  // withdrawn, with no notice for the user.
  run aLateRefusalLeavesAWithdrawnRequestTest =
    (st' = started(Action, false, true, true, true))
      .then(agentAsks)
      .then(announce(0))
      .then(agentWithdraws(0))
      .then(parentMachineRefuses(0))
      .expect(st.requests.get(0).status == Withdrawn and st.requests.get(0).told == ToldParent)

  // An approved merge lets one merge proceed: the same merge at the same
  // commit, as after an unmerge, asks again.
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

  // A new commit outdates the merge request before it, approved or not, and
  // the merge asks for the new commit.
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

  // The user approves a push the gate is deciding. The gate's verdict then
  // waits for the claim, and finds a request whose push runs, which it no
  // longer decides.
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

  // The user approves a push the gate is deciding, which takes it off the
  // gate. The push fails, so the request waits for the user again.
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

  // The user approves a push before its announcement, which then leaves the
  // request whose push runs off the gate.
  run aLateAnnouncementLeavesAPushOffTheGateTest =
    initWith(Push, true, false, false)
      .then(agentAsks)
      .then(userDecides(0, true))
      .then(operationRecorded(0))
      .then(announce(0))
      .expect(st.requests.get(0).gate == NoGate and not(withGate(st, 0)) and invariants)

  // The gate allows a push, and the daemon crashes while it runs. The
  // daemon that starts forgets the push and carries out the allow again.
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

  // A crash loses a running push, whose request the user approves again.
  // The lost push's failure then leaves the new push alone, which still
  // keeps the request from a withdrawal.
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

  // The gate allows a merge, and the daemon stops before carrying out the
  // allow. The daemon that starts carries it out, and the merge proceeds.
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

  // The gate passes a request on to the parent, which passes it up to the
  // user, who decides it.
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

  // A parent whose agent stops passes the requests it had not decided on to
  // the user.
  run aStoppedParentPassesItsRequestsOnTest =
    initWith(Action, false, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(parentStops)
      .expect(st.requests.get(0).decider == UserDecides and invariants)
      .then(parentStarts)
      .expect(st.requests.get(0).decider == UserDecides)

  // A move whose daemon restarts before it passes the requests on passes
  // them on at the start. Until then the parent still decides them, as
  // their decider.
  run aMovedRequestPassesOnAfterARestartTest =
    initWith(Action, false, true, true)
      .then(agentAsks)
      .then(announce(0))
      .then(reparents)
      .then(daemonRestarts)
      .expect(st.passingOn and st.requests.get(0).decider == ParentDecides)
      .then(movedRequestsPassOn)
      .expect(st.requests.get(0).decider == UserDecides and st.requests.get(0).told == ToldUser and invariants)

  // A stop whose daemon crashes before the requests it released pass on
  // passes them on at the start, from above the parent.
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
