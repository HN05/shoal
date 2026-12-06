// The handoff of a review request to the reviewer it wakes, as
// docs/design/reviews.md describes it: the request records a pending review
// that is untold, moves the reviewer's checkout to the commit, then tells the
// reviewer and records that it did. A request holds a claim of its work from
// its plan to its message, so a second request waits for the first. A cancel
// may come between the steps, a daemon restart drops the request in flight
// with its claim, and a later request of the same commit finishes a handoff
// that a restart cut short.
module requests {
  // The commits a request may name; the reviewer starts at neither.
  pure val COMMITS = Set("h1", "h2")
  pure val START = "h0"
  // The requests that may be in flight at once.
  pure val REQUESTS = Set(1, 2)

  type State = Pending | Finished | Cancelled

  type Review = { commit: str, state: State, untold: bool }

  // Where a request in flight stands: it recorded review `id`, or it moved
  // the checkout for it too.
  type Stage = Recorded(int) | Moved(int)

  // The reviews by ID, which the store keeps.
  var reviews: int -> Review
  var nextId: int
  // The commit the reviewer's checkout is at.
  var checkout: str
  // The reviews the reviewer was told of.
  var told: Set[int]
  // The stage of each request in flight.
  var flight: int -> Stage

  pure def isPending(r: Review): bool = r.state == Pending

  // `m` without the key `k`.
  pure def without(m: int -> Stage, k: int): int -> Stage =
    m.keys().exclude(Set(k)).mapBy(key => m.get(key))

  def pendingIds: Set[int] = reviews.keys().filter(id => reviews.get(id).isPending())

  action init = all {
    reviews' = Map(),
    nextId' = 1,
    checkout' = START,
    told' = Set(),
    flight' = Map(),
  }

  // A request of `commit`, made by request `r`, which is not in flight: the
  // write that records its review refuses while another review is pending,
  // and one of the same commit that is still untold is finished instead.
  action request(r: int, commit: str): bool = all {
    // The claim of the work: no other request is in flight.
    flight == Map(),
    val pending = pendingIds
    if (pending == Set()) all {
      reviews' = reviews.put(nextId, { commit: commit, state: Pending, untold: true }),
      nextId' = nextId + 1,
      flight' = flight.put(r, Recorded(nextId)),
      checkout' = checkout,
      told' = told,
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
      }
    },
  }

  pure def isRecorded(stage: Stage): bool = match stage {
    | Recorded(_) => true
    | Moved(_) => false
  }

  pure def reviewOf(stage: Stage): int = match stage {
    | Recorded(id) => id
    | Moved(id) => id
  }

  // Request `r` moves the checkout to its review's commit, whatever became
  // of the review meanwhile.
  action move(r: int): bool = all {
    flight.keys().contains(r),
    flight.get(r).isRecorded(),
    val id = flight.get(r).reviewOf()
    all {
      checkout' = reviews.get(id).commit,
      flight' = flight.put(r, Moved(id)),
    },
    reviews' = reviews,
    nextId' = nextId,
    told' = told,
  }

  // The move fails, and request `r` cancels the review it recorded.
  action moveFails(r: int): bool = all {
    flight.keys().contains(r),
    flight.get(r).isRecorded(),
    val id = flight.get(r).reviewOf()
    reviews' = if (reviews.get(id).isPending())
      reviews.setBy(id, rev => { ...rev, state: Cancelled })
    else reviews,
    flight' = flight.without(r),
    nextId' = nextId,
    checkout' = checkout,
    told' = told,
  }

  // Request `r` tells the reviewer, then records that it did, unless the
  // review was cancelled meanwhile.
  action tell(r: int): bool = all {
    flight.keys().contains(r),
    not(flight.get(r).isRecorded()),
    val id = flight.get(r).reviewOf()
    if (reviews.get(id).isPending()) all {
      told' = told.union(Set(id)),
      reviews' = reviews.setBy(id, rev => { ...rev, untold: false }),
    } else all {
      told' = told,
      reviews' = reviews,
    },
    flight' = flight.without(r),
    nextId' = nextId,
    checkout' = checkout,
  }

  // The reviewer submits the pending review it was told of.
  action submit: bool = {
    val ready = pendingIds.filter(id => told.contains(id))
    all {
      ready != Set(),
      nondet id = ready.oneOf()
      reviews' = reviews.setBy(id, rev => { ...rev, state: Finished }),
      nextId' = nextId,
      checkout' = checkout,
      told' = told,
      flight' = flight,
    }
  }

  // Someone cancels the pending review.
  action cancel: bool = all {
    pendingIds != Set(),
    nondet id = pendingIds.oneOf()
    reviews' = reviews.setBy(id, rev => { ...rev, state: Cancelled }),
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
  }

  action step = any {
    nondet r = REQUESTS.oneOf()
    nondet commit = COMMITS.oneOf()
    any { request(r, commit), move(r), moveFails(r), tell(r) },
    submit,
    cancel,
    restart,
  }

  // A reviewer writes one review at a time.
  val onePending: bool = pendingIds.size() <= 1

  // A review recorded as told was told.
  val toldIsRecorded: bool = reviews.keys().forall(id =>
    reviews.get(id).isPending() and not(reviews.get(id).untold) implies told.contains(id)
  )

  // The reviewer, told of a pending review, has its commit checked out.
  val toldAtItsCommit: bool = pendingIds.forall(id =>
    told.contains(id) implies checkout == reviews.get(id).commit
  )

  val invariants: bool = onePending and toldIsRecorded and toldAtItsCommit

  // A restart after the move but before the message leaves the review
  // untold, and the next request of its commit tells the reviewer.
  run aRequestAfterARestartTellsTheReviewerTest =
    init
      .then(request(1, "h1"))
      .then(move(1))
      .then(restart)
      .then(all { assert(pendingIds == Set(1) and reviews.get(1).untold), request(2, "h1") })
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
      .then(request(1, "h1"))
      .then(cancel)
      .then(request(2, "h2"))
      .fail()

  run aRequestAfterACancelMovesTheReviewerLastTest =
    init
      .then(request(1, "h1"))
      .then(cancel)
      .then(move(1))
      .then(tell(1))
      .then(all { assert(told == Set()), request(2, "h2") })
      .then(move(2))
      .then(tell(2))
      .then(all { assert(checkout == "h2" and told == Set(2)), submit })

  // A request of another commit while a review is pending records nothing,
  // untold or told.
  run anUntoldReviewRefusesASecondCommitTest =
    init
      .then(request(1, "h1"))
      .then(request(2, "h2"))
      .fail()

  run aToldReviewRefusesASecondCommitTest =
    init
      .then(request(1, "h1"))
      .then(move(1))
      .then(tell(1))
      .then(request(2, "h2"))
      .fail()

  // Once the review is submitted, a request of another commit records its
  // review and moves the checkout there.
  run aSubmittedReviewLetsTheNextCommitInTest =
    init
      .then(request(1, "h1"))
      .then(move(1))
      .then(tell(1))
      .then(submit)
      .then(request(2, "h2"))
      .then(all { assert(pendingIds == Set(2) and checkout == "h1"), move(2) })
      .then(all { assert(checkout == "h2"), restart })
}
