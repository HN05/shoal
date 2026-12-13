// The actions model `request/plan.rs`, `influences.rs`, `attestation.rs`,
// `store.rs`, `writing.rs` and `required.rs` in `crates/shoal-reviews/src`,
// and `threads/settling.rs` in `crates/shoal-coordination/src`.
module attestation {
  pure val REVIEWERS = Set("r1", "r2", "r3")
  pure val COMMITS = Set("h1", "h2", "h1r")

  // Models `replayed`.
  pure def replays(later: str, earlier: str): bool = later == "h1r" and earlier == "h1"

  type ReviewState = Pending | Finished | Cancelled

  type Review = { reviewer: str, commit: str, state: ReviewState, vouched: int }

  type Outcome = Fixed | WontFix | FalsePositive

  pure def disputes(outcome: Outcome): bool = outcome != Fixed

  type Resolution = Open | Resolved(Outcome)

  type Proposal = NoProposal | Proposed({ post: int, outcome: Outcome })

  type Finding = {
    review: int,
    blocker: bool,
    resolution: Resolution,
    proposal: Proposal,
    reopenedBy: Set[int],
  }

  type Plan = Start | Wake(str) | Reviewing(int)

  type Request = Idle | Planned({ plan: Plan, commit: str }) | Recorded(int)

  type Influence = { reviewer: str, touched: Set[int], copyOf: int }

  pure val NONE = -1

