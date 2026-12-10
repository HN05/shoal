// What Shoal attests of a workspace's commits from its reviewers' reviews,
// as docs/design/reviews.md (Influence, Review gates) describes it: the
// requests that wake a reviewer or start one, the findings it writes and
// submits, the holder's resolves and the reviewer's agreement to a
// disputed blocker, the influences the reviewed agent makes, the user's
// vouches, pushes and rebases, cancels and daemon restarts between them.
// Each action names the code whose decision it models: `plan` in
// `crates/shoal-reviews/src/request/plan.rs`, `touched` and `vouch` in
// `crates/shoal-reviews/src/influences.rs`, `attest` and `may_carry_over`
// in `crates/shoal-reviews/src/attestation.rs`, and `needs_agreement` and
// `answered` in `crates/shoal-coordination/src/threads/settling.rs`.
// `requests.qnt` checks a request's own steps, which this spec takes as
// one record and one message.
//
// One workspace, one agent tool and its reviewers, of which a request
// starts a new one in a space nobody else knows of before the request
// answers. A request reviews the whole change: a series' reviews of each
// commit under `unit = "commit"` are left out. Influence reaches a reviewer as a message after Shoal records
// it, so the simulator tries a request, a submit or an agreement between
// the two. The ghost `heard` is what each reviewer's session holds, and
// `taint` what each review was written or settled with.
module attestation {
  pure val REVIEWERS = Set("r1", "r2", "r3")
  pure val COMMITS = Set("h1", "h2", "h1r")

  // Whether the series of `later` replays that of `earlier` change for
  // change, as a rebase's does (`replayed` in `required.rs`).
  pure def replays(later: str, earlier: str): bool = later == "h1r" and earlier == "h1"

  type ReviewState = Pending | Finished | Cancelled

  // `vouched`: how many of the influences that touched it, oldest first,
  // the user vouched for it over.
  type Review = { reviewer: str, commit: str, state: ReviewState, vouched: int }

  // A finding's outcome: `fixed`, or one that disputes the reviewer's
  // claim, such as `wont-fix` or `false-positive`.
  type Outcome = Fixed | WontFix | FalsePositive

  pure def disputes(outcome: Outcome): bool = outcome != Fixed

  type Resolution = Open | Resolved(Outcome)

  // A finding's proposal to settle it, the post that asks its reviewer.
  type Proposal = NoProposal | Proposed({ post: int, outcome: Outcome })

  // `reopenedBy`: the later reviews that reopened it, which count it too.
  type Finding = {
    review: int,
    blocker: bool,
    resolution: Resolution,
    proposal: Proposal,
    reopenedBy: Set[int],
  }

  // What a request does, as `plan` decides it.
  type Plan = Start | Wake(str) | Reviewing(int)

  // Where the one request that holds the claim of the work stands.
  type Request = Idle | Planned({ plan: Plan, commit: str }) | Recorded(int)

  // One influence on a reviewer, and the reviews it touched. A copy
  // (`copy_into`) names the influence it copies, NONE for none.
  type Influence = { reviewer: str, touched: Set[int], copyOf: int }

  pure val NONE = -1

  type State = {
    // The workspace's committed HEAD.
    head: str,
    reviews: int -> Review,
    findings: int -> Finding,
    // The influences Shoal recorded, by the order it recorded them.
    influences: int -> Influence,
    request: Request,
    // The reviews the reviewer was told of.
    told: Set[int],
    // The reopens of findings that pending reviews hold until their submit.
    held: Set[{ review: int, finding: int }],
    // The influences recorded whose message is on its way.
    sending: Set[int],
    // The posts that proposed an outcome, by post.
    proposals: int -> { finding: int, outcome: Outcome },
    nextId: int,
    // Ghost: the outcomes the reviewer or the user agreed to settle a
    // finding with.
    agreed: Set[{ finding: int, outcome: Outcome }],
    // Ghost: the influences each reviewer heard.
    heard: str -> Set[int],
    // Ghost: the influences each review's reviewer had heard when it wrote
    // the review or agreed to settle one of its findings.
    taint: int -> Set[int],
  }

