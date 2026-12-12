// A space leaving its machine, handed over or taken over, as
// docs/design/hub.md (Taking over a space, Hand-over) describes it: the
// hand-over the hub records of each machine the space leaves, the one the
// machine that hands it over records, the links the hub records, and the
// copies of the space. Each action names the decision it models:
// `handovers/decide.rs` on the hub and `handing_over/decide.rs` on the
// machine, both in `crates/shoal-hub/src/packages`.

// The closed sets of a hand-over's states and the hub's decisions over them,
// which the composed machines spec imports.
module handoverSteps {
  // No machine: the hub keeps the space for want of one.
  pure val NONE = ""

  // Where a space that leaves a machine stands on the hub
  // (`HandoverState`), none before a hand-over or takeover and once it
  // ended.
  type HubState = NoHandover | Placed | Kept | Released | Continuing | Importing | Claimed

  // Where handing the space over stands on its machine (`HandingState`),
  // idle while none runs.
  type MachineState = Idle | Packaging | Placing | Unconfirmed | ReleasedHere | Stayed

  // The hand-over of the space from one machine, as the hub records it: its
  // state, the machine that continues it, and whether the hub took it over
  // while that machine stayed dark (`Departure::WentDark`).
  type Handover = { state: HubState, to: str, dark: bool }

  pure val NO_HANDOVER = { state: NoHandover, to: NONE, dark: false }

  // `Event::Back`: a machine that is back keeps each space the hub chose
  // no machine for, and the hand-over ends.
  pure def back(h: Handover): Handover =
    if (h.state == Placed or h.state == Kept or (h.state == Released and h.to == NONE))
      NO_HANDOVER
    else h

  // `decide_claim`'s refusal of `claimer`'s claim while the hub hands the
  // space, released, to another machine (`ClaimRefused::HandedTo`).
  pure def handedTo(h: Handover, claimer: str): bool =
    (h.state == Released or h.state == Continuing or h.state == Importing)
      and h.to != NONE and h.to != claimer

  // `decide_claim`, for a takeover: whether `claimer` takes over the space
  // whose hand-over from its machine stands as `h`, that machine
  // `connected` as its link is recorded. The claim of the machine the hub
  // asked to continue it is `imports`.
  pure def claimTakes(h: Handover, claimer: str, connected: bool): bool =
    if ((h.state == Released or h.state == Continuing or h.state == Importing)
      and h.to != NONE) false
    else not(connected)

  // `unchosen`: whether a space released without the hub's answer is still
  // its machine's own, which the hub chose no other machine for.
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

  // The machine the directory lists the space under.
  var listed: str
  // Which machines have a copy, and whose copy keeps its restores, so its
  // agents come back there.
  var copies: str -> bool
  var restores: str -> bool
  // Whether the queue of each machine admitted a restore of the space's
  // stopped agents, whose agent has yet to report a turn there. Its queue
  // entry and its saved agent are gone, so only the agent shows it.
  var starting: str -> bool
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
  // The machine whose package of the space the hub keeps, none while it
  // keeps none.
  var package: str
  // Each machine's word that it leaves the space, on its way to the hub,
  // as the placement it names, 0 for none, and whether the machine waits
  // for the hub's answer to it, under the claim on its release.
  var word: str -> int
  var releasing: str -> bool
  // The number of placements the hub made of each machine's hand-overs,
  // the latest of which a word must name (`Event::Released`'s `handover`).
  var placements: str -> int
  // The launch of the space's agent, which had yet to start: whether each
  // machine's queue waits to start it, whether a machine set it aside as
  // the space's failed launch as it left the space, where the agent
  // started, and whether the hub's package carries it.
  var queued: str -> bool
  var aside: str -> bool
  var started: str -> bool
  var packageLaunch: bool
  // Whether the space began with that launch rather than stopped agents.
  var launching: bool
  // Whether a machine took the space over from the hub's package, which
  // leaves the machine it took it from its copy until that retires.
  var tookOver: bool

  // The space has stopped agents to restore, or a launch whose agent has
  // yet to start.
  action init = {
    nondet withLaunch = Bool.oneOf()
    initWith(withLaunch)
  }

  action initWith(withLaunch: bool): bool = all {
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
    link' = MACHINES.mapBy(_ => true),
    leaving' = MACHINES.mapBy(_ => false),
    retireDue' = MACHINES.mapBy(_ => false),
    handover' = MACHINES.mapBy(_ => NO_HANDOVER),
    handing' = MACHINES.mapBy(_ => Idle),
    package' = NONE,
    word' = MACHINES.mapBy(_ => 0),
    releasing' = MACHINES.mapBy(_ => false),
    placements' = MACHINES.mapBy(_ => 0),
  }

