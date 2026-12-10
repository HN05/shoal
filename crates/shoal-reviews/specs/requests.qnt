// The handoff of a review request to the reviewer it wakes, as
// docs/design/reviews.md describes it: the request records its pending
// reviews, one of the whole change or one of each commit of a series, the
// first untold; it moves the reviewer's checkout to the commit it asked for,
// then tells the reviewer and records that it did. A request holds a claim of
// its work from its plan to its message, so a second request waits for the
// first. The reviewer submits a series' reviews in order, a cancel of one
// ends the rest, and the transaction that leaves none pending delivers the
// request once. A cancel may come between the steps, a daemon restart drops
// the request in flight with its claim, and a later request of the same commit
// finishes a handoff that a restart cut short.
module requests {
  // The commits a request may name; the reviewer starts at neither.
  pure val COMMITS = Set("h1", "h2")
  pure val START = "h0"
  // The requests that may be in flight at once.
  pure val REQUESTS = Set(1, 2)
  // How many reviews a request may record: one of a whole change, or one of
  // each commit of a series.
  pure val SIZES = Set(1, 2)

  type State = Pending | Finished | Cancelled

  // A review: the commit its request asked for, the first review of that
  // request, its state, and whether the reviewer has yet to be told.
  type Review = { commit: str, lead: int, state: State, untold: bool }

  // Where a request in flight stands: it recorded the reviews `lead` is the
  // first of, or it moved the checkout for them too.
  type Stage = Recorded(int) | Moved(int)

  // The reviews by ID, which the store keeps.
  var reviews: int -> Review
  var nextId: int
  // The commit the reviewer's checkout is at.
  var checkout: str
  // The requests, by their first review, the reviewer was told of.
  var told: Set[int]
  // The stage of each request in flight.
  var flight: int -> Stage
  // How many times each request, by its first review, was delivered.
  var delivered: int -> int

  pure def isPending(r: Review): bool = r.state == Pending

  // `m` without the key `k`.
  pure def without(m: int -> Stage, k: int): int -> Stage =
    m.keys().exclude(Set(k)).mapBy(key => m.get(key))

  def pendingIds: Set[int] = reviews.keys().filter(id => reviews.get(id).isPending())

  // The reviews of the request `lead` is the first of.
  def requestOf(lead: int): Set[int] = reviews.keys().filter(id => reviews.get(id).lead == lead)

  def pendingOf(lead: int): Set[int] = requestOf(lead).intersect(pendingIds)

  // How many times the request `lead` is the first of was delivered.
  def deliveries(lead: int): int =
    if (delivered.keys().contains(lead)) delivered.get(lead) else 0

  // `delivered` once more for the request `lead`, when `ends` says the
  // transaction left none of its reviews pending.
  def deliverIf(ends: bool, lead: int): int -> int =
    if (ends) delivered.put(lead, deliveries(lead) + 1) else delivered

  // `reviews` with every pending review of the request `lead` cancelled.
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

  // A request of `commit` that records `count` reviews, made by request `r`,
  // which is not in flight: the write that records them refuses while
  // another review is pending, and a request of the same commit still
  // untold is finished instead.
  action request(r: int, commit: str, count: int): bool = all {
    // The claim of the work: no other request is in flight.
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

  // Request `r` moves the checkout to the commit it asked for, whatever
  // became of its reviews meanwhile.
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

  // The move fails, and request `r` cancels the reviews it recorded, which
  // nobody was told of.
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

  // Request `r` tells the reviewer, then records that it did, unless its
  // reviews were cancelled meanwhile.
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

  // The reviewer submits the oldest pending review of the request it was
  // told of; the submit that leaves none of the request pending delivers it.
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

  // Someone cancels a pending review, which ends the rest of its request
  // and delivers it.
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

  // A daemon restart drops every request in flight.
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

  // A reviewer writes the reviews of one request at a time.
  val oneRequestPending: bool =
    pendingIds.map(id => reviews.get(id).lead).size() <= 1

  // A request recorded as told was told.
  val toldIsRecorded: bool = reviews.keys().forall(id =>
    val rev = reviews.get(id)
    rev.isPending() and rev.lead == id and not(rev.untold) implies told.contains(id)
  )

  // The reviewer, told of a pending review, has its request's commit
  // checked out.
  val toldAtItsCommit: bool = pendingIds.forall(id =>
    told.contains(reviews.get(id).lead) implies checkout == reviews.get(id).commit
  )

  // A series' reviews finish in order: none finished after a pending one.
  val submittedInOrder: bool = reviews.keys().forall(id =>
    reviews.get(id).state == Finished implies
      pendingOf(reviews.get(id).lead).forall(other => other > id)
  )

  // No request is delivered twice.
  val deliveredOnce: bool = delivered.keys().forall(lead => delivered.get(lead) <= 1)

  val invariants: bool =
    oneRequestPending and toldIsRecorded and toldAtItsCommit and submittedInOrder
      and deliveredOnce

  // A restart after the move but before the message leaves the review
  // untold, and the next request of its commit tells the reviewer.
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

  // A request after a cancel waits for the request still moving the
  // reviewer, which then tells it nothing; it moves the reviewer last.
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

  // A request of another commit while a review is pending records nothing,
  // untold or told.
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

  // Once the review is submitted, a request of another commit records its
  // review and moves the checkout there.
  run aSubmittedReviewLetsTheNextCommitInTest =
    init
      .then(request(1, "h1", 1))
      .then(move(1))
      .then(tell(1))
      .then(submit)
      .then(request(2, "h2", 1))
      .then(all { assert(pendingIds == Set(2) and checkout == "h1"), move(2) })
      .then(all { assert(checkout == "h2"), restart })

  // A series is submitted in order and delivered once, by its last submit.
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

  // A cancel of the rest of a series after its first submit delivers it
  // once, and nothing delivers it again.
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