  var st: State

  action init = st' = {
    head: "h1",
    reviews: Map(),
    findings: Map(),
    influences: Map(),
    request: Idle,
    told: Set(),
    held: Set(),
    sending: Set(),
    proposals: Map(),
    nextId: 1,
    agreed: Set(),
    heard: REVIEWERS.mapBy(_ => Set()),
    taint: Map(),
  }

  // ---- What the store reads

  pure def reviewers(s: State): Set[str] = s.reviews.keys().map(id => s.reviews.get(id).reviewer)

  pure def pendingOf(s: State, reviewer: str): Set[int] =
    s.reviews.keys().filter(id => s.reviews.get(id).reviewer == reviewer and s.reviews.get(id).state == Pending)

  // The findings review `review` counts: those it opened or reopened.
  pure def findingsOf(s: State, review: int): Set[int] =
    s.findings.keys().filter(f => counting(s, f).contains(review))

  pure def counting(s: State, f: int): Set[int] =
    Set(s.findings.get(f).review).union(s.findings.get(f).reopenedBy)

  pure def isOpen(s: State, f: int): bool = s.findings.get(f).resolution == Open

  // `Review::unresolved`: it ended with a finding still open.
  pure def unresolved(s: State, id: int): bool =
    s.reviews.get(id).state == Finished and findingsOf(s, id).exists(f => isOpen(s, f))

  // `Review::covers`: it ended with every finding resolved.
  pure def covers(s: State, id: int): bool =
    s.reviews.get(id).state == Finished and findingsOf(s, id).forall(f => not(isOpen(s, f)))

  // `influences::influenced`: anyone but the user influenced the reviewer.
  pure def influenced(s: State, reviewer: str): bool =
    s.influences.keys().exists(i => s.influences.get(i).reviewer == reviewer)

  // `influences::during`: the influences on its reviewer that touched
  // review `id`.
  pure def during(s: State, id: int): Set[int] =
    s.influences.keys().filter(i =>
      s.influences.get(i).reviewer == s.reviews.get(id).reviewer and s.influences.get(i).touched.contains(id)
    )

  // The influence `i` records, which a copy names.
  pure def origin(s: State, i: int): int =
    if (s.influences.get(i).copyOf == NONE) i else s.influences.get(i).copyOf

  // The influences the user vouched for review `id` over: the first
  // `vouched` of those that touched it (`influences_of` in `store.rs`).
  pure def vouchedOver(s: State, id: int): Set[int] = {
    val touched = during(s, id)
    touched.filter(i => touched.filter(j => j < i).size() < s.reviews.get(id).vouched)
  }

  // `Review::steered`: an influence touched it that the user did not vouch
  // for it over.
  pure def steered(s: State, id: int): bool = during(s, id).exclude(vouchedOver(s, id)) != Set()

  // ---- The attestation (`attest`, `may_carry_over`)

  pure def reviewsOf(s: State, commit: str): Set[int] =
    s.reviews.keys().filter(id => s.reviews.get(id).commit == commit)

  pure def attests(s: State, id: int): bool = covers(s, id) and not(steered(s, id))

  // The reviews that attest `commit`: none while one of its reviews has a
  // finding open or a reviewer still writes one; else those of it that
  // cover it unsteered, or without one, those of a series it replays.
  pure def attesting(s: State, commit: str): Set[int] = {
    val own = reviewsOf(s, commit)
    val failing = own.exists(id => unresolved(s, id))
    val running = own.exists(id => s.reviews.get(id).state == Pending)
    val covering = own.filter(id => attests(s, id))
    val carried = s.reviews.keys().filter(id =>
      replays(commit, s.reviews.get(id).commit) and attests(s, id)
    )
    if (failing or running) Set() else if (covering != Set()) covering else carried
  }

  // ---- Requests

  // The newest review a reviewer wrote of the work, as `reviewer_of`
  // finds it.
  pure def newest(s: State): Set[int] =
    s.reviews.keys().filter(id => s.reviews.keys().forall(other => other <= id))

  // `shoal review request`, `fresh` for a new reviewer: `plan` over the
  // reviewer it finds, under the claim of the work.
  action plan(fresh: bool): bool = all {
    st.request == Idle,
    val found = newest(st)
    val decided: Set[Plan] =
      if (fresh or found == Set()) Set(Start)
      else {
        val id = found.getOnlyElement()
        val review = st.reviews.get(id)
        if (influenced(st, review.reviewer)) Set(Start)
        else if (review.state != Pending) Set(Wake(review.reviewer))
        else if (review.commit == st.head) Set(Reviewing(id))
        // Refused: the reviewer writes a review of another commit.
        else Set()
      }
    all {
      decided != Set(),
      st' = { ...st, request: Planned({ plan: decided.getOnlyElement(), commit: st.head }) },
    }
  }

  // The new pending review of `commit` by `reviewer`, which writes it with
  // what its session holds.
  pure def recorded(s: State, reviewer: str, commit: str): State = {
    ...s,
    reviews: s.reviews.put(s.nextId, { reviewer: reviewer, commit: commit, state: Pending, vouched: 0 }),
    taint: s.taint.put(s.nextId, s.heard.get(reviewer)),
    request: Recorded(s.nextId),
    nextId: s.nextId + 1,
  }

  pure def plannedOf(request: Request): Set[{ plan: Plan, commit: str }] = match request {
    | Planned(planned) => Set(planned)
    | _ => Set()
  }

  pure def recordedOf(request: Request): Set[int] = match request {
    | Recorded(id) => Set(id)
    | _ => Set()
  }

  // A new reviewer's space, which records its review.
  action started(commit: str): bool = {
    val fresh = REVIEWERS.exclude(reviewers(st))
    all {
      fresh != Set(),
      nondet reviewer = fresh.oneOf()
      st' = recorded(st, reviewer, commit),
    }
  }

  // `record_request`: a start makes a new reviewer's space and records
  // its review. A wake records the review unless its reviewer writes
  // another (`store::request`), and starts a new reviewer instead when
  // anyone but the user influenced it since the plan (`store::wake`).
  action record: bool = all {
    plannedOf(st.request) != Set(),
    val planned = plannedOf(st.request).getOnlyElement()
    match planned.plan {
      | Start => started(planned.commit)
      | Wake(reviewer) =>
        if (pendingOf(st, reviewer) != Set()) st' = { ...st, request: Idle }
        else if (influenced(st, reviewer)) started(planned.commit)
        else st' = recorded(st, reviewer, planned.commit)
      | Reviewing(id) => st' = { ...st, request: Recorded(id) }
    },
  }

  // `tell`: the reviewer hears of its review unless it ended meanwhile,
  // which releases the claim.
  action tell: bool = all {
    recordedOf(st.request) != Set(),
    val id = recordedOf(st.request).getOnlyElement()
    st' = {
      ...st,
      told: if (st.reviews.get(id).state == Pending) st.told.union(Set(id)) else st.told,
      request: Idle,
    },
  }

  // ---- The reviewer

  pure def writing(s: State): Set[int] =
    s.told.filter(id => s.reviews.get(id).state == Pending)

  // `open_finding`: a finding of the pending review it was told of.
  action openFinding(blocker: bool): bool = all {
    writing(st) != Set(),
    nondet id = writing(st).oneOf()
    st' = {
      ...st,
      findings: st.findings.put(st.nextId, {
        review: id,
        blocker: blocker,
        resolution: Open,
        proposal: NoProposal,
        reopenedBy: Set(),
      }),
      nextId: st.nextId + 1,
    },
  }

  // `reopen_finding`: the pending review it was told of holds a reopen of
  // a finding resolved `fixed`.
  action reopen: bool = {
    val fixed = st.findings.keys().filter(f => st.findings.get(f).resolution == Resolved(Fixed))
    all {
      writing(st) != Set(),
      fixed != Set(),
      nondet id = writing(st).oneOf()
      nondet f = fixed.oneOf()
      st' = { ...st, held: st.held.union(Set({ review: id, finding: f })) },
    }
  }

  // `submit_reviewing`: the review ends, its findings delivered, and each
  // reopen it held of a finding still resolved `fixed` opens the finding
  // again (`reopens::post_held`).
  action submit: bool = all {
    writing(st) != Set(),
    nondet id = writing(st).oneOf()
    val posted = st.held.filter(h =>
      h.review == id and st.findings.keys().contains(h.finding) and
      st.findings.get(h.finding).resolution == Resolved(Fixed)
    ).map(h => h.finding)
    st' = {
      ...st,
      reviews: st.reviews.setBy(id, r => { ...r, state: Finished }),
      findings: st.findings.keys().mapBy(f =>
        if (posted.contains(f))
          { ...st.findings.get(f), resolution: Open, reopenedBy: st.findings.get(f).reopenedBy.union(Set(id)) }
        else st.findings.get(f)
      ),
      held: st.held.filter(h => h.review != id),
    },
  }

  // `review cancel`, by anyone: the review ends with its findings dropped.
  action cancel: bool = {
    val pending = st.reviews.keys().filter(id => st.reviews.get(id).state == Pending)
    all {
      pending != Set(),
      nondet id = pending.oneOf()
      st' = {
        ...st,
        reviews: st.reviews.setBy(id, r => { ...r, state: Cancelled }),
        findings: st.findings.keys().filter(f => st.findings.get(f).review != id).mapBy(f => st.findings.get(f)),
        held: st.held.filter(h => h.review != id),
      },
    }
  }

  // ---- The holder and the user settle findings

  pure def delivered(s: State): Set[int] =
    s.findings.keys().filter(f => s.reviews.get(s.findings.get(f).review).state == Finished)

  pure def resolved(s: State, f: int, outcome: Outcome): State =
    { ...s, findings: s.findings.setBy(f, x => { ...x, resolution: Resolved(outcome), proposal: NoProposal }) }

  // `resolve_thread` by the holder: `needs_agreement` turns a disputing
  // outcome of a blocker into a proposal, which replaces an earlier one.
  action holderResolves(outcome: Outcome): bool = {
    val open = delivered(st).filter(f => isOpen(st, f))
    all {
      open != Set(),
      nondet f = open.oneOf()
      if (st.findings.get(f).blocker and disputes(outcome)) st' = {
        ...st,
        findings: st.findings.setBy(f, x => { ...x, proposal: Proposed({ post: st.nextId, outcome: outcome }) }),
        proposals: st.proposals.put(st.nextId, { finding: f, outcome: outcome }),
        nextId: st.nextId + 1,
      } else st' = resolved(st, f, outcome),
    }
  }

  // `bring_into`: the influences on the reviewer `agreeing` touch review
  // `review`, as `touch_all` does for its own reviewer and `copy_into`
  // does with copies for another; one new to it withdraws the user's
  // vouch.
  pure def broughtInto(s: State, agreeing: str, review: int): State = {
    val reviewer = s.reviews.get(review).reviewer
    val heard = s.influences.keys().filter(i => s.influences.get(i).reviewer == agreeing)
    if (reviewer == agreeing) {
      val earlier = heard.filter(i => not(s.influences.get(i).touched.contains(review)))
      if (earlier == Set()) s else {
        ...s,
        influences: s.influences.keys().mapBy(i =>
          if (earlier.contains(i)) { ...s.influences.get(i), touched: s.influences.get(i).touched.union(Set(review)) }
          else s.influences.get(i)
        ),
        reviews: s.reviews.setBy(review, r => { ...r, vouched: 0 }),
      }
    } else {
      val copied = s.influences.keys().filter(c =>
        s.influences.get(c).reviewer == reviewer and s.influences.get(c).touched.contains(review)
      ).map(c => origin(s, c))
      val uncopied = heard.filter(i => not(copied.contains(origin(s, i))))
      if (uncopied == Set()) s else {
        ...uncopied.fold(s, (t, i) => {
          ...t,
          influences: t.influences.put(t.nextId, { reviewer: reviewer, touched: Set(review), copyOf: origin(s, i) }),
          nextId: t.nextId + 1,
        }),
        reviews: s.reviews.setBy(review, r => { ...r, vouched: 0 }),
      }
    }
  }

  // `record_reviewer_agreement`: every influence on the reviewer of the
  // finding `f` so far comes into each review that counts it.
  pure def agreedBy(s: State, f: int): State = {
    val agreeing = s.reviews.get(s.findings.get(f).review).reviewer
    counting(s, f).fold(s, (t, review) => broughtInto(t, agreeing, review))
  }

  // `answered`: the reviewer answers the surface of the proposal `post`,
  // which settles the finding only while it is still its proposal. It
  // agrees with what its session holds.
  action reviewerAnswers(post: int, agree: bool): bool = all {
    st.proposals.keys().contains(post),
    val f = st.proposals.get(post).finding
    val outcome = st.proposals.get(post).outcome
    val current = st.findings.keys().contains(f) and isOpen(st, f) and match st.findings.get(f).proposal {
      | Proposed(p) => p.post == post
      | NoProposal => false
    }
    all {
      current,
      val review = st.findings.get(f).review
      val reviewer = st.reviews.get(review).reviewer
      if (agree) st' = {
        ...agreedBy(resolved(st, f, outcome), f),
        agreed: st.agreed.union(Set({ finding: f, outcome: outcome })),
        taint: st.taint.keys().mapBy(id =>
          if (counting(st, f).contains(id)) st.taint.get(id).union(st.heard.get(reviewer))
          else st.taint.get(id)
        ),
      } else st' = { ...st, findings: st.findings.setBy(f, x => { ...x, proposal: NoProposal }) },
    },
  }

  // The user's resolve needs nobody's agreement.
  action userResolves(outcome: Outcome): bool = {
    val open = delivered(st).filter(f => isOpen(st, f))
    all {
      open != Set(),
      nondet f = open.oneOf()
      st' = { ...resolved(st, f, outcome), agreed: st.agreed.union(Set({ finding: f, outcome: outcome })) },
    }
  }

  // `resolve_thread --undo`: the holder reopens a finding it resolved.
  action undo: bool = {
    val closed = delivered(st).filter(f => not(isOpen(st, f)))
    all {
      closed != Set(),
      nondet f = closed.oneOf()
      st' = { ...st, findings: st.findings.setBy(f, x => { ...x, resolution: Open }) },
    }
  }

  // ---- Influence

  // `record_influence_on`: the reviewed agent tells a reviewer something,
  // which Shoal records, with the reviews it touches (`touched`), before
  // the message goes out.
  action influence: bool = all {
    reviewers(st) != Set(),
    nondet reviewer = reviewers(st).oneOf()
    val finishedOpen = st.reviews.keys().filter(id =>
      st.reviews.get(id).reviewer == reviewer and unresolved(st, id)
    )
    st' = {
      ...st,
      influences: st.influences.put(st.nextId, {
        reviewer: reviewer,
        touched: pendingOf(st, reviewer).union(finishedOpen),
        copyOf: NONE,
      }),
      sending: st.sending.union(Set(st.nextId)),
      nextId: st.nextId + 1,
    },
  }

  // The message reaches the reviewer's session, and the review it writes.
  action hear: bool = all {
    st.sending != Set(),
    nondet i = st.sending.oneOf()
    val reviewer = st.influences.get(i).reviewer
    st' = {
      ...st,
      sending: st.sending.exclude(Set(i)),
      heard: st.heard.setBy(reviewer, h => h.union(Set(i))),
      taint: st.taint.keys().mapBy(id =>
        if (st.reviews.get(id).reviewer == reviewer and st.reviews.get(id).state == Pending)
          st.taint.get(id).union(Set(i))
        else st.taint.get(id)
      ),
    },
  }

  // `vouch`: the user vouches for a review over the influences that
  // touched it so far.
  action vouch: bool = all {
    st.reviews.keys() != Set(),
    nondet id = st.reviews.keys().oneOf()
    st' = { ...st, reviews: st.reviews.setBy(id, r => { ...r, vouched: during(st, id).size() }) },
  }

  // ---- The workspace and the daemon

  // A push of a new commit, or a rebase that replays the series.
  action push: bool = all {
    nondet commit = COMMITS.exclude(Set(st.head)).oneOf()
    st' = { ...st, head: commit },
  }

  // A daemon restart drops the request in flight with its claim, and the
  // messages Shoal recorded but had not sent.
  action restart: bool = all {
    st.request != Idle or st.sending != Set(),
    st' = { ...st, request: Idle, sending: Set() },
  }

  action step = any {
    nondet fresh = Set(true, false).oneOf()
    plan(fresh),
    record,
    tell,
    nondet blocker = Set(true, false).oneOf()
    openFinding(blocker),
    reopen,
    submit,
    cancel,
    nondet outcome = Set(Fixed, WontFix, FalsePositive).oneOf()
    any { holderResolves(outcome), userResolves(outcome) },
    nondet agree = Set(true, false).oneOf()
    nondet post = st.proposals.keys().union(Set(0)).oneOf()
    reviewerAnswers(post, agree),
    undo,
    influence,
    hear,
    vouch,
    push,
    restart,
  }

  // ---- Invariants

  // A reviewer writes one review at a time.
  val onePendingPerReviewer: bool = reviewers(st).forall(r => pendingOf(st, r).size() <= 1)

  // A cancelled review keeps no findings or reopens, so it never delivers
  // any.
  val cancelledHasNoFindings: bool = st.findings.keys().forall(f =>
    counting(st, f).forall(id => st.reviews.get(id).state != Cancelled)
  ) and st.held.forall(h => st.reviews.get(h.review).state != Cancelled)

  // A blocker settled by an outcome that disputes it was agreed to with
  // that outcome, by its reviewer or the user.
  val disputedBlockerAgreed: bool = st.findings.keys().forall(f => {
    val finding = st.findings.get(f)
    match finding.resolution {
      | Resolved(outcome) =>
        finding.blocker and disputes(outcome) implies st.agreed.contains({ finding: f, outcome: outcome })
      | Open => true
    }
  })

  // A commit is attested only by a finished review, of it or of a series
  // it replays, whose findings are resolved, while no review of it has
  // one open or is still written.
  val attestedIsCovered: bool = COMMITS.forall(c => attesting(st, c).forall(id => all {
    covers(st, id),
    st.reviews.get(id).commit == c or replays(c, st.reviews.get(id).commit),
    reviewsOf(st, c).forall(other => not(unresolved(st, other)) and st.reviews.get(other).state != Pending),
  }))

  // A review that attests a commit was written and settled with no
  // influence the user did not vouch for it over.
  val attestedIsUnsteered: bool = COMMITS.forall(c => attesting(st, c).forall(id =>
    st.taint.get(id).subseteq(vouchedOver(st, id).map(i => origin(st, i)))
  ))

  val invariants: bool = all {
    onePendingPerReviewer,
    cancelledHasNoFindings,
    disputedBlockerAgreed,
    attestedIsCovered,
    attestedIsUnsteered,
  }

  // ---- Scenarios

  // A review the reviewed agent argued with while it was written stays
  // unattested until the user vouches for it.
  run anInfluencedReviewAttestsOnlyOnceVouchedTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(influence)
      .then(hear)
      .then(submit)
      .then(all { assert(attesting(st, "h1") == Set() and steered(st, 1)), vouch })
      .then(all { assert(attesting(st, "h1") == Set(1)), st' = st })

  // A rebase that replays the reviewed series carries the attestation
  // over, and a new commit does not.
  run aRebaseCarriesTheAttestationOverTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(submit)
      .then(st' = { ...st, head: "h1r" })
      .then(all { assert(attesting(st, "h1r") == Set(1) and attesting(st, "h2") == Set()), st' = st })

  // A stale answer to a replaced proposal settles nothing.
  run anAnswerToAReplacedProposalSettlesNothingTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(submit)
      .then(holderResolves(WontFix))
      .then(holderResolves(FalsePositive))
      .then(all { assert(st.proposals.keys() == Set(3, 4)), reviewerAnswers(3, true) })
      .fail()

  run anAnswerToTheCurrentProposalSettlesItTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(submit)
      .then(holderResolves(WontFix))
      .then(holderResolves(FalsePositive))
      .then(reviewerAnswers(4, true))
      .then(all { assert(st.findings.get(2).resolution == Resolved(FalsePositive)), st' = st })

  // A cancelled review delivers nothing and its reviewer submits nothing.
  run aCancelledReviewNeverSubmitsTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(cancel)
      .then(all { assert(st.findings == Map()), submit.fail() })

  // The holder reopens a blocker it resolved `fixed` after the reviewed
  // agent argued with the reviewer, and the reviewer agrees to dispute
  // it: the review it settles stays unattested until the user vouches.
  run anAgreementAfterAnInfluenceLeavesItsReviewUnattestedTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(submit)
      .then(holderResolves(Fixed))
      .then(all { assert(attesting(st, "h1") == Set(1)), influence })
      .then(all { assert(during(st, 1) == Set()), hear })
      .then(undo)
      .then(holderResolves(WontFix))
      .then(reviewerAnswers(4, true))
      .then(all { assert(attesting(st, "h1") == Set() and during(st, 1) == Set(3)), vouch })
      .then(all { assert(attesting(st, "h1") == Set(1)), st' = st })

  // The reviewed agent messages the reviewer after a request found it
  // and before the request records its review: a new reviewer takes the
  // review.
  run aWakeAfterAnInfluenceStartsANewReviewerTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(submit)
      .then(plan(false))
      .then(all { assert(st.request == Planned({ plan: Wake(st.reviews.get(1).reviewer), commit: "h1" })), influence })
      .then(hear)
      .then(record)
      .then(all {
        assert(st.reviews.get(3).reviewer != st.reviews.get(1).reviewer and st.taint.get(3) == Set()),
        tell,
      })

  // A later review reopens a finding, the holder resolves it `fixed`
  // again, the reviewed agent argues with their shared reviewer, and the
  // holder reopens and disputes it: the reviewer's agreement leaves both
  // reviews that count the finding unattested.
  run anAgreementLeavesEveryReviewOfTheFindingUnattestedTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(submit)
      .then(holderResolves(Fixed))
      .then(push)
      .then(all { assert(st.head != "h1"), plan(false) })
      .then(record)
      .then(tell)
      .then(reopen)
      .then(submit)
      .then(all { assert(counting(st, 2) == Set(1, 3)), holderResolves(Fixed) })
      .then(all { assert(attesting(st, st.head) == Set(3)), influence })
      .then(hear)
      .then(undo)
      .then(holderResolves(WontFix))
      .then(reviewerAnswers(5, true))
      .then(all { assert(attesting(st, st.head) == Set() and attesting(st, "h1") == Set()), st' = st })

  // A new reviewer, started after the first was influenced, reopens the
  // first one's finding, which the first one then agrees to dispute: the
  // new reviewer's review counts the influences too.
  run anAgreementReachesAReopenByAnotherReviewerTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(submit)
      .then(holderResolves(Fixed))
      .then(influence)
      .then(hear)
      .then(push)
      .then(plan(false))
      .then(record)
      .then(all { assert(st.reviews.get(4).reviewer != st.reviews.get(1).reviewer), tell })
      .then(reopen)
      .then(submit)
      .then(holderResolves(Fixed))
      .then(all { assert(attesting(st, st.head) == Set(4)), undo })
      .then(holderResolves(WontFix))
      .then(reviewerAnswers(5, true))
      .then(all {
        assert(attesting(st, st.head) == Set() and influenced(st, st.reviews.get(4).reviewer)),
        st' = st,
      })
}
