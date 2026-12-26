// The actions model `request.rs` and `store.rs` in `crates/shoal-reviews/src`.
module requests {
  pure val COMMITS = Set("h1", "h2")
  pure val START = "h0"
  pure val REQUESTS = Set(1, 2)
  pure val SIZES = Set(1, 2)

  type State = Pending | Finished | Cancelled

  type Review = { commit: str, lead: int, state: State, untold: bool }

  type Stage = Recorded(int) | Moved(int)

  var reviews: int -> Review
  var nextId: int
  var checkout: str
  var told: Set[int]
  var flight: int -> Stage
  var delivered: int -> int

  pure def isPending(r: Review): bool = r.state == Pending

  pure def without(m: int -> Stage, k: int): int -> Stage =
    m.keys().exclude(Set(k)).mapBy(key => m.get(key))

  def pendingIds: Set[int] = reviews.keys().filter(id => reviews.get(id).isPending())

  def requestOf(lead: int): Set[int] = reviews.keys().filter(id => reviews.get(id).lead == lead)

  def pendingOf(lead: int): Set[int] = requestOf(lead).intersect(pendingIds)

  def deliveries(lead: int): int =
    if (delivered.keys().contains(lead)) delivered.get(lead) else 0

  def deliverIf(ends: bool, lead: int): int -> int =
    if (ends) delivered.put(lead, deliveries(lead) + 1) else delivered

  def cancelRequest(lead: int): int -> Review =
    reviews.keys().mapBy(id => {
      val rev = reviews.get(id)
      if (rev.lead == lead and rev.isPending()) { ...rev, state: Cancelled } else rev
    })

  action init = all {
    reviews' = Map(),
    nextId' = 1,
    checkout' = START,
    told' = Set(),
    flight' = Map(),
    delivered' = Map(),
  }

