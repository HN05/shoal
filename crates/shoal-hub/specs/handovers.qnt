// A space leaving its machine, handed over or taken over, as
// docs/design/hub.md (Taking over a space, Hand-over) describes it: the
// hand-over the hub records of each machine the space leaves, the one the
// machine that hands it over records, the links the hub records, and the
// copies of the space. Each action names the decision it models:
// `handovers/decide.rs` on the hub and `handing_over/decide.rs` on the
// machine, both in `crates/shoal-hub/src/packages`.
module handovers {
  pure val MACHINES = Set("laptop", "desk", "server")
  // No machine: the hub keeps the space for want of one.
  pure val NONE = ""

  // Where a space that leaves a machine stands on the hub
  // (`HandoverState`), none before a hand-over or takeover and once it
  // ended.
  type HubState = NoHandover | Placed | Kept | Released | Continuing | Claimed

  // Where handing the space over stands on its machine (`HandingState`),
  // idle while none runs.
  type MachineState = Idle | Packaging | Placing | Unconfirmed | ReleasedHere | Stayed

  // The hand-over of the space from one machine, as the hub records it: its
  // state and the machine that continues it.
  type Handover = { state: HubState, to: str }

  // The machine the directory lists the space under, and the one whose
  // claim it holds, which the directory lists once its import reports the
  // space it reopened.
  var listed: str
  var claimant: str
  // Which machines have a copy, and whose copy keeps its restores, so its
  // agents come back there.
  var copies: str -> bool
  var restores: str -> bool
  // Each machine's link as the hub records it, whether it is leaving, and
  // whether the hub has yet to have it retire the spaces taken over from
  // it.
  var link: str -> bool
  var leaving: str -> bool
  var retireDue: str -> bool
  // The hand-over of the space from each machine, on the hub.
  var handover: str -> Handover
  // Each machine's own record of handing the space over.
  var handing: str -> MachineState

  pure val NO_HANDOVER = { state: NoHandover, to: NONE }

  action init = all {
    listed' = "laptop",
    claimant' = NONE,
    copies' = MACHINES.mapBy(m => m == "laptop"),
    restores' = MACHINES.mapBy(m => m == "laptop"),
    link' = MACHINES.mapBy(_ => true),
    leaving' = MACHINES.mapBy(_ => false),
    retireDue' = MACHINES.mapBy(_ => false),
    handover' = MACHINES.mapBy(_ => NO_HANDOVER),
    handing' = MACHINES.mapBy(_ => Idle),
  }

  // ---- The hub's decisions (`handovers/decide.rs`)

  // `Event::Back`: a machine that is back keeps each space the hub chose
  // no machine for, and the hand-over ends.
  pure def back(h: Handover): Handover =
    if (h.state == Placed or h.state == Kept or (h.state == Released and h.to == NONE))
      NO_HANDOVER
    else h

  // `decide_claim`: whether `claimer` takes over the space whose hand-over
  // from its machine stands as `h`, that machine `connected` as its link
  // is recorded.
  pure def claimTakes(h: Handover, claimer: str, connected: bool): bool =
    if (h.state == Continuing and h.to == claimer) true
    else if ((h.state == Released or h.state == Continuing)
      and h.to != NONE and h.to != claimer) false
    else not(connected)

  // `unchosen`: whether a space released without the hub's answer is still
  // its machine's own, which the hub chose no other machine for.
  pure def unchosen(h: Handover, listedHere: bool): bool =
    if (h.state == NoHandover) listedHere
    else h.state == Placed or h.state == Kept or (h.state == Released and h.to == NONE)

  // ---- The machine that hands the space over (`handing_over/decide.rs`)

  // `Event::Begin`, as its user walks away: recorded before the final
  // package goes. A hand-over takes only a space with something to do,
  // whose agents come back. The hub hears the machine is leaving as the
  // package arrives.
  action begins(m: str): bool = all {
    claimant' = claimant,
    listed == m,
    copies.get(m),
    restores.get(m),
    link.get(m),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    handing' = handing.set(m, Packaging),
    leaving' = leaving.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    retireDue' = retireDue, handover' = handover,
  }

  // `Event::Delivered`: the package reached the hub, which places the
  // space on a connected machine or keeps it (`Event::Placed`).
  action delivered(m: str, dest: str): bool = all {
    claimant' = claimant,
    handing.get(m) == Packaging,
    link.get(m),
    if (dest == NONE) true else dest != m and link.get(dest),
    handover.get(m).state != Claimed,
    handing' = handing.set(m, Placing),
    handover' = handover.set(m, { state: if (dest == NONE) Kept else Placed, to: dest }),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue,
  }

