// The actions model `handovers/decide.rs` on the hub and
// `handing_over/decide.rs` on the machine, both in
// `crates/shoal-hub/src/packages`.

module handoverSteps {
  pure val NONE = ""

  type HubState = NoHandover | Placed | Kept | Released | Continuing | Importing | Claimed

  type MachineState = Idle | Packaging | Placing | Unconfirmed | ReleasedHere | Stayed

  type Handover = { state: HubState, to: str, dark: bool }

  pure val NO_HANDOVER = { state: NoHandover, to: NONE, dark: false }

  // Models `Event::Back`.
  pure def back(h: Handover): Handover =
    if (h.state == Placed or h.state == Kept or (h.state == Released and h.to == NONE))
      NO_HANDOVER
    else h

  // Models `decide_claim`, `ClaimRefused::HandedTo`.
  pure def handedTo(h: Handover, claimer: str): bool =
    (h.state == Released or h.state == Continuing or h.state == Importing)
      and h.to != NONE and h.to != claimer

  // Models `decide_claim`.
  pure def claimTakes(h: Handover, claimer: str, connected: bool): bool =
    if ((h.state == Released or h.state == Continuing or h.state == Importing)
      and h.to != NONE) false
    else not(connected)

  pure def unchosen(h: Handover, listedHere: bool): bool =
    if (h.state == NoHandover) listedHere
    else h.state == Placed or h.state == Kept or (h.state == Released and h.to == NONE)
}

module handovers {
  import handoverSteps.*

  pure val MACHINES = Set("laptop", "desk", "server")
  // The machines that run heavy agents, as the space's is. The server's
  // `max_heavy_agents` is 0, so placement skips it and it never bids for
  // the space's task in the pool.
  pure val RUNS_HEAVY = Set("laptop", "desk")

  var listed: str
  var copies: str -> bool
  var restores: str -> bool
  var starting: str -> bool
  var link: str -> bool
  var leaving: str -> bool
  var retireDue: str -> bool
  // Whether a machine retired its copy and its answer has yet to reach the
  // hub, which keeps its record of the takeover until it hears.
  var answering: str -> bool
  var handover: str -> Handover
  var handing: str -> MachineState
  var package: str
  var word: str -> int
  var releasing: str -> bool
  // Models `Event::Released`.
  var placements: str -> int
  var queued: str -> bool
  var aside: str -> bool
  var started: str -> bool
  var packageLaunch: bool
  var launching: bool
  var tookOver: bool
  // Whether a machine's copy holds work the package the space was taken
  // over from lacks, and where a retirement left that work: handed on to
  // the space's machine as a checkpoint, or in its own removal record.
  var newer: str -> bool
  var handedOn: str -> bool
  var keptHere: str -> bool
  // Whether a machine's copy of the workspace is prepared, and whether the
  // package carries the files of a prepared one or the inputs of a
  // preparation, which the destination carries out as a new start's.
  var prepared: str -> bool
  var packagePrepared: bool

  action init = {
    nondet withLaunch = Bool.oneOf()
    nondet ready = Bool.oneOf()
    // Only a new start's workspace prepares, with the launch it waits for.
    initFrom(withLaunch, ready or not(withLaunch))
  }

  action initWith(withLaunch: bool): bool = initFrom(withLaunch, true)

  action initFrom(withLaunch: bool, ready: bool): bool = all {
    listed' = "laptop",
    copies' = MACHINES.mapBy(m => m == "laptop"),
    restores' = MACHINES.mapBy(m => m == "laptop" and not(withLaunch)),
    queued' = MACHINES.mapBy(m => m == "laptop" and withLaunch),
    aside' = MACHINES.mapBy(_ => false),
    started' = MACHINES.mapBy(_ => false),
    starting' = MACHINES.mapBy(_ => false),
    packageLaunch' = false,
    launching' = withLaunch,
    tookOver' = false,
    newer' = MACHINES.mapBy(_ => false),
    handedOn' = MACHINES.mapBy(_ => false),
    keptHere' = MACHINES.mapBy(_ => false),
    prepared' = MACHINES.mapBy(m => m == "laptop" and ready),
    packagePrepared' = false,
    link' = MACHINES.mapBy(_ => true),
    leaving' = MACHINES.mapBy(_ => false),
    retireDue' = MACHINES.mapBy(_ => false),
    answering' = MACHINES.mapBy(_ => false),
    handover' = MACHINES.mapBy(_ => NO_HANDOVER),
    handing' = MACHINES.mapBy(_ => Idle),
    package' = NONE,
    word' = MACHINES.mapBy(_ => 0),
    releasing' = MACHINES.mapBy(_ => false),
    placements' = MACHINES.mapBy(_ => 0),
  }