  // Models `Reviews::request`, `store::request`, `store::ensure_free`, `Reviews::resume`.
  action request(r: int, commit: str, count: int): bool = all {
    flight == Map(),
    val pending = pendingIds
    if (pending == Set()) all {
      val ids = nextId.to(nextId + count - 1)
      reviews' = ids.fold(reviews, (acc, id) => acc.put(id, {
        commit: commit, lead: nextId, state: Pending, untold: id == nextId,
      })),
      nextId' = nextId + count,
      flight' = flight.put(r, Recorded(nextId)),
      checkout' = checkout,
      told' = told,
      delivered' = delivered,
    } else {
      val untold = pending.filter(id => reviews.get(id).commit == commit and reviews.get(id).untold)
      all {
        untold != Set(),
        nondet id = untold.oneOf()
        flight' = flight.put(r, Recorded(id)),
        reviews' = reviews,
        nextId' = nextId,
        checkout' = checkout,
        told' = told,
        delivered' = delivered,
      }
    },
  }

  pure def isRecorded(stage: Stage): bool = match stage {
    | Recorded(_) => true
    | Moved(_) => false
  }

  pure def leadOf(stage: Stage): int = match stage {
    | Recorded(id) => id
    | Moved(id) => id
  }

  // Models `ReviewerSpaces::move_reviewer`, which moves a worktree not yet
  // created by rewriting its creation plan.
  action move(r: int): bool = all {
    flight.keys().contains(r),
    flight.get(r).isRecorded(),
    val lead = flight.get(r).leadOf()
    all {
      checkout' = reviews.get(lead).commit,
      flight' = flight.put(r, Moved(lead)),
    },
    reviews' = reviews,
    nextId' = nextId,
    told' = told,
    delivered' = delivered,
  }

  // Models `drop_request` after a failed move, such as one that a creation
  // under way refuses.
  action moveFails(r: int): bool = all {
    flight.keys().contains(r),
    flight.get(r).isRecorded(),
    reviews' = cancelRequest(flight.get(r).leadOf()),
    flight' = flight.without(r),
    nextId' = nextId,
    checkout' = checkout,
    told' = told,
    delivered' = delivered,
  }

  // Models `Reviews::tell`.
  action tell(r: int): bool = all {
    flight.keys().contains(r),
    not(flight.get(r).isRecorded()),
    val lead = flight.get(r).leadOf()
    if (reviews.get(lead).isPending()) all {
      told' = told.union(Set(lead)),
      reviews' = reviews.setBy(lead, rev => { ...rev, untold: false }),
    } else all {
      told' = told,
      reviews' = reviews,
    },
    flight' = flight.without(r),
    nextId' = nextId,
    checkout' = checkout,
    delivered' = delivered,
  }

  // Models `submit_reviewing`, `store::ends_request`.
  action submit: bool = {
    val ready = pendingIds.filter(id => told.contains(reviews.get(id).lead))
    all {
      ready != Set(),
      val id = ready.fold(nextId, (least, each) => if (each < least) each else least)
      val lead = reviews.get(id).lead
      all {
        reviews' = reviews.setBy(id, rev => { ...rev, state: Finished }),
        delivered' = deliverIf(pendingOf(lead) == Set(id), lead),
      },
      nextId' = nextId,
      checkout' = checkout,
      told' = told,
      flight' = flight,
    }
  }

  // Models `store::cancel`.
  action cancel: bool = all {
    pendingIds != Set(),
    nondet id = pendingIds.oneOf()
    val lead = reviews.get(id).lead
    all {
      reviews' = cancelRequest(lead),
      delivered' = deliverIf(true, lead),
    },
    nextId' = nextId,
    checkout' = checkout,
    told' = told,
    flight' = flight,
  }

  action restart: bool = all {
    flight != Map(),
    flight' = Map(),
    reviews' = reviews,
    nextId' = nextId,
    checkout' = checkout,
    told' = told,
    delivered' = delivered,
  }

  action step = any {
    nondet r = REQUESTS.oneOf()
    nondet commit = COMMITS.oneOf()
    nondet count = SIZES.oneOf()
    any { request(r, commit, count), move(r), moveFails(r), tell(r) },
    submit,
    cancel,
    restart,
  }

  val oneRequestPending: bool =
    pendingIds.map(id => reviews.get(id).lead).size() <= 1

  val toldIsRecorded: bool = reviews.keys().forall(id =>
    val rev = reviews.get(id)
    rev.isPending() and rev.lead == id and not(rev.untold) implies told.contains(id)
  )

  val toldAtItsCommit: bool = pendingIds.forall(id =>
    told.contains(reviews.get(id).lead) implies checkout == reviews.get(id).commit
  )

  val submittedInOrder: bool = reviews.keys().forall(id =>
    reviews.get(id).state == Finished implies
      pendingOf(reviews.get(id).lead).forall(other => other > id)
  )

  val deliveredOnce: bool = delivered.keys().forall(lead => delivered.get(lead) <= 1)

  val invariants: bool =
    oneRequestPending and toldIsRecorded and toldAtItsCommit and submittedInOrder
      and deliveredOnce

  run aRequestAfterARestartTellsTheReviewerTest =
    init
      .then(request(1, "h1", 1))
      .then(move(1))
      .then(restart)
      .then(all { assert(pendingIds == Set(1) and reviews.get(1).untold), request(2, "h1", 1) })
      .then(move(2))
      .then(tell(2))
      .then(all {
        assert(told == Set(1) and not(reviews.get(1).untold) and checkout == "h1"),
        submit,
      })
      .then(all { assert(reviews.get(1).state == Finished), cancel.fail() })

  run aRequestAfterACancelWaitsForTheClaimTest =
    init
      .then(request(1, "h1", 1))
      .then(cancel)
      .then(request(2, "h2", 1))
      .fail()

  run aRequestAfterACancelMovesTheReviewerLastTest =
    init
      .then(request(1, "h1", 1))
      .then(cancel)
      .then(move(1))
      .then(tell(1))
      .then(all { assert(told == Set()), request(2, "h2", 1) })
      .then(move(2))
      .then(tell(2))
      .then(all { assert(checkout == "h2" and told == Set(2)), submit })

  run anUntoldReviewRefusesASecondCommitTest =
    init
      .then(request(1, "h1", 1))
      .then(request(2, "h2", 1))
      .fail()

  run aToldReviewRefusesASecondCommitTest =
    init
      .then(request(1, "h1", 1))
      .then(move(1))
      .then(tell(1))
      .then(request(2, "h2", 1))
      .fail()

  run aSubmittedReviewLetsTheNextCommitInTest =
    init
      .then(request(1, "h1", 1))
      .then(move(1))
      .then(tell(1))
      .then(submit)
      .then(request(2, "h2", 1))
      .then(all { assert(pendingIds == Set(2) and checkout == "h1"), move(2) })
      .then(all { assert(checkout == "h2"), restart })

  run aSeriesIsSubmittedInOrderAndDeliveredOnceTest =
    init
      .then(request(1, "h1", 2))
      .then(move(1))
      .then(tell(1))
      .then(submit)
      .then(all {
        assert(reviews.get(1).state == Finished and reviews.get(2).isPending()),
        assert(deliveries(1) == 0),
        submit,
      })
      .then(all { assert(delivered.get(1) == 1), request(2, "h2", 1) })

  run aSeriesCancelledPartwayIsDeliveredOnceTest =
    init
      .then(request(1, "h1", 2))
      .then(move(1))
      .then(tell(1))
      .then(submit)
      .then(cancel)
      .then(all {
        assert(reviews.get(2).state == Cancelled and delivered.get(1) == 1),
        submit.fail(),
      })
}
