// Publishing a series of reviews to its PR, as docs/design/reviews.md
// describes it: one publish runs at a time and plans, from what the records
// say, the series' finished reviews not yet published, in order, refusing
// while a review is pending or a post is unconfirmed. For each review it
// records that a post is under way, posts it, and records the outcome: the
// forge refuses it, takes it, takes it and a later read fails, or loses its
// answer whether or not it took it. A refusal stops the series there; a lost
// answer leaves the review unconfirmed. The record of an outcome may fail,
// and a daemon restart drops the publish in flight.
module publications {
  // The reviews of the series, by their position in it.
  pure val REVIEWS = Set(1, 2, 3)

  type State = Pending | Finished | Cancelled

  // What the records say of a review's publication.
  type Record = Unpublished | Sending | Published | Failed

  // What the forge did with a post, as the post's caller learns it.
  type Outcome =
    | Refused
    | Took
    // The forge took it, and what followed failed.
    | TookThenFailed
    // The answer was lost; `took` says whether the forge took it.
    | Lost(bool)

  // Where publishing stands: no publish runs, or one is about to post a
  // review, or past its post with the outcome to record.
  type Stage = Idle | Posting(int) | Posted({ review: int, outcome: Outcome })

  var states: int -> State
  var records: int -> Record
  // The reviews the forge received, in the order it received them.
  var received: List[int]
  // The reviews the publish in flight has yet to post, in order, and its
  // stage, while one runs; it holds the publishing lock.
  var queue: List[int]
  var stage: Stage

  pure def tookIt(outcome: Outcome): bool = match outcome {
    | Refused => false
    | Took => true
    | TookThenFailed => true
    | Lost(took) => took
  }

  // What publishing records once the post's caller learns `outcome`.
  pure def recordOf(outcome: Outcome): Record = match outcome {
    | Refused => Failed
    | Took => Published
    | TookThenFailed => Published
    | Lost(_) => Sending
  }

  pure def isPosting(s: Stage): bool = match s { | Posting(_) => true | _ => false }

  pure def postingOf(s: Stage): int = match s { | Posting(r) => r | _ => 0 }

  pure def isPosted(s: Stage): bool = match s { | Posted(_) => true | _ => false }

  pure def postedOf(s: Stage): { review: int, outcome: Outcome } =
    match s { | Posted(p) => p | _ => { review: 0, outcome: Refused } }

  def running: bool = stage != Idle

  def allowsPosting(r: int): bool = records.get(r) == Unpublished or records.get(r) == Failed

  // The reviews a publish posts: none while one is pending or unconfirmed,
  // else the finished ones not yet published, in order.
  def plan: List[int] =
    if (REVIEWS.exists(r => states.get(r) == Pending or records.get(r) == Sending)) List()
    else range(1, 4).select(r => states.get(r) == Finished and allowsPosting(r))

  action init = all {
    states' = REVIEWS.mapBy(_ => Pending),
    records' = REVIEWS.mapBy(_ => Unpublished),
    received' = List(),
    queue' = List(),
    stage' = Idle,
  }

  // The reviewer submits the series' first pending review.
  action submit = {
    val pending = REVIEWS.filter(r => states.get(r) == Pending)
    val first = pending.fold(4, (a, r) => if (r < a) r else a)
    all {
      pending != Set(),
      states' = states.set(first, Finished),
      records' = records,
      received' = received,
      queue' = queue,
      stage' = stage,
    }
  }

  // A cancel ends the series' pending reviews.
  action cancel = all {
    REVIEWS.exists(r => states.get(r) == Pending),
    states' = REVIEWS.mapBy(r => if (states.get(r) == Pending) Cancelled else states.get(r)),
    records' = records,
    received' = received,
    queue' = queue,
    stage' = stage,
  }

  // A publish takes the lock and plans; a refused plan does nothing.
  action publish = all {
    not(running),
    plan.length() > 0,
    queue' = plan.tail(),
    stage' = Posting(plan.head()),
    states' = states,
    records' = records,
    received' = received,
  }