  // `Event::Stays` before any release went: the package did not reach the
  // hub or the hub had nowhere to send it. The restores stay.
  action packageFails(m: str): bool = all {
    claimant' = claimant,
    handing.get(m) == Packaging or handing.get(m) == Placing,
    handing' = handing.set(m, Stayed),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, handover' = handover,
  }

  // `Event::Releasing`, recorded before the word goes, then the release:
  // it reaches the hub or not, and its answer comes back or not. The hub
  // takes it only while it waits for it (`Event::Released`). The machine
  // keeps no restore unless the hub refused it (`Event::Confirmed`,
  // `Event::Stays`).
  action releases(m: str, reached: bool, answered: bool): bool = all {
    claimant' = claimant,
    handing.get(m) == Placing,
    val h = handover.get(m)
    val taken = reached and link.get(m) and (h.state == Placed or h.state == Kept)
    val refused = reached and answered and link.get(m) and not(taken)
    all {
      handover' = if (taken) handover.set(m, { state: Released, to: h.to }) else handover,
      handing' = handing.set(m,
        if (refused) Stayed else if (taken and answered) ReleasedHere else Unconfirmed),
      restores' = if (refused) restores else restores.set(m, false),
    },
    listed' = listed, copies' = copies, link' = link, leaving' = leaving, retireDue' = retireDue,
  }

  // `Event::Back` on the machine, and the hub's stay (`hear_stay`): the
  // machine forgets each hand-over but an unconfirmed one, and the hub keeps
  // it what it chose no machine for, and has it retire what went.
  action stays(m: str): bool = all {
    claimant' = claimant,
    link.get(m),
    handing' = handing.set(m, if (handing.get(m) == Unconfirmed) Unconfirmed else Idle),
    leaving' = leaving.set(m, false),
    handover' = handover.set(m, back(handover.get(m))),
    retireDue' = retireDue.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
  }

  // `Event::Answered`: once its link opened, the machine asks the hub about
  // its unconfirmed release, and a space still its own gets its restores
  // back.
  action asks(m: str): bool = all {
    claimant' = claimant,
    link.get(m),
    handing.get(m) == Unconfirmed,
    val own = unchosen(handover.get(m), listed == m)
    restores' = if (own) restores.set(m, true) else restores,
    handing' = handing.set(m, Idle),
    listed' = listed, copies' = copies, link' = link, leaving' = leaving,
    retireDue' = retireDue, handover' = handover,
  }

  // ---- Links

  action linkDrops(m: str): bool = all {
    claimant' = claimant,
    link.get(m),
    link' = link.set(m, false),
    listed' = listed, copies' = copies, restores' = restores, leaving' = leaving,
    retireDue' = retireDue, handover' = handover, handing' = handing,
  }

  // The hub records the link as it opens, in one write with the decision
  // that the machine is back, before the link retires what was taken over.
  action linkOpens(m: str): bool = all {
    claimant' = claimant,
    not(link.get(m)),
    link' = link.set(m, true),
    leaving' = leaving.set(m, false),
    handover' = handover.set(m, back(handover.get(m))),
    retireDue' = retireDue.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, handing' = handing,
  }

  // The hub restarts: every link ends with its run, and what its store
  // recorded stays, from which it resumes.
  action hubRestarts: bool = all {
    claimant' = claimant,
    link' = MACHINES.mapBy(_ => false),
    listed' = listed, copies' = copies, restores' = restores, leaving' = leaving,
    retireDue' = retireDue, handover' = handover, handing' = handing,
  }

  // The retirement of a linked machine that is not leaving, reading the
  // takeovers recorded before it: its copy of a space claimed elsewhere
  // goes (`Event::Retired`), and with the space its own record of handing
  // it over.
  action retires(m: str): bool = all {
    claimant' = claimant,
    link.get(m),
    retireDue.get(m),
    not(leaving.get(m)),
    val taken = handover.get(m).state == Claimed
    all {
      copies' = if (taken) copies.set(m, false) else copies,
      restores' = if (taken) restores.set(m, false) else restores,
      handover' = if (taken) handover.set(m, NO_HANDOVER) else handover,
      handing' = if (taken) handing.set(m, Idle) else handing,
    },
    retireDue' = retireDue.set(m, false),
    listed' = listed, link' = link, leaving' = leaving,
  }

  // ---- The hub continuing a released space, which a restart resumes

  // `Event::Continue`: the machine the hub placed it on, or for a space it
  // kept, the first connected one placement chooses.
  action continues(from: str, dest: str): bool = all {
    claimant' = claimant,
    val h = handover.get(from)
    all {
      h.state == Released,
      dest != from,
      dest != NONE,
      if (h.to == NONE) link.get(dest) else dest == h.to,
      handover' = handover.set(from, { state: Continuing, to: dest }),
    },
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, handing' = handing,
  }

  // The chosen machine claims the space, which the hub allows though the
  // machine it leaves is connected (`decide_claim`), and imports it. The
  // hand-over stays continuing until the call that asked it ends.
  action imports(from: str): bool = all {
    val h = handover.get(from)
    all {
      h.state == Continuing,
      link.get(h.to),
      not(copies.get(h.to)),
      claimant == NONE,
      claimant' = h.to,
      copies' = copies.set(h.to, true),
      restores' = restores.set(h.to, true),
    },
    listed' = listed, handover' = handover, link' = link, leaving' = leaving,
    retireDue' = retireDue, handing' = handing,
  }

  // The claimer's import reports the space it reopened, and the directory
  // lists the space there.
  action reports: bool = all {
    claimant != NONE,
    listed' = claimant,
    claimant' = NONE,
    copies' = copies, restores' = restores, handover' = handover, link' = link,
    leaving' = leaving, retireDue' = retireDue, handing' = handing,
  }

  // `Event::Continued`: the call that asked the chosen machine ended, its
  // answer `answered` or lost. A claim it answered, or that the claimer's
  // report proves, moves the space there, and the machine it left retires
  // its copy at once unless it is still leaving. A claim whose answer was
  // lost and that no report proves yet waits for that report. Without a
  // claim, the space stays where it is.
  action continued(from: str, answered: bool): bool = all {
    val h = handover.get(from)
    val reported = listed == h.to
    val claimed = reported or claimant == h.to
    val went = claimed and (answered or reported)
    all {
      h.state == Continuing,
      // A machine answers only once it imported, so claimed, the space.
      answered implies claimed,
      handover' = if (went) handover.set(from, { state: Claimed, to: h.to })
        else if (claimed) handover
        else handover.set(from, NO_HANDOVER),
      claimant' = claimant,
      retireDue' = if (went and link.get(from) and not(leaving.get(from)))
        retireDue.set(from, true) else retireDue,
    },
    copies' = copies, restores' = restores, listed' = listed, link' = link,
    leaving' = leaving, handing' = handing,
  }

  // ---- Takeovers

  // `dest` takes the space over from the hub's package, as `shoal restore`
  // or a takeover after going dark: the write that records it reads the
  // owner's recorded link (`decide_claim`).
  action takesOver(dest: str): bool = all {
    val owner = listed
    val h = handover.get(owner)
    all {
      dest != owner,
      not(copies.get(dest)),
      link.get(dest),
      claimTakes(h, dest, link.get(owner)),
      copies' = copies.set(dest, true),
      restores' = restores.set(dest, true),
      claimant == NONE,
      listed' = dest,
      handover' = handover.set(owner, { state: Claimed, to: dest }),
    },
    claimant' = claimant,
    link' = link, leaving' = leaving, retireDue' = retireDue, handing' = handing,
  }

  action step = any {
    nondet m = MACHINES.oneOf()
    nondet dest = MACHINES.union(Set(NONE)).oneOf()
    nondet reached = Bool.oneOf()
    nondet answered = Bool.oneOf()
    any {
      begins(m),
      delivered(m, dest),
      packageFails(m),
      releases(m, reached, answered),
      stays(m),
      asks(m),
      linkDrops(m),
      linkOpens(m),
      retires(m),
      continues(m, dest),
      imports(m),
      continued(m, answered),
      reports,
      takesOver(m),
    },
    hubRestarts,
  }

  // ---- Invariants

  // The space is never lost: the machine the directory lists it under has
  // a copy.
  val theListedMachineHasACopy = copies.get(listed)

  // A copy on a machine the directory no longer lists the space under is
  // one taken over from it, which that machine retires once the call that
  // continued it elsewhere ended.
  val anUnlistedCopyRetires = MACHINES.forall(m =>
    (copies.get(m) and m != listed and m != claimant) implies
      (handover.get(m).state == Claimed or handover.get(m).state == Continuing))

  // #3842: once a linked machine that is not leaving retired what was
  // taken over, no copy of it runs on two machines, so a takeover never
  // races the owner's reconnect. A copy whose hand-over still continues
  // retires once the call that continued it ends.
  val noCopyOutlivesARetirement = MACHINES.forall(m =>
    (link.get(m) and not(leaving.get(m)) and not(retireDue.get(m)))
      implies not(copies.get(m) and m != listed and m != claimant
        and handover.get(m).state != Continuing))

  // A space its machine left, or may have left, keeps no restore there.
  val aReleaseDropsTheRestore = MACHINES.forall(m =>
    (handing.get(m) == Unconfirmed or handing.get(m) == ReleasedHere)
      implies not(restores.get(m)))

  // #3445: a refused or unsent release keeps the space's restore.
  val aStayKeepsTheRestore = MACHINES.forall(m =>
    (handing.get(m) == Stayed and copies.get(m)) implies restores.get(m))

  // The hub hands a space it continues to a machine other than the one it
  // leaves, and a claimed one is listed there.
  val aClaimIsListed = MACHINES.forall(m =>
    handover.get(m).state == Claimed implies (handover.get(m).to != m and m != listed))

  val invariants = and {
    theListedMachineHasACopy,
    anUnlistedCopyRetires,
    noCopyOutlivesARetirement,
    aReleaseDropsTheRestore,
    aStayKeepsTheRestore,
    aClaimIsListed,
  }

  // ---- Scenarios

  // #3842: an owner whose link opened before the takeover's write keeps
  // the space, since the write reads the recorded link.
  run aTakeoverAfterTheOwnersReconnectIsRefusedTest =
    init
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(takesOver("desk"))
      .fail()

  // #3842: a takeover recorded before the owner's link opened is what the
  // link's retirement reads, so the owner's copy goes.
  run aTakeoverBeforeTheOwnersReconnectRetiresItsCopyTest =
    init
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and listed == "desk" and invariants)

  // A hand-over continues on the machine the hub placed it on, and the
  // machine it left retires its copy once its user is back, not while it
  // is leaving: #3445's cancelled shutdown leaves no copy on both.
  run aHandOverRetiresOnceItsMachineStaysTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(releases("laptop", true, true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(reports)
      .then(continued("laptop", true))
      .expect(listed == "desk" and copies.get("laptop") and not(restores.get("laptop")))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and invariants)

  // #3445: a release the hub refused, since the machine came back first,
  // keeps the space and its restore.
  run aRefusedReleaseKeepsTheRestoreTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(releases("laptop", true, true))
      .expect(handing.get("laptop") == Stayed and restores.get("laptop") and invariants)

  // #4220: a release whose answer never came, which the hub kept for want
  // of a machine, gets its restore back once the link opens again.
  run anUnconfirmedReleaseTheHubKeptResumesTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", NONE))
      .then(releases("laptop", true, false))
      .expect(not(restores.get("laptop")))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(asks("laptop"))
      .expect(restores.get("laptop") and listed == "laptop" and invariants)

  // #4220: an unconfirmed release that went elsewhere keeps no restore,
  // and the copy retires.
  run anUnconfirmedReleaseThatWentRetiresTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(releases("laptop", true, false))
      .then(continues("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(imports("laptop"))
      .then(reports)
      .then(continued("laptop", true))
      .then(linkOpens("laptop"))
      .then(asks("laptop"))
      .then(retires("laptop"))
      .expect(not(restores.get("laptop")) and not(copies.get("laptop")) and invariants)

  // A chat follows its workspace only once the call that continued the
  // workspace ended: the workspace's claim leaves it continuing.
  run aClaimLeavesTheHandOverContinuingUntilItsCallEndsTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(releases("laptop", true, true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(reports)
      .expect(handover.get("laptop").state == Continuing and listed == "desk" and invariants)
      .then(continued("laptop", true))
      .expect(handover.get("laptop").state == Claimed)

  // A claim whose answer was lost keeps the hand-over continuing, so the
  // chats in its worktree wait, until the claimer's report proves it.
  run aClaimWhoseAnswerWasLostGoesThroughByItsReportTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(releases("laptop", true, true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", false))
      .expect(handover.get("laptop").state == Continuing and invariants)
      .then(reports)
      .then(continued("laptop", false))
      .expect(handover.get("laptop").state == Claimed and invariants)

  // A machine that died after its placement and before its release keeps
  // no other machine from taking the space over from the hub's package.
  run anUnreleasedPlacementBlocksNoTakeoverTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkDrops("desk"))
      .then(takesOver("server"))
      .expect(listed == "server" and invariants)

  // A retirement that runs while the call that continued the space
  // elsewhere has not ended keeps the copy, which retires once the call
  // ends.
  run aCopyRetiresOnceItsContinuingCallEndsTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(releases("laptop", true, true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(reports)
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(copies.get("laptop") and invariants)
      .then(continued("laptop", true))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and invariants)

  // A restart of the hub resumes a released space from its record.
  run aHubRestartResumesAHandOverTest =
    init
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(releases("laptop", true, true))
      .then(hubRestarts)
      .then(linkOpens("desk"))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(reports)
      .then(continued("laptop", true))
      .expect(listed == "desk" and handover.get("laptop").state == Claimed and invariants)
}