  // ---- The machine that hands the space over (`handing_over/decide.rs`)

  // Models `Event::Begin`.
  action begins(m: str): bool = all {
    listed == m,
    copies.get(m),
    restores.get(m) or queued.get(m) or starting.get(m),
    link.get(m),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    handing' = handing.set(m, Packaging),
    leaving' = leaving.set(m, true),
    restores' = restores.set(m, restores.get(m) or starting.get(m)),
    starting' = starting.set(m, false),
    listed' = listed, copies' = copies, link' = link,
    retireDue' = retireDue, answering' = answering, handover' = handover,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Event::Delivered`, `Event::Placed`.
  action delivered(m: str, dest: str): bool = all {
    handing.get(m) == Packaging,
    link.get(m),
    if (dest == NONE) true else dest != m and link.get(dest) and RUNS_HEAVY.contains(dest),
    // The hub refuses a placement while it carries an earlier hand-over
    // on, or another machine claimed the space (`Event::Placed`).
    Set(NoHandover, Placed, Kept).contains(handover.get(m).state),
    handing' = handing.set(m, Placing),
    handover' = handover.set(m, { state: if (dest == NONE) Kept else Placed, to: dest, dark: false }),
    placements' = placements.set(m, placements.get(m) + 1),
    package' = m,
    packageLaunch' = queued.get(m),
    launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = prepared.get(m),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering,
    word' = word, releasing' = releasing,
    queued' = queued, aside' = aside, started' = started, starting' = starting,
  }

  // Models `Event::Stays`.
  action packageFails(m: str): bool = all {
    handing.get(m) == Packaging or handing.get(m) == Placing,
    handing' = handing.set(m, Stayed),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handover' = handover,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Event::Releasing`.
  action leaves(m: str): bool = all {
    handing.get(m) == Placing,
    handing' = handing.set(m, Unconfirmed),
    restores' = restores.set(m, false),
    queued' = queued.set(m, false),
    aside' = aside.set(m, aside.get(m) or queued.get(m)),
    releasing' = releasing.set(m, true),
    word' = word.set(m, if (link.get(m)) placements.get(m) else 0),
    placements' = placements,
    listed' = listed, copies' = copies, link' = link, leaving' = leaving,
    retireDue' = retireDue, answering' = answering, handover' = handover, package' = package,
    started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Event::Released`, `Event::Confirmed`, `Event::Stays`.
  action arrives(m: str, answered: bool): bool = all {
    word.get(m) != 0,
    link.get(m),
    val h = handover.get(m)
    val taken = (h.state == Placed or h.state == Kept) and word.get(m) == placements.get(m)
    val heard = answered and releasing.get(m)
    all {
      handover' = if (taken) handover.set(m, { ...h, state: Released }) else handover,
      handing' = if (heard) handing.set(m, if (taken) ReleasedHere else Stayed) else handing,
      restores' = if (heard and not(taken)) restores.set(m, true) else restores,
      queued' = if (heard and not(taken)) bringBack(m) else queued,
      aside' = if (heard and not(taken)) aside.set(m, false) else aside,
      releasing' = if (heard) releasing.set(m, false) else releasing,
    },
    word' = word.set(m, 0), placements' = placements,
    listed' = listed, copies' = copies, link' = link, leaving' = leaving,
    retireDue' = retireDue, answering' = answering, package' = package,
    started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  action timesOut(m: str): bool = all {
    releasing.get(m),
    releasing' = releasing.set(m, false),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handover' = handover,
    handing' = handing, package' = package, word' = word, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Event::Back`, `hear_stay`.
  action stays(m: str): bool = all {
    link.get(m),
    handing' = handing.set(m, if (handing.get(m) == Unconfirmed) Unconfirmed else Idle),
    leaving' = leaving.set(m, false),
    handover' = handover.set(m, back(handover.get(m))),
    retireDue' = retireDue.set(m, true), answering' = answering,
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Event::Answered`, `keep_unchosen`.
  action asks(m: str): bool = all {
    link.get(m),
    handing.get(m) == Unconfirmed,
    not(releasing.get(m)),
    val own = unchosen(handover.get(m), listed == m)
    all {
      restores' = if (own) restores.set(m, true) else restores,
      queued' = if (own) bringBack(m) else queued,
      aside' = if (own) aside.set(m, false) else aside,
      handover' = handover.set(m, back(handover.get(m))),
    },
    handing' = handing.set(m, Idle),
    listed' = listed, copies' = copies, link' = link, leaving' = leaving,
    retireDue' = retireDue, answering' = answering, package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  def bringBack(m: str): str -> bool =
    queued.set(m, queued.get(m) or aside.get(m))

  action startsAgent(m: str): bool = all {
    copies.get(m),
    queued.get(m),
    // The launch waits for its workspace's preparation.
    prepared.get(m),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    queued' = queued.set(m, false),
    started' = started.set(m, true),
    starting' = starting,
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handover' = handover,
    handing' = handing, package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    aside' = aside, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // A machine's preparation of its copy finishes. A hand-over under way
  // holds it, as its stop does.
  action prepares(m: str): bool = all {
    copies.get(m),
    not(prepared.get(m)),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    prepared' = prepared.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, starting' = starting,
    link' = link, leaving' = leaving, retireDue' = retireDue, answering' = answering, handover' = handover,
    handing' = handing, package' = package, word' = word, releasing' = releasing,
    placements' = placements, queued' = queued, aside' = aside, started' = started,
    packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    packagePrepared' = packagePrepared,
  }

  action restoreStarts(m: str): bool = all {
    copies.get(m),
    restores.get(m),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    restores' = restores.set(m, false),
    starting' = starting.set(m, true),
    listed' = listed, copies' = copies, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handover' = handover,
    handing' = handing, package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started,
    packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }


  action linkDrops(m: str): bool = all {
    link.get(m),
    link' = link.set(m, false),
    answering' = answering.set(m, false),
    listed' = listed, copies' = copies, restores' = restores, leaving' = leaving,
    retireDue' = retireDue, handover' = handover, handing' = handing,
    package' = package,
    word' = word.set(m, 0), releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  action linkOpens(m: str): bool = all {
    not(link.get(m)),
    link' = link.set(m, true),
    leaving' = leaving.set(m, false),
    handover' = handover.set(m, back(handover.get(m))),
    retireDue' = retireDue.set(m, true), answering' = answering,
    listed' = listed, copies' = copies, restores' = restores, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  action hubRestarts: bool = all {
    link' = MACHINES.mapBy(_ => false),
    answering' = MACHINES.mapBy(_ => false),
    listed' = listed, copies' = copies, restores' = restores, leaving' = leaving,
    retireDue' = retireDue, handover' = handover, handing' = handing,
    package' = package,
    word' = MACHINES.mapBy(_ => 0), releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // A machine retires its copy, when asked to, and the hub hears of it.
  action retires(m: str): bool = retiresHandingOn(m, true).then(any {
    hearsRetired(m),
    all { not(answering.get(m)), asBefore },
  })

  action asBefore: bool = all {
    listed' = listed, copies' = copies, restores' = restores, starting' = starting,
    link' = link, leaving' = leaving, retireDue' = retireDue, answering' = answering,
    handover' = handover, handing' = handing, package' = package, word' = word,
    releasing' = releasing, placements' = placements, queued' = queued, aside' = aside,
    started' = started, packageLaunch' = packageLaunch, launching' = launching,
    tookOver' = tookOver, newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Hub::retire`, and `Spaces::retire_space`: a copy that holds
  // newer work keeps it in its removal record, and hands it on to the
  // space's machine when that machine takes it. The hub asks only while
  // `claims::retires`.
  action retiresHandingOn(m: str, delivered: bool): bool = all {
    link.get(m),
    retireDue.get(m),
    not(leaving.get(m)),
    // The claim and the listing move together here, so the copy listed
    // is the one `claims::retires` keeps.
    val taken = handover.get(m).state == Claimed and listed != m
    val holds = taken and newer.get(m)
    all {
      keptHere' = if (holds) keptHere.set(m, true) else keptHere,
      handedOn' = if (holds and delivered) handedOn.set(m, true) else handedOn,
      copies' = if (taken) copies.set(m, false) else copies,
      restores' = if (taken) restores.set(m, false) else restores,
      starting' = if (taken) starting.set(m, false) else starting,
      queued' = if (taken) queued.set(m, false) else queued,
      aside' = if (taken) aside.set(m, false) else aside,
      answering' = if (taken) answering.set(m, true) else answering,
      handing' = if (taken) handing.set(m, Idle) else handing,
    },
    retireDue' = retireDue.set(m, false),
    listed' = listed, link' = link, leaving' = leaving, handover' = handover,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    started' = started, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `Event::Retired`: the answer reaches the hub, which ends its
  // record of the takeover.
  action hearsRetired(m: str): bool = all {
    link.get(m),
    answering.get(m),
    answering' = answering.set(m, false),
    handover' = if (handover.get(m).state == Claimed) handover.set(m, NO_HANDOVER) else handover,
    listed' = listed, copies' = copies, restores' = restores, starting' = starting,
    link' = link, leaving' = leaving, retireDue' = retireDue,
    handing' = handing, package' = package, word' = word, releasing' = releasing,
    placements' = placements, queued' = queued, aside' = aside, started' = started,
    packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // The call that asked for the retirement times out, or its answer
  // fails to arrive, while the link stays.
  action losesAnswer(m: str): bool = all {
    answering.get(m),
    answering' = answering.set(m, false),
    listed' = listed, copies' = copies, restores' = restores, starting' = starting,
    link' = link, leaving' = leaving, retireDue' = retireDue, handover' = handover,
    handing' = handing, package' = package, word' = word, releasing' = releasing,
    placements' = placements, queued' = queued, aside' = aside, started' = started,
    packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // A machine changes its copy after the package another machine may take
  // the space over from.
  action changes(m: str): bool = all {
    copies.get(m),
    newer' = newer.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, starting' = starting,
    link' = link, leaving' = leaving, retireDue' = retireDue, answering' = answering, handover' = handover,
    handing' = handing, package' = package, word' = word, releasing' = releasing,
    placements' = placements, queued' = queued, aside' = aside, started' = started,
    packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }


  // Models `Event::Continue`. A kept space goes to the machine that wins
  // its task in the pool (`continue_won`), which runs heavy agents.
  action continues(from: str, dest: str): bool = all {
    val h = handover.get(from)
    all {
      h.state == Released,
      dest != from,
      dest != NONE,
      if (h.to == NONE) link.get(dest) and RUNS_HEAVY.contains(dest) else dest == h.to,
      handover' = handover.set(from, { ...h, state: Continuing, to: dest }),
    },
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `decide_claim`.
  action imports(from: str): bool = all {
    val h = handover.get(from)
    all {
      h.state == Continuing,
      link.get(h.to),
      not(copies.get(h.to)),
      handover' = handover.set(from, { ...h, state: Importing }),
      copies' = copies.set(h.to, true),
      restores' = restores.set(h.to, true),
      queued' = queued.set(h.to, packageLaunch),
      // A package of a workspace still preparing carries the inputs of its
      // preparation, which the destination carries out as a new start's.
      prepared' = prepared.set(h.to, packagePrepared),
      listed' = h.to,
    },
    link' = link, leaving' = leaving, retireDue' = retireDue, answering' = answering, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    packagePrepared' = packagePrepared,
  }



  def retiresOnceClaimed(from: str): str -> bool =
    if (link.get(from) and not(leaving.get(from))) retireDue.set(from, true) else retireDue

  // Models `Event::Continued`.
  action continued(from: str, answered: bool): bool = all {
    val h = handover.get(from)
    val went = h.state == Importing and answered
    all {
      h.state == Continuing or h.state == Importing,
      answered implies h.state == Importing,
      handover' = if (went) handover.set(from, { ...h, state: Claimed })
        else if (h.state == Importing) handover
        else handover.set(from, NO_HANDOVER),
      retireDue' = if (went) retiresOnceClaimed(from) else retireDue,
    },
    answering' = answering,
    copies' = copies, restores' = restores, listed' = listed, link' = link,
    leaving' = leaving, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }


  // Models `Event::Refused`: the machine whose bid won the space's task has
  // no room for it any more, so the space waits for another.
  action refused(from: str): bool = all {
    val h = handover.get(from)
    all {
      h.state == Continuing,
      handover' = handover.set(from, { ...h, state: Released, to: NONE }),
    },
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }

  // Models `record_arrivals`, `kept::listed`, `Event::Arrived`, and
  // `Event::Returned` for a space taken over from `m` that came back.
  action reports(m: str): bool = all {
    listed == m,
    copies.get(m),
    link.get(m),
    package' = if (package == m) package else NONE,
    val importing = MACHINES.filter(f =>
      handover.get(f).state == Importing and handover.get(f).to == m)
    all {
      handover' = MACHINES.mapBy(f =>
        if (importing.contains(f)) { ...handover.get(f), state: Claimed, to: m }
        else if (f == m and handover.get(f).state == Claimed) NO_HANDOVER
        else handover.get(f)),
      retireDue' = MACHINES.mapBy(f =>
        retireDue.get(f) or (importing.contains(f) and link.get(f) and not(leaving.get(f)))),
    },
    answering' = answering,
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, handing' = handing,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = packagePrepared,
  }


  // Models `decide_claim`, which refuses a claim while any hand-over of
  // the space hands it to another machine.
  action takesOver(dest: str): bool = all {
    val owner = listed
    val h = handover.get(owner)
    all {
      dest != owner,
      not(copies.get(dest)),
      link.get(dest),
      claimTakes(h, dest, link.get(owner)),
      MACHINES.forall(f => not(handedTo(handover.get(f), dest))),
      copies' = copies.set(dest, true),
      restores' = restores.set(dest, true),
      listed' = dest,
      handover' = handover.set(owner, { ...h, state: Claimed, to: dest }),
      queued' = queued.set(dest, queued.get(owner) or aside.get(owner)),
      prepared' = prepared.set(dest, prepared.get(owner)),
    },
    link' = link, leaving' = leaving, retireDue' = retireDue, answering' = answering, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch,
    launching' = launching, tookOver' = true,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    packagePrepared' = packagePrepared,
  }

  // `Event::TakenOver`: the hub takes the space of a machine that stayed
  // dark over through its pool, where it waits released to no machine until
  // one wins it, from the package that machine sent. A machine sends one
  // only of a space no import still brings to it. The dark machine keeps
  // its copy, its restores and its launch, as after any takeover, until it
  // retires its copy.
  action takesOverThroughPool(owner: str): bool = all {
    val h = handover.get(owner)
    all {
      listed == owner,
      not(link.get(owner)),
      h.state == NoHandover or h.state == Placed or h.state == Kept,
      MACHINES.forall(f => not(Set(Continuing, Importing).contains(handover.get(f).state))),
      handover' = handover.set(owner, { state: Released, to: NONE, dark: true }),
      package' = owner,
      packageLaunch' = (queued.get(owner) or aside.get(owner)),
    },
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, answering' = answering, handing' = handing,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting,
    launching' = launching, tookOver' = true,
    newer' = newer, handedOn' = handedOn, keptHere' = keptHere,
    prepared' = prepared, packagePrepared' = prepared.get(owner),
  }

  action step = any {
    nondet m = MACHINES.oneOf()
    nondet dest = MACHINES.union(Set(NONE)).oneOf()
    nondet answered = Bool.oneOf()
    any {
      begins(m),
      delivered(m, dest),
      packageFails(m),
      leaves(m),
      arrives(m, answered),
      timesOut(m),
      stays(m),
      asks(m),
      linkDrops(m),
      linkOpens(m),
      retiresHandingOn(m, answered),
      hearsRetired(m),
      losesAnswer(m),
      changes(m),
      continues(m, dest),
      imports(m),
      continued(m, answered),
      refused(m),
      reports(m),
      takesOver(m),
      takesOverThroughPool(m),
      startsAgent(m),
      prepares(m),
      restoreStarts(m),
    },
    hubRestarts,
  }


  val theListedMachineHasACopy = copies.get(listed)

  val anUnlistedCopyRetires = MACHINES.forall(m =>
    (copies.get(m) and m != listed) implies
      (handover.get(m).state == Claimed or handover.get(m).state == Importing))

  val noCopyOutlivesARetirement = MACHINES.forall(m =>
    (link.get(m) and not(leaving.get(m)) and not(retireDue.get(m)))
      implies not(copies.get(m) and m != listed and handover.get(m).state != Importing))

  val aReleaseDropsTheRestore = MACHINES.forall(m =>
    (handing.get(m) == Unconfirmed or handing.get(m) == ReleasedHere)
      implies not(restores.get(m) or queued.get(m) or starting.get(m)))

  val aStayKeepsTheRestore = MACHINES.forall(m =>
    (handing.get(m) == Stayed and copies.get(m) and not(started.get(m)))
      implies (restores.get(m) or queued.get(m) or starting.get(m)))

  // A machine the space came back to keeps the record of the takeover
  // until it reports the space.
  val aClaimIsListed = MACHINES.forall(m =>
    handover.get(m).state == Claimed implies handover.get(m).to != m)

  val aLostAnswerFindsThePackage = MACHINES.forall(m =>
    handover.get(m).state == Importing implies
      (package == m or package == handover.get(m).to))

  val aReleasedSpaceKeepsNoRestore = MACHINES.forall(m =>
    (restores.get(m) or queued.get(m) or starting.get(m)) implies
      (handover.get(m).dark
        or not(Set(Released, Continuing, Importing).contains(handover.get(m).state))))

  // A heavy space goes only to a machine that runs heavy agents: the hub
  // places it on none other, and none other bids for it in the pool.
  val aHeavySpaceGoesWhereHeavyAgentsRun = MACHINES.forall(m =>
    Set(Placed, Released, Continuing, Importing).contains(handover.get(m).state)
      implies (handover.get(m).to == NONE or RUNS_HEAVY.contains(handover.get(m).to)))

  val aLaunchStartsOnce = tookOver or MACHINES.filter(m => started.get(m)).size() <= 1

  val aLaunchIsNeverLost = launching implies or {
    MACHINES.exists(m => started.get(m)),
    MACHINES.exists(m => copies.get(m) and (queued.get(m) or aside.get(m))),
    packageLaunch and MACHINES.exists(m =>
      Set(Released, Continuing).contains(handover.get(m).state)),
  }

  val retiredWorkSurvives = MACHINES.forall(m =>
    newer.get(m) implies (copies.get(m) or keptHere.get(m) or handedOn.get(m)))

  val invariants = and {
    retiredWorkSurvives,
    theListedMachineHasACopy,
    anUnlistedCopyRetires,
    noCopyOutlivesARetirement,
    aReleaseDropsTheRestore,
    aStayKeepsTheRestore,
    aClaimIsListed,
    aLostAnswerFindsThePackage,
    aReleasedSpaceKeepsNoRestore,
    aHeavySpaceGoesWhereHeavyAgentsRun,
    aLaunchStartsOnce,
    aLaunchIsNeverLost,
  }


  run aSpaceBackOnItsMachineAfterALostRetirementAnswerStaysTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retiresHandingOn("laptop", true))
      .then(losesAnswer("laptop"))
      .then(linkDrops("desk"))
      .then(takesOver("laptop"))
      .then(stays("laptop"))
      .then(retiresHandingOn("laptop", true))
      .expect(listed == "laptop" and copies.get("laptop") and invariants)
      .then(reports("laptop"))
      .expect(handover.get("laptop") == NO_HANDOVER and invariants)

  run aRetirementBeforeTheTakeoverReportsIsHeardTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retiresHandingOn("laptop", true))
      .expect(not(copies.get("laptop")) and handover.get("laptop").state == Claimed)
      .then(hearsRetired("laptop"))
      .expect(handover.get("laptop") == NO_HANDOVER and invariants)

  run aTakeoverAfterTheOwnersReconnectIsRefusedTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(takesOver("desk"))
      .fail()

  run aTakeoverBeforeTheOwnersReconnectRetiresItsCopyTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and listed == "desk" and invariants)

  run aHandOverRetiresOnceItsMachineStaysTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .expect(listed == "desk" and copies.get("laptop") and not(restores.get("laptop")))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and invariants)

  run aStartingRestoreIsHandedOverTest =
    initWith(false)
      .then(restoreStarts("laptop"))
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .expect(listed == "desk" and restores.get("desk")
        and not(starting.get("laptop")) and invariants)

  run aRefusedReleaseKeepsTheRestoreTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .expect(handing.get("laptop") == Stayed and restores.get("laptop") and invariants)

  run anUnconfirmedReleaseTheHubKeptResumesTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", NONE))
      .then(leaves("laptop"))
      .then(arrives("laptop", false))
      .then(timesOut("laptop"))
      .expect(not(restores.get("laptop")))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(asks("laptop"))
      .expect(restores.get("laptop") and listed == "laptop" and invariants)

  run anUnconfirmedReleaseThatWentRetiresTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", false))
      .then(timesOut("laptop"))
      .then(continues("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .then(linkOpens("laptop"))
      .then(asks("laptop"))
      .then(retires("laptop"))
      .expect(not(restores.get("laptop")) and not(copies.get("laptop")) and invariants)

  run aQuestionLeavesAReleaseThatAwaitsItsAnswerTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(asks("laptop"))
      .fail()

  run aQuestionBeforeALateReleaseKeepsTheSpaceTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(timesOut("laptop"))
      .then(asks("laptop"))
      .then(arrives("laptop", false))
      .expect(handover.get("laptop") == NO_HANDOVER and restores.get("laptop") and invariants)

  run aLateReleaseLeavesALaterPlacementTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(timesOut("laptop"))
      .then(asks("laptop"))
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(arrives("laptop", false))
      .expect(handover.get("laptop").state == Placed and invariants)
      .then(packageFails("laptop"))
      .then(stays("laptop"))
      .expect(handover.get("laptop") == NO_HANDOVER and restores.get("laptop") and invariants)

  run aClaimImportsUntilItsCallAnswersTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .expect(handover.get("laptop").state == Importing and listed == "desk" and invariants)
      .then(continued("laptop", true))
      .expect(handover.get("laptop").state == Claimed)

  run aClaimWhoseAnswerWasLostIsAskedAgainTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", false))
      .expect(handover.get("laptop").state == Importing and invariants)
      .then(continued("laptop", true))
      .expect(handover.get("laptop").state == Claimed and invariants)

  run aReportEndsAnImportWhoseAnswerWasLostTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", false))
      .then(reports("desk"))
      .expect(handover.get("laptop").state == Claimed and package == NONE and invariants)
      .then(stays("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and invariants)

  run aCallWithoutAClaimLeavesTheSpaceTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(continued("laptop", false))
      .expect(handover.get("laptop") == NO_HANDOVER and listed == "laptop" and invariants)

  run anUnreleasedPlacementBlocksNoTakeoverTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkDrops("desk"))
      .then(takesOver("server"))
      .expect(listed == "server" and invariants)

  run aCopyRetiresOnceItsContinuingCallEndsTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(copies.get("laptop") and invariants)
      .then(continued("laptop", true))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and invariants)

  run aWaitingLaunchStartsWhereTheSpaceGoesTest =
    initWith(true)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .then(startsAgent("desk"))
      .expect(started.get("desk") and aside.get("laptop") and invariants)
      .then(stays("laptop"))
      .then(retires("laptop"))
      .expect(not(aside.get("laptop")) and invariants)

  run aLaunchWaitsForItsPreparationTest =
    initFrom(true, false)
      .then(startsAgent("laptop"))
      .fail()

  run aPreparingWorkspaceGoesWithItsLaunchAndPreparesThereTest =
    initFrom(true, false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .expect(queued.get("desk") and not(prepared.get("desk")) and invariants)
      .then(prepares("desk"))
      .then(startsAgent("desk"))
      .expect(started.get("desk") and invariants)

  run aTakeoverOfAPreparingWorkspacePreparesItAgainTest =
    initFrom(true, false)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .expect(queued.get("desk") and not(prepared.get("desk")) and invariants)
      .then(prepares("desk"))
      .then(startsAgent("desk"))
      .expect(started.get("desk") and invariants)

  run aHandOverHoldsTheLaunchTest =
    initWith(true)
      .then(begins("laptop"))
      .then(startsAgent("laptop"))
      .fail()

  run aRefusedReleaseQueuesTheLaunchAgainTest =
    initWith(true)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .expect(queued.get("laptop") and not(aside.get("laptop")) and invariants)

  run aTakeoverCarriesAWaitingLaunchTest =
    initWith(true)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(startsAgent("desk"))
      .expect(started.get("desk") and invariants)
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(queued.get("laptop")) and invariants)

  run aHubRestartResumesAHandOverTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(hubRestarts)
      .then(linkOpens("desk"))
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .expect(listed == "desk" and handover.get("laptop").state == Claimed and invariants)

  // A heavy space the hub keeps goes to no machine that runs no heavy
  // agents: the server never wins its task in the pool.
  run aKeptHeavySpaceSkipsAMachineWithoutHeavyAgentsTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", NONE))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .then(continues("laptop", "server"))
      .fail()

  // A space of a machine that stayed dark waits in the pool until a machine
  // wins it, which continues it, and the dark machine retires its copy
  // once its link opens.
  run aTakeoverThroughThePoolContinuesOnTheWinnerTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOverThroughPool("laptop"))
      .expect(listed == "laptop" and restores.get("laptop") and invariants)
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .expect(listed == "desk" and handover.get("laptop").state == Claimed)
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and listed == "desk" and invariants)

  // A winner without room leaves the space to the next.
  run aSpaceItsWinnerRefusesGoesToTheNextTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOverThroughPool("laptop"))
      .then(continues("laptop", "desk"))
      .then(refused("laptop"))
      .expect(handover.get("laptop").state == Released and listed == "laptop" and invariants)
      .then(continues("laptop", "desk"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .expect(listed == "desk" and invariants)

  // A dark machine that comes back before any machine won its space's task
  // keeps the space, and the task leaves the pool.
  run aDarkMachineBackFirstKeepsItsSpaceTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOverThroughPool("laptop"))
      .then(linkOpens("laptop"))
      .expect(listed == "laptop" and handover.get("laptop") == NO_HANDOVER and invariants)

  run aRetiredCopysNewerWorkGoesToTheSpacesMachineTest =
    initWith(false)
      .then(changes("laptop"))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(handedOn.get("laptop") and not(copies.get("laptop")) and invariants)

  run aRetiredCopysWorkThatDoesNotArriveStaysInItsRecordTest =
    initWith(false)
      .then(changes("laptop"))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retiresHandingOn("laptop", false))
      .expect(keptHere.get("laptop") and not(handedOn.get("laptop")) and invariants)
}