  // It records the post as under way, then posts.
  action post(outcome: Outcome): bool = {
    val r = postingOf(stage)
    all {
      isPosting(stage),
      records' = records.set(r, Sending),
      received' = if (tookIt(outcome)) received.append(r) else received,
      stage' = Posted({ review: r, outcome: outcome }),
      states' = states,
      queue' = queue,
    }
  }

  // It records the outcome, unless that write fails, and goes on with the
  // next review only after one it published.
  action recordOutcome(written: bool): bool = {
    val p = postedOf(stage)
    val recorded = recordOf(p.outcome)
    val goesOn = recorded == Published and queue.length() > 0
    all {
      isPosted(stage),
      records' = if (written) records.set(p.review, recorded) else records,
      stage' = if (goesOn) Posting(queue.head()) else Idle,
      queue' = if (goesOn) queue.tail() else List(),
      states' = states,
      received' = received,
    }
  }

  // A daemon restart drops the publish in flight and its lock.
  action restart = all {
    running,
    queue' = List(),
    stage' = Idle,
    states' = states,
    records' = records,
    received' = received,
  }

  action step = any {
    submit,
    cancel,
    publish,
    nondet outcome = Set(Refused, Took, TookThenFailed, Lost(true), Lost(false)).oneOf()
    post(outcome),
    nondet written = Set(true, false).oneOf()
    recordOutcome(written),
    restart,
  }

  // The positions of `received`.
  def positions: Set[int] = 0.to(received.length() - 1)

  // The forge receives each review at most once.
  val postedOnce = REVIEWS.forall(r => received.select(x => x == r).length() <= 1)

  // It receives a series' reviews in order.
  val inOrder = positions.forall(i =>
    positions.forall(j => j < i implies received[j] < received[i]))

  // A review recorded as published is on the forge.
  val publishedIsReceived = REVIEWS.forall(r =>
    records.get(r) == Published implies positions.exists(i => received[i] == r))

  // A review on the forge is recorded as published or unconfirmed once no
  // publish runs, so no publish posts it again.
  val receivedIsKept = not(running) implies
    positions.forall(i => records.get(received[i]) == Published or records.get(received[i]) == Sending)

  val invariants = postedOnce and inOrder and publishedIsReceived and receivedIsKept

  // A refused post stops the series, and publishing again posts it and the
  // rest in order.
  run aRefusalHoldsBackTheRestForARetryTest =
    init
      .then(submit)
      .then(submit)
      .then(submit)
      .then(publish)
      .then(post(Refused))
      .then(recordOutcome(true))
      .then(all { assert(records.get(1) == Failed and records.get(2) == Unpublished), publish })
      .then(post(Took))
      .then(recordOutcome(true))
      .then(post(Took))
      .then(recordOutcome(true))
      .then(post(Took))
      .then(recordOutcome(true))
      .then(all { assert(received == List(1, 2, 3) and not(running)), restart.fail() })

  // A lost answer leaves the review unconfirmed, which refuses the series.
  run aLostAnswerLeavesTheSeriesUnconfirmedTest =
    init
      .then(submit)
      .then(cancel)
      .then(publish)
      .then(post(Lost(true)))
      .then(recordOutcome(true))
      .then(all { assert(records.get(1) == Sending and received == List(1)), publish.fail() })

  // A restart between the post and its record leaves the review
  // unconfirmed.
  run aRestartAfterThePostLeavesItUnconfirmedTest =
    init
      .then(submit)
      .then(cancel)
      .then(publish)
      .then(post(Took))
      .then(restart)
      .then(all { assert(records.get(1) == Sending), publish.fail() })

  // A pending review holds the series back.
  run aPendingReviewHoldsTheSeriesBackTest =
    init
      .then(submit)
      .then(publish.fail())
}