  // ---- The machine that hands the space over (`handing_over/decide.rs`)

  // `Event::Begin`, as its user walks away: recorded before the final
  // package goes. A hand-over takes only a space with something to do,
  // whose agents come back, a starting restore's among them, which the
  // stop before it saves again. The hub hears the machine is leaving as
  // the package arrives.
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
    retireDue' = retireDue, handover' = handover,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // `Event::Delivered`: the package reached the hub, which places the
  // space on a connected machine or keeps it (`Event::Placed`).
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
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue,
    word' = word, releasing' = releasing,
    queued' = queued, aside' = aside, started' = started, starting' = starting,
  }

  // `Event::Stays` before any release went: the package did not reach the
  // hub or the hub had nowhere to send it. The restores stay.
  action packageFails(m: str): bool = all {
    handing.get(m) == Packaging or handing.get(m) == Placing,
    handing' = handing.set(m, Stayed),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, handover' = handover,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // `Event::Releasing`, recorded before the word goes, under a claim the
  // machine holds until it records the release's outcome: it keeps no
  // restore, and the word goes while its link is up.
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
    retireDue' = retireDue, handover' = handover, package' = package,
    started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The word reaches the hub, which takes the release only while it waits
  // for it (`Event::Released`), and only for the placement the word names.
  // The hub calls each of a link's calls in a task of its own, so a word
  // can arrive after the machine's later calls. A machine that still waits
  // hears the answer or not (`answered`). Once it hears, it records that the space went
  // (`Event::Confirmed`), or that it stays with its restores back
  // (`Event::Stays`), and its claim ends.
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
    retireDue' = retireDue, package' = package,
    started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The answer did not come in time, so the release stays unconfirmed and
  // its claim ends, while the word may still reach the hub.
  action timesOut(m: str): bool = all {
    releasing.get(m),
    releasing' = releasing.set(m, false),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, handover' = handover,
    handing' = handing, package' = package, word' = word, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // `Event::Back` on the machine, and the hub's stay (`hear_stay`): the
  // machine forgets each hand-over but an unconfirmed one, and the hub keeps
  // it what it chose no machine for, and has it retire what went.
  action stays(m: str): bool = all {
    link.get(m),
    handing' = handing.set(m, if (handing.get(m) == Unconfirmed) Unconfirmed else Idle),
    leaving' = leaving.set(m, false),
    handover' = handover.set(m, back(handover.get(m))),
    retireDue' = retireDue.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // `Event::Answered`: once its link opened, the machine asks the hub about
  // each unconfirmed release no claim waits on, and a space still its own
  // gets its restores back. The hub's answer ends the hand-over of each
  // space it chose no machine for (`keep_unchosen`), so a word that reaches
  // it later is refused.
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
    retireDue' = retireDue, package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // A machine that has the space's launch set aside queues it again, as
  // `shoal resume` does once the space stays.
  def bringBack(m: str): str -> bool =
    queued.set(m, queued.get(m) or aside.get(m))

  // The queue of a machine with a copy starts the launch's agent, unless a
  // hand-over of the space runs there, which holds the queue.
  action startsAgent(m: str): bool = all {
    copies.get(m),
    queued.get(m),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    queued' = queued.set(m, false),
    started' = started.set(m, true),
    starting' = starting,
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, retireDue' = retireDue, handover' = handover,
    handing' = handing, package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    aside' = aside, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The queue of a machine with a copy admits the restore of the space's
  // stopped agents, unless a hand-over of the space runs there, which
  // holds the queue. The agent registers and has yet to report a turn.
  action restoreStarts(m: str): bool = all {
    copies.get(m),
    restores.get(m),
    handing.get(m) == Idle or handing.get(m) == Stayed,
    restores' = restores.set(m, false),
    starting' = starting.set(m, true),
    listed' = listed, copies' = copies, link' = link,
    leaving' = leaving, retireDue' = retireDue, handover' = handover,
    handing' = handing, package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started,
    packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // ---- Links

  action linkDrops(m: str): bool = all {
    link.get(m),
    link' = link.set(m, false),
    listed' = listed, copies' = copies, restores' = restores, leaving' = leaving,
    retireDue' = retireDue, handover' = handover, handing' = handing,
    package' = package,
    word' = word.set(m, 0), releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The hub records the link as it opens, in one write with the decision
  // that the machine is back, before the link retires what was taken over.
  action linkOpens(m: str): bool = all {
    not(link.get(m)),
    link' = link.set(m, true),
    leaving' = leaving.set(m, false),
    handover' = handover.set(m, back(handover.get(m))),
    retireDue' = retireDue.set(m, true),
    listed' = listed, copies' = copies, restores' = restores, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The hub restarts: every link ends with its run, and what its store
  // recorded stays, from which it resumes.
  action hubRestarts: bool = all {
    link' = MACHINES.mapBy(_ => false),
    listed' = listed, copies' = copies, restores' = restores, leaving' = leaving,
    retireDue' = retireDue, handover' = handover, handing' = handing,
    package' = package,
    word' = MACHINES.mapBy(_ => 0), releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The retirement of a linked machine that is not leaving, reading the
  // takeovers recorded before it: its copy of a space claimed elsewhere
  // goes (`Event::Retired`), and with the space its own record of handing
  // it over.
  action retires(m: str): bool = all {
    link.get(m),
    retireDue.get(m),
    not(leaving.get(m)),
    val taken = handover.get(m).state == Claimed
    all {
      copies' = if (taken) copies.set(m, false) else copies,
      restores' = if (taken) restores.set(m, false) else restores,
      starting' = if (taken) starting.set(m, false) else starting,
      queued' = if (taken) queued.set(m, false) else queued,
      aside' = if (taken) aside.set(m, false) else aside,
      handover' = if (taken) handover.set(m, NO_HANDOVER) else handover,
      handing' = if (taken) handing.set(m, Idle) else handing,
    },
    retireDue' = retireDue.set(m, false),
    listed' = listed, link' = link, leaving' = leaving,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    started' = started, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // ---- The hub continuing a released space, which a restart resumes

  // `Event::Continue`: the machine the hub placed it on, or for a space it
  // kept, the connected one that wins its task in the pool, whose grant
  // records this (`continue_won`). Only a machine that runs heavy agents
  // bids for it.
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
    leaving' = leaving, retireDue' = retireDue, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // The chosen machine claims the space, which the hub allows though the
  // machine it leaves is connected (`decide_claim`), in the write that
  // records it importing, and imports it.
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
      listed' = h.to,
    },
    link' = link, leaving' = leaving, retireDue' = retireDue, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }



  // Once a hand-over from `from` is claimed, the task that carried it on
  // has `from` retire its copy at once, unless it is still leaving or its
  // link is down, which retire it once it stays or its link opens.
  def retiresOnceClaimed(from: str): str -> bool =
    if (link.get(from) and not(leaving.get(from))) retireDue.set(from, true) else retireDue

  // `Event::Continued`: the call that asked the chosen machine ended, its
  // answer `answered` or lost. An answer, which comes once the import its
  // claim began ended, moves the space there. A claim whose answer was
  // lost stays importing, for the hub to ask again. Without a claim, the
  // space stays where it is.
  action continued(from: str, answered: bool): bool = all {
    val h = handover.get(from)
    val went = h.state == Importing and answered
    all {
      h.state == Continuing or h.state == Importing,
      // A machine answers only once it claimed and imported the space.
      answered implies h.state == Importing,
      handover' = if (went) handover.set(from, { ...h, state: Claimed })
        else if (h.state == Importing) handover
        else handover.set(from, NO_HANDOVER),
      retireDue' = if (went) retiresOnceClaimed(from) else retireDue,
    },
    copies' = copies, restores' = restores, listed' = listed, link' = link,
    leaving' = leaving, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }


  // `record_arrivals`: the machine the directory lists the space under
  // reports it as its own. In the same write the hub drops the package
  // another machine sent (`kept::listed`), and the import of a hand-over
  // to it ends there (`Event::Arrived`), as its answer would end it.
  action reports(m: str): bool = all {
    listed == m,
    copies.get(m),
    link.get(m),
    package' = if (package == m) package else NONE,
    val importing = MACHINES.filter(f =>
      handover.get(f).state == Importing and handover.get(f).to == m)
    all {
      handover' = MACHINES.mapBy(f =>
        if (importing.contains(f)) { ...handover.get(f), state: Claimed, to: m } else handover.get(f)),
      retireDue' = MACHINES.mapBy(f =>
        retireDue.get(f) or (importing.contains(f) and link.get(f) and not(leaving.get(f)))),
    },
    listed' = listed, copies' = copies, restores' = restores, link' = link,
    leaving' = leaving, handing' = handing,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch, launching' = launching, tookOver' = tookOver,
  }

  // ---- Takeovers

  // `dest` takes the space over from the hub's package, as `shoal restore`
  // or a takeover after going dark: the write that records it reads the
  // owner's recorded link (`decide_claim`), and refuses it while any
  // hand-over of the space hands it to another machine.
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
      // The package carries the launch waiting there, queued or set aside.
      queued' = queued.set(dest, queued.get(owner) or aside.get(owner)),
    },
    link' = link, leaving' = leaving, retireDue' = retireDue, handing' = handing,
    package' = package,
    word' = word, releasing' = releasing, placements' = placements,
    aside' = aside, started' = started, starting' = starting, packageLaunch' = packageLaunch,
    launching' = launching, tookOver' = true,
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
    leaving' = leaving, retireDue' = retireDue, handing' = handing,
    word' = word, releasing' = releasing, placements' = placements,
    queued' = queued, aside' = aside, started' = started, starting' = starting,
    launching' = launching, tookOver' = true,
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
      retires(m),
      continues(m, dest),
      imports(m),
      continued(m, answered),
      reports(m),
      takesOver(m),
      takesOverThroughPool(m),
      startsAgent(m),
      restoreStarts(m),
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
    (copies.get(m) and m != listed) implies
      (handover.get(m).state == Claimed or handover.get(m).state == Importing))

  // #3842: once a linked machine that is not leaving retired what was
  // taken over, no copy of it runs on two machines, so a takeover never
  // races the owner's reconnect. A copy whose hand-over still continues
  // retires once the call that continued it ends.
  val noCopyOutlivesARetirement = MACHINES.forall(m =>
    (link.get(m) and not(leaving.get(m)) and not(retireDue.get(m)))
      implies not(copies.get(m) and m != listed and handover.get(m).state != Importing))

  // A space its machine left, or may have left, keeps no restore or
  // queued launch there.
  val aReleaseDropsTheRestore = MACHINES.forall(m =>
    (handing.get(m) == Unconfirmed or handing.get(m) == ReleasedHere)
      implies not(restores.get(m) or queued.get(m) or starting.get(m)))

  // #3445: a refused or unsent release keeps the space's restore, or its
  // launch queued.
  val aStayKeepsTheRestore = MACHINES.forall(m =>
    (handing.get(m) == Stayed and copies.get(m) and not(started.get(m)))
      implies (restores.get(m) or queued.get(m) or starting.get(m)))

  // The hub hands a space it continues to a machine other than the one it
  // leaves, and a claimed one is listed there.
  val aClaimIsListed = MACHINES.forall(m =>
    handover.get(m).state == Claimed implies (handover.get(m).to != m and m != listed))

  // A machine that claimed the space without answering can always be asked
  // again: the hub drops the package only in the write that ends the
  // import, so a space that machine has no longer imports from it again.
  // The importing machine may send a package of its own meanwhile, which
  // replaces the one it imported.
  val aLostAnswerFindsThePackage = MACHINES.forall(m =>
    handover.get(m).state == Importing implies
      (package == m or package == handover.get(m).to))

  // A machine whose release the hub carries on keeps no restore of the
  // space, so its agents do not come back beside the copy the hub
  // continues elsewhere. A dark machine the hub took the space over from
  // keeps its own, as after any takeover.
  val aReleasedSpaceKeepsNoRestore = MACHINES.forall(m =>
    (restores.get(m) or queued.get(m) or starting.get(m)) implies
      (handover.get(m).dark
        or not(Set(Released, Continuing, Importing).contains(handover.get(m).state))))

  // A heavy space goes only to a machine that runs heavy agents: the hub
  // places it on none other, and none other bids for it in the pool.
  val aHeavySpaceGoesWhereHeavyAgentsRun = MACHINES.forall(m =>
    Set(Placed, Released, Continuing, Importing).contains(handover.get(m).state)
      implies (handover.get(m).to == NONE or RUNS_HEAVY.contains(handover.get(m).to)))

  // The launch's agent starts on at most one machine.
  // A takeover leaves the machine it took the space from its copy, which
  // may start the launch, as it may restore its agents, until it retires.
  val aLaunchStartsOnce = tookOver or MACHINES.filter(m => started.get(m)).size() <= 1

  // The launch is never lost: until its agent starts, a machine with a
  // copy queues it or holds it aside, or the hub's package carries it while
  // the hub continues the hand-over.
  val aLaunchIsNeverLost = launching implies or {
    MACHINES.exists(m => started.get(m)),
    MACHINES.exists(m => copies.get(m) and (queued.get(m) or aside.get(m))),
    packageLaunch and MACHINES.exists(m =>
      Set(Released, Continuing).contains(handover.get(m).state)),
  }

  val invariants = and {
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

  // ---- Scenarios

  // #3842: an owner whose link opened before the takeover's write keeps
  // the space, since the write reads the recorded link.
  run aTakeoverAfterTheOwnersReconnectIsRefusedTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(takesOver("desk"))
      .fail()

  // #3842: a takeover recorded before the owner's link opened is what the
  // link's retirement reads, so the owner's copy goes.
  run aTakeoverBeforeTheOwnersReconnectRetiresItsCopyTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(copies.get("laptop")) and listed == "desk" and invariants)

  // A hand-over continues on the machine the hub placed it on, and the
  // machine it left retires its copy once its user is back, not while it
  // is leaving: #3445's cancelled shutdown leaves no copy on both.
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

  // A restore the queue admitted before a hand-over held it, whose agent
  // has yet to report a turn, goes with the hand-over, and the machine
  // that continues the space restores it there.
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

  // #3445: a release the hub refused, since the machine came back first,
  // keeps the space and its restore.
  run aRefusedReleaseKeepsTheRestoreTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .expect(handing.get("laptop") == Stayed and restores.get("laptop") and invariants)

  // #4220: a release whose answer never came, which the hub kept for want
  // of a machine, gets its restore back once the link opens again.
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

  // #4220: an unconfirmed release that went elsewhere keeps no restore,
  // and the copy retires.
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

  // A question about unconfirmed releases, as an opening link asks it,
  // leaves out a release whose answer the machine still waits for.
  run aQuestionLeavesAReleaseThatAwaitsItsAnswerTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(asks("laptop"))
      .fail()

  // The hub's answer that a space stays ends its hand-over, so a word that
  // reaches the hub after the machine stopped waiting for it is refused,
  // and the space stays with its restores.
  run aQuestionBeforeALateReleaseKeepsTheSpaceTest =
    initWith(false)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(timesOut("laptop"))
      .then(asks("laptop"))
      .then(arrives("laptop", false))
      .expect(handover.get("laptop") == NO_HANDOVER and restores.get("laptop") and invariants)

  // A release whose answer timed out arrives once the laptop asked, and
  // handed the space over again: the hub refuses it for the new placement,
  // so the space stays once that hand-over fails.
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

  // The chosen machine's claim records its import, which only its answer
  // ends, so the chats in the workspace's worktree wait for that answer.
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

  // A claim whose answer was lost stays importing, and the hub asks that
  // machine again, which answers once the space is there. A call without a
  // claim leaves the space where it is.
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

  // The chosen machine's report of the space ends its import, which drops
  // the hub's package, so an answer lost after the space was removed there
  // needs no package to import again: the machine it left retires its copy.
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

  // A machine that died after its placement and before its release keeps
  // no other machine from taking the space over from the hub's package.
  run anUnreleasedPlacementBlocksNoTakeoverTest =
    initWith(false)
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

  // A launch whose agent has yet to start goes with its space's package,
  // and its agent starts on the machine that continues the space, while
  // the machine it left keeps it aside until it retires its copy.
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

  // The hand-over holds the queue of the machine it runs on, so the launch
  // does not start there while its package goes.
  run aHandOverHoldsTheLaunchTest =
    initWith(true)
      .then(begins("laptop"))
      .then(startsAgent("laptop"))
      .fail()

  // A release the hub refused queues the launch set aside again.
  run aRefusedReleaseQueuesTheLaunchAgainTest =
    initWith(true)
      .then(begins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(leaves("laptop"))
      .then(arrives("laptop", true))
      .expect(queued.get("laptop") and not(aside.get("laptop")) and invariants)

  // A takeover from the hub's package carries the launch waiting on the
  // dark machine, whose agent then starts where the space went.
  run aTakeoverCarriesAWaitingLaunchTest =
    initWith(true)
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(startsAgent("desk"))
      .expect(started.get("desk") and invariants)
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(queued.get("laptop")) and invariants)

  // A restart of the hub resumes a released space from its record.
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

  // A dark machine that comes back before any machine won its space's task
  // keeps the space, and the task leaves the pool.
  run aDarkMachineBackFirstKeepsItsSpaceTest =
    initWith(false)
      .then(linkDrops("laptop"))
      .then(takesOverThroughPool("laptop"))
      .then(linkOpens("laptop"))
      .expect(listed == "laptop" and handover.get("laptop") == NO_HANDOVER and invariants)
}