  type State = {
    head: str,
    reviews: int -> Review,
    findings: int -> Finding,
    influences: int -> Influence,
    request: Request,
    told: Set[int],
    held: Set[{ review: int, finding: int }],
    sending: Set[int],
    proposals: int -> { finding: int, outcome: Outcome },
    nextId: int,
    agreed: Set[{ finding: int, outcome: Outcome }],
    heard: str -> Set[int],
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

  pure def reviewers(s: State): Set[str] = s.reviews.keys().map(id => s.reviews.get(id).reviewer)

  pure def pendingOf(s: State, reviewer: str): Set[int] =
    s.reviews.keys().filter(id => s.reviews.get(id).reviewer == reviewer and s.reviews.get(id).state == Pending)

  pure def findingsOf(s: State, review: int): Set[int] =
    s.findings.keys().filter(f => counting(s, f).contains(review))

  pure def counting(s: State, f: int): Set[int] =
    Set(s.findings.get(f).review).union(s.findings.get(f).reopenedBy)

  pure def isOpen(s: State, f: int): bool = s.findings.get(f).resolution == Open

  // Models `Review::unresolved`.
  pure def unresolved(s: State, id: int): bool =
    s.reviews.get(id).state == Finished and findingsOf(s, id).exists(f => isOpen(s, f))

  // Models `Review::covers`.
  pure def covers(s: State, id: int): bool =
    s.reviews.get(id).state == Finished and findingsOf(s, id).forall(f => not(isOpen(s, f)))

  // Models `influences::influenced`.
  pure def influenced(s: State, reviewer: str): bool =
    s.influences.keys().exists(i => s.influences.get(i).reviewer == reviewer)

  // Models `influences::during`.
  pure def during(s: State, id: int): Set[int] =
    s.influences.keys().filter(i =>
      s.influences.get(i).reviewer == s.reviews.get(id).reviewer and s.influences.get(i).touched.contains(id)
    )

  pure def origin(s: State, i: int): int =
    if (s.influences.get(i).copyOf == NONE) i else s.influences.get(i).copyOf

  // Models `influences_of`.
  pure def vouchedOver(s: State, id: int): Set[int] = {
    val touched = during(s, id)
    touched.filter(i => touched.filter(j => j < i).size() < s.reviews.get(id).vouched)
  }

  // Models `Review::steered`.
  pure def steered(s: State, id: int): bool = during(s, id).exclude(vouchedOver(s, id)) != Set()

  pure def reviewsOf(s: State, commit: str): Set[int] =
    s.reviews.keys().filter(id => s.reviews.get(id).commit == commit)

  pure def attests(s: State, id: int): bool = covers(s, id) and not(steered(s, id))

  // Models `attest`, `may_carry_over`.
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

  // Models `reviewer_of`.
  pure def newest(s: State): Set[int] =
    s.reviews.keys().filter(id => s.reviews.keys().forall(other => other <= id))

  // Models `plan`.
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
        else Set()
      }
    all {
      decided != Set(),
      st' = { ...st, request: Planned({ plan: decided.getOnlyElement(), commit: st.head }) },
    }
  }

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

  action started(commit: str): bool = {
    val fresh = REVIEWERS.exclude(reviewers(st))
    all {
      fresh != Set(),
      nondet reviewer = fresh.oneOf()
      st' = recorded(st, reviewer, commit),
    }
  }

  // Models `record_request`, `store::request`, `store::wake`.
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

  // Models `Reviews::tell`.
  action tell: bool = all {
    recordedOf(st.request) != Set(),
    val id = recordedOf(st.request).getOnlyElement()
    st' = {
      ...st,
      told: if (st.reviews.get(id).state == Pending) st.told.union(Set(id)) else st.told,
      request: Idle,
    },
  }

  pure def writing(s: State): Set[int] =
    s.told.filter(id => s.reviews.get(id).state == Pending)

  // Models `open_finding`.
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

  // Models `reopen_finding`.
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

  // Models `submit_reviewing`, `reopens::post_held`.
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

  // Models `store::cancel`.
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

  pure def delivered(s: State): Set[int] =
    s.findings.keys().filter(f => s.reviews.get(s.findings.get(f).review).state == Finished)

  pure def resolved(s: State, f: int, outcome: Outcome): State =
    { ...s, findings: s.findings.setBy(f, x => { ...x, resolution: Resolved(outcome), proposal: NoProposal }) }

  // Models `resolve_thread`, `needs_agreement`.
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

  // Models `bring_into`, `touch_all`, `copy_into`.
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

  // Models `record_reviewer_agreement`.
  pure def agreedBy(s: State, f: int): State = {
    val agreeing = s.reviews.get(s.findings.get(f).review).reviewer
    counting(s, f).fold(s, (t, review) => broughtInto(t, agreeing, review))
  }

  // Models `answered`.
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

  action userResolves(outcome: Outcome): bool = {
    val open = delivered(st).filter(f => isOpen(st, f))
    all {
      open != Set(),
      nondet f = open.oneOf()
      st' = { ...resolved(st, f, outcome), agreed: st.agreed.union(Set({ finding: f, outcome: outcome })) },
    }
  }

  // Models `resolve_thread` with `--undo`.
  action undo: bool = {
    val closed = delivered(st).filter(f => not(isOpen(st, f)))
    all {
      closed != Set(),
      nondet f = closed.oneOf()
      st' = { ...st, findings: st.findings.setBy(f, x => { ...x, resolution: Open }) },
    }
  }

  // Models `record_influence_on`, `touched`.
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

  // Models `vouch`.
  action vouch: bool = all {
    st.reviews.keys() != Set(),
    nondet id = st.reviews.keys().oneOf()
    st' = { ...st, reviews: st.reviews.setBy(id, r => { ...r, vouched: during(st, id).size() }) },
  }

  action push: bool = all {
    nondet commit = COMMITS.exclude(Set(st.head)).oneOf()
    st' = { ...st, head: commit },
  }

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

  val onePendingPerReviewer: bool = reviewers(st).forall(r => pendingOf(st, r).size() <= 1)

  val cancelledHasNoFindings: bool = st.findings.keys().forall(f =>
    counting(st, f).forall(id => st.reviews.get(id).state != Cancelled)
  ) and st.held.forall(h => st.reviews.get(h.review).state != Cancelled)

  val disputedBlockerAgreed: bool = st.findings.keys().forall(f => {
    val finding = st.findings.get(f)
    match finding.resolution {
      | Resolved(outcome) =>
        finding.blocker and disputes(outcome) implies st.agreed.contains({ finding: f, outcome: outcome })
      | Open => true
    }
  })

  val attestedIsCovered: bool = COMMITS.forall(c => attesting(st, c).forall(id => all {
    covers(st, id),
    st.reviews.get(id).commit == c or replays(c, st.reviews.get(id).commit),
    reviewsOf(st, c).forall(other => not(unresolved(st, other)) and st.reviews.get(other).state != Pending),
  }))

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

  run aRebaseCarriesTheAttestationOverTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(submit)
      .then(st' = { ...st, head: "h1r" })
      .then(all { assert(attesting(st, "h1r") == Set(1) and attesting(st, "h2") == Set()), st' = st })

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

  run aCancelledReviewNeverSubmitsTest =
    init
      .then(plan(false))
      .then(record)
      .then(tell)
      .then(openFinding(true))
      .then(cancel)
      .then(all { assert(st.findings == Map()), submit.fail() })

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
