module machines {
  import moveSteps.* from "../../shoal-spaces/specs/moves"
  import packageSteps as P from "../../shoal-hub/specs/packages"
  import handoverSteps as H from "../../shoal-hub/specs/handovers"
  import membershipSteps as M from "../../shoal-hub/specs/membership"

  pure val MACHINES = Set("laptop", "desk")
  pure val NONE = H::NONE

  pure def other(m: str): str = if (m == "laptop") "desk" else "laptop"

  pure val MOVE_NUMBERS = 1.to(3)

  type Upload = { from: str, handedOver: bool }

  type Machine = {
    here: Here,
    runs: bool,
    restores: bool,
    link: bool,
    atRisk: bool,
    move: MovePhase,
    moveNumber: int,
    moveClaimed: bool,
    moveOwner: int,
    sent: bool,
    streaming: bool,
    stopped: bool,
    importing: Import,
    claimFor: int,
    importsRecord: bool,
    sending: bool,
    handing: H::MachineState,
    leaving: bool,
    placedAs: int,
    word: bool,
    wordFor: int,
    releasing: bool,
    retireDue: bool,
    retiresAfterMove: bool,
  }

  // Models `PlannedRestart`.
  type Restart = NoRestart | Announced | InWindow(bool) | WindowOver

  pure def inWindow(r: Restart): bool = match r { | InWindow(_) => true | _ => false }

  pure def atRiskInWindow(r: Restart): bool = match r { | InWindow(atRisk) => atRisk | _ => false }

  // Models `ProvenRefusals`.
  type Refusals = NotRefused | Refusing(bool)

  pure def refusingAtRisk(r: Refusals): bool = match r { | Refusing(atRisk) => atRisk | _ => false }

  pure def refusing(r: Refusals): bool = match r { | Refusing(_) => true | _ => false }

  type Hub = {
    listed: str,
    ticket: (str, int) -> Ticket,
    handover: str -> H::Handover,
    placements: str -> int,
    keptBy: str,
    keptState: P::KeptState,
    uploads: Set[Upload],
    dark: Set[str],
    restart: str -> Restart,
    refusals: str -> Refusals,
    listened: Set[str],
  }

  var mc: str -> Machine
  var hub: Hub
  var ended: bool

  pure val NO_COPY: Machine = {
    here: Gone, runs: false, restores: false, link: true, atRisk: false,
    move: NoMove, moveNumber: 0, moveClaimed: false, moveOwner: 0, sent: false,
    streaming: false, stopped: false, importing: NoImport, claimFor: 0, importsRecord: false,
    sending: false,
    handing: H::Idle, leaving: false, placedAs: 0, word: false, wordFor: 0, releasing: false,
    retireDue: false, retiresAfterMove: false,
  }

  action init = all {
    mc' = MACHINES.mapBy(m => if (m == "laptop") { ...NO_COPY, here: Live, runs: true } else NO_COPY),
    hub' = {
      listed: "laptop",
      ticket: tuples(MACHINES, 0.to(3)).mapBy(_ => Unsettled),
      handover: MACHINES.mapBy(_ => H::NO_HANDOVER),
      placements: MACHINES.mapBy(_ => 0),
      keptBy: NONE,
      keptState: P::Kept,
      uploads: Set(),
      dark: Set(),
      restart: MACHINES.mapBy(_ => NoRestart),
      refusals: MACHINES.mapBy(_ => NotRefused),
      listened: Set(),
    },
    ended' = false,
  }

  def at(m: str): Machine = mc.get(m)

  def ownTicket(s: str): Ticket = hub.ticket.get((s, at(s).moveNumber))

  action becomes(machines: str -> Machine, h: Hub): bool = all {
    mc' = machines,
    hub' = h,
    ended' = ended,
  }

  action machineBecomes(m: str, x: Machine): bool = becomes(mc.set(m, x), hub)

  pure def serving(x: Machine): bool = x.link and not(x.retireDue)

  pure def handsNothing(x: Machine): bool =
    not(x.leaving) and (x.handing == H::Idle or x.handing == H::Stayed)

  // Models `kept::listed`.
  def keptOnceListed(owner: str): str =
    if (P::keepsListed(hub.keptBy, owner)) hub.keptBy else NONE


  // Models `abandon_move`, `stopped_since`.
  pure def staysHere(x: Machine): Machine = { ...x,
    move: NoMove, moveClaimed: false, stopped: false,
    restores: x.restores or x.stopped,
  }

  // Models `record_import`, `ensure_not_here`.
  pure def receives(x: Machine): bool =
    x.here != Live and x.importing == NoImport and not(x.moveClaimed)

  // Models `abandon_move`, `move_kept`.
  def keptHere(s: str, x: Machine): Machine = { ...staysHere(x),
    restores: x.restores or (x.stopped and not(x.retiresAfterMove)),
    retiresAfterMove: false,
    retireDue: x.retireDue or (x.link and hub.handover.get(s).state == H::Claimed),
  }

  pure def replaced(x: Machine): Machine =
    { ...x, move: NoMove, sent: false, streaming: false, stopped: false }

  // Models `records::insert`, `records::wait`.
  action moveStarts(s: str, a: int, waits: bool): bool = all {
    val x = at(s)
    all {
      x.move == NoMove,
      x.here != Gone,
      x.importing == NoImport,
      handsNothing(x),
      MOVE_NUMBERS.contains(x.moveNumber + 1),
      machineBecomes(s, { ...x,
        move: if (x.here == Record) Delivering else if (waits) WaitingForTurn else Packing,
        moveNumber: x.moveNumber + 1,
        moveClaimed: not(waits),
        moveOwner: a,
        sent: false,
        streaming: false,
        stopped: false,
      }),
    }
  }

  // Models `abandon_move`.
  action attemptFails(s: str, a: int): bool = all {
    val x = at(s)
    all {
      x.move != NoMove,
      x.moveOwner == a,
      not(mayHaveLeft(x.move)),
      machineBecomes(s, keptHere(s, x)),
    }
  }

  action turnEnds(s: str): bool = all {
    at(s).move == WaitingForTurn,
    machineBecomes(s, { ...at(s), move: Packing, moveClaimed: true }),
  }

  // Models `export_moving_space`.
  action packs(s: str): bool = all {
    val x = at(s)
    all {
      x.move == Packing,
      x.moveClaimed,
      x.here == Live,
      machineBecomes(s, { ...x, runs: false, restores: false,
        stopped: x.stopped or x.runs or x.restores,
        move: afterEvent(x.move, PackageWritten) }),
    }
  }

  // Models `deliver_package`.
  action delivers(s: str): bool = all {
    val x = at(s)
    all {
      x.move == Delivering,
      x.moveClaimed,
      not(x.sent),
      serving(x),
      serving(at(other(s))),
      machineBecomes(s, { ...x, sent: true, streaming: true }),
    }
  }

  action destinationRecords(d: str): bool = all {
    val x = at(d)
    val s = other(d)
    all {
      at(s).streaming,
      receives(x),
      becomes(mc.set(s, { ...at(s), streaming: false })
          .set(d, { ...replaced(x), here: Record, importing: Claiming, claimFor: at(s).moveNumber,
            importsRecord: at(s).here == Record }),
        hub),
    }
  }

  // Models `claims::handed_elsewhere`.
  def handedElsewhere(d: str): bool =
    MACHINES.exists(f => H::handedTo(hub.handover.get(f), d))

  // Models `ensure_not_handed_elsewhere`, `record_import`, `claim_moved`.
  action destinationClaims(d: str, answered: bool): bool = all {
    val x = at(d)
    val key = (other(d), x.claimFor)
    val t = hub.ticket.get(key)
    all {
      x.importing == Claiming,
      serving(x),
      if (not(claimStands(t)) or handedElsewhere(d))
        if (answered) machineBecomes(d, { ...x, here: Gone, importing: NoImport, importsRecord: false })
        else machineBecomes(d, x)
      else becomes(
        mc.set(d, { ...x, importing: if (answered) Stood else Claiming }),
        { ...hub, ticket: hub.ticket.set(key, Claimed),
          listed: if (x.importsRecord) hub.listed else d }),
    }
  }

  // Models `import_space`, `import_removed`.
  action destinationOpens(d: str): bool = all {
    val x = at(d)
    all {
      x.here == Record,
      x.importing == Stood,
      machineBecomes(d, { ...x,
        here: if (x.importsRecord) Record else Live,
        runs: not(x.importsRecord),
        importing: NoImport,
        importsRecord: false,
      }),
    }
  }

  // Models `ImportedMove::Arrived`, `Recorded`.
  action hearsArrived(s: str): bool = all {
    val x = at(s)
    val d = at(other(s))
    all {
      x.move == Delivering,
      x.moveClaimed,
      serving(x),
      (d.importing == Stood and d.claimFor == x.moveNumber)
        or (d.here != Gone and ownTicket(s) == Claimed),
      machineBecomes(s, { ...x, move: afterEvent(x.move, DestinationHas) }),
    }
  }

  action hearsRefused(s: str): bool = all {
    val x = at(s)
    val d = at(other(s))
    all {
      x.move == Delivering,
      x.moveClaimed,
      x.sent,
      serving(x),
      not(d.importing != NoImport and d.claimFor == x.moveNumber),
      ownTicket(s) != Claimed,
      machineBecomes(s, { ...keptHere(s, x), sent: false, streaming: false }),
    }
  }

  // Models `records::settling`.
  action hearsNothing(s: str): bool = all {
    val x = at(s)
    all {
      x.move == Delivering,
      x.moveClaimed,
      machineBecomes(s, { ...x, move: afterEvent(x.move, ArrivalUnknown) }),
    }
  }

  // Models `settle_move`, `settle_record_moves`, `tickets::settle`,
  // `records::holder`.
  action settles(s: str): bool = all {
    val x = at(s)
    val key = (s, x.moveNumber)
    val settled = settleTicket(hub.ticket.get(key), hub.listed == other(s) and not(listedMovedAway))
    all {
      x.move == Settling,
      x.moveClaimed or x.here == Record,
      serving(x),
      becomes(
        mc.set(s, if (settled._1) { ...x, move: Delivered } else keptHere(s, x)),
        { ...hub, ticket: hub.ticket.set(key, settled._2) }),
    }
  }

  // Models `end_moved_space`.
  action sourceEnds(s: str): bool = all {
    val x = at(s)
    all {
      x.move == Delivered,
      x.moveClaimed or x.here == Record,
      becomes(mc.set(s, { ...x, move: NoMove, moveClaimed: false, here: Gone,
          runs: false, restores: false, retiresAfterMove: false }),
        if (hub.listed == s) { ...hub, listed: NONE, keptBy: keptOnceListed(NONE) } else hub),
    }
  }

  // Models `records::record`.
  action sourceReportsLate(s: str): bool = all {
    val x = at(s)
    all {
      x.move == Delivered,
      x.here == Live,
      serving(x),
      hub.listed == NONE,
      becomes(mc, { ...hub, listed: s }),
    }
  }

  // Models `Presence::moved_away`.
  def listedMovedAway: bool =
    MACHINES.exists(f => f == hub.listed and at(f).move == Delivered)

  action moveWorkerEnds(s: str): bool = all {
    at(s).moveClaimed,
    machineBecomes(s, { ...at(s), moveClaimed: false }),
  }

  // Models `finish_interrupted_moves`, `finish_from`.
  action sweeps(s: str): bool = all {
    val x = at(s)
    all {
      not(x.moveClaimed),
      holdsAgents(x.move),
      machineBecomes(s, { ...x,
        moveClaimed: true,
        move: afterEvent(x.move, ArrivalUnknown),
      }),
    }
  }


  action removes(m: str): bool = all {
    val x = at(m)
    all {
      x.here == Live,
      x.move == NoMove,
      handsNothing(x),
      hub.listed != m or serving(x),
      becomes(mc.set(m, { ...x, here: Record, runs: false, restores: false }),
        if (hub.listed == m) { ...hub, listed: NONE, keptBy: keptOnceListed(NONE) } else hub),
    }
  }

  // Models `settle_record_moves`, `local_space_owner`, `restore_claims::claim`.
  def mayRestore(m: str): bool = and {
    at(m).here == Record,
    at(m).move == NoMove,
    at(m).importing == NoImport,
    serving(at(m)),
    or {
      hub.listed == NONE,
      hub.listed == m,
      listedMovedAway and claimants.forall(d => d == m),
    },
    not(handedElsewhere(m)),
  }

  action restores(m: str): bool = all {
    mayRestore(m),
    becomes(mc.set(m, { ...at(m), here: Live, restores: true }), { ...hub, listed: m }),
  }

  def holds(m: str): bool = and {
    at(m).here != Gone,
    not(at(m).importing == Claiming
      and not(claimStands(hub.ticket.get((other(m), at(m).claimFor))))),
    not(at(m).move != NoMove and ownTicket(m) == Claimed),
  }

  action expires(m: str): bool = all {
    val x = at(m)
    val listedNowhere = hub.listed == NONE or listedMovedAway
    val keepsNone = hub.keptBy == NONE or (listedMovedAway and hub.keptBy == hub.listed)
    val last = listedNowhere and keepsNone and not(holds(other(m)))
    all {
      x.here == Record,
      x.move == NoMove,
      x.importing == NoImport,
      hub.listed != m,
      mc' = mc.set(m, { ...x, here: Gone }),
      hub' = hub,
      ended' = (ended or last),
    }
  }


  action uploadBegins(m: str): bool = all {
    val x = at(m)
    all {
      x.here == Live,
      serving(x),
      not(x.sending),
      becomes(mc.set(m, { ...x, sending: true }),
        { ...hub, uploads: hub.uploads.union(Set({
          from: m, handedOver: x.handing == H::Packaging,
        })) }),
    }
  }

  action uploadArrives(u: Upload): bool = all {
    val accepted = hub.listed == u.from
    all {
      hub.uploads.contains(u),
      not(u.handedOver and accepted),
      becomes(mc.set(u.from, { ...at(u.from), sending: false }), { ...hub,
        uploads: hub.uploads.exclude(Set(u)),
        keptBy: if (accepted) u.from else hub.keptBy,
        keptState: if (accepted) P::arrivedState(hub.keptBy, hub.keptState, u.from, false)
          else hub.keptState,
      }),
    }
  }

  // Models `Change::NotAtRisk`.
  action outOfRisk(m: str): bool = all {
    hub.keptBy == m,
    hub.keptState == P::Kept,
    becomes(mc, { ...hub, keptBy: NONE }),
  }

  action reportsRisk(m: str, atRisk: bool): bool = all {
    at(m).link,
    machineBecomes(m, { ...at(m), atRisk: atRisk }),
  }


  // Models `Event::Begin`.
  action begins(m: str): bool = all {
    val x = at(m)
    all {
      hub.listed == m,
      x.here == Live,
      x.runs or x.restores,
      serving(x),
      x.move == NoMove,
      x.handing == H::Idle or x.handing == H::Stayed,
      machineBecomes(m, { ...x, handing: H::Packaging, leaving: true, runs: false,
        restores: true }),
    }
  }

  // Models `Event::Delivered`, `Event::Placed`.
  action delivered(m: str, dest: str): bool = all {
    val x = at(m)
    val u = { from: m, handedOver: true }
    val placement = hub.placements.get(m) + 1
    all {
      hub.uploads.contains(u),
      hub.listed == m,
      x.handing == H::Packaging,
      serving(x),
      dest == NONE or (dest == other(m) and at(dest).link),
      hub.handover.get(m).state != H::Claimed,
      becomes(mc.set(m, { ...x, sending: false, handing: H::Placing, placedAs: placement }), { ...hub,
        uploads: hub.uploads.exclude(Set(u)),
        placements: hub.placements.set(m, placement),
        keptBy: m,
        keptState: P::arrivedState(hub.keptBy, hub.keptState, m, true),
        handover: hub.handover.set(m,
          { state: if (dest == NONE) H::Kept else H::Placed, to: dest, dark: false }),
      }),
    }
  }

  // Models `Event::Stays`.
  action packageFails(m: str): bool = all {
    val x = at(m)
    all {
      x.handing == H::Packaging or x.handing == H::Placing,
      machineBecomes(m, { ...x, handing: H::Stayed }),
    }
  }

  // Models `Event::Releasing`.
  action leaves(m: str): bool = all {
    val x = at(m)
    all {
      x.handing == H::Placing,
      machineBecomes(m, { ...x, handing: H::Unconfirmed, restores: false,
        releasing: true, word: x.link, wordFor: x.placedAs }),
    }
  }

  // Models `Event::Released`.
  action wordArrives(m: str, answered: bool): bool = all {
    val x = at(m)
    val h = hub.handover.get(m)
    val taken = (h.state == H::Placed or h.state == H::Kept)
      and x.wordFor == hub.placements.get(m)
    val heard = answered and x.releasing
    all {
      x.word,
      serving(x),
      becomes(
        mc.set(m, { ...x,
          word: false,
          handing: if (heard) (if (taken) H::ReleasedHere else H::Stayed) else x.handing,
          restores: x.restores or (heard and not(taken)),
          releasing: x.releasing and not(heard),
        }),
        if (taken) { ...hub, handover: hub.handover.set(m, { state: H::Released, to: h.to, dark: false }) }
        else hub),
    }
  }

  action timesOut(m: str): bool = all {
    at(m).releasing,
    machineBecomes(m, { ...at(m), releasing: false }),
  }

  // Models `Event::Back`, `hear_stay`.
  action stays(m: str): bool = all {
    val x = at(m)
    all {
      x.link,
      x.leaving or x.handing != H::Idle,
      becomes(mc.set(m, { ...x,
        handing: if (x.handing == H::Unconfirmed) H::Unconfirmed else H::Idle,
        leaving: false,
        retireDue: true,
      }), { ...hub, handover: hub.handover.set(m, H::back(hub.handover.get(m))) }),
    }
  }

  // Models `Event::Answered`.
  action asks(m: str): bool = all {
    val x = at(m)
    val h = hub.handover.get(m)
    all {
      serving(x),
      x.handing == H::Unconfirmed,
      not(x.releasing),
      becomes(mc.set(m, { ...x,
        handing: H::Idle,
        restores: x.restores or H::unchosen(h, hub.listed == m),
      }), { ...hub, handover: hub.handover.set(m, H::back(h)) }),
    }
  }

  // Models `Event::Continue`.
  action continues(from: str): bool = all {
    val h = hub.handover.get(from)
    val dest = other(from)
    all {
      h.state == H::Released,
      if (h.to == NONE) at(dest).link else h.to == dest,
      becomes(mc, { ...hub,
        handover: hub.handover.set(from, { state: H::Continuing, to: dest, dark: false }) }),
    }
  }

  // Models `record_takeover`, `owners_package`.
  def ownersPackage(owner: str): bool = and {
    owner != NONE,
    hub.listed == owner,
    not(listedMovedAway),
    hub.keptBy == owner,
  }

  action imports(from: str): bool = all {
    val h = hub.handover.get(from)
    val x = at(h.to)
    all {
      h.state == H::Continuing,
      ownersPackage(from),
      serving(x),
      receives(x),
      not(handedElsewhere(h.to)),
      becomes(mc.set(h.to, { ...replaced(x), here: Live, restores: true }), { ...hub,
        listed: h.to,
        handover: hub.handover.set(from, { state: H::Importing, to: h.to, dark: false }),
      }),
    }
  }

  // Models `Event::Continued`.
  action continued(from: str, answered: bool): bool = all {
    val h = hub.handover.get(from)
    val went = h.state == H::Importing and answered
    val x = at(from)
    all {
      h.state == H::Continuing or h.state == H::Importing,
      answered implies h.state == H::Importing,
      becomes(
        if (went and x.link and not(x.leaving)) mc.set(from, { ...x, retireDue: true }) else mc,
        { ...hub, handover:
          if (went) hub.handover.set(from, { state: H::Claimed, to: h.to, dark: false })
          else if (h.state == H::Importing) hub.handover
          else hub.handover.set(from, H::NO_HANDOVER) }),
    }
  }

  // Models `record_arrivals`, `kept::listed`.
  action reports(m: str): bool = all {
    val x = at(m)
    val f = other(m)
    val importing = hub.handover.get(f).state == H::Importing and hub.handover.get(f).to == m
    all {
      hub.listed == m,
      x.here == Live,
      serving(x),
      becomes(
        if (importing and at(f).link and not(at(f).leaving))
          mc.set(f, { ...at(f), retireDue: true }) else mc,
        { ...hub,
          keptBy: keptOnceListed(m),
          handover: if (importing) hub.handover.set(f, { state: H::Claimed, to: m, dark: false })
            else hub.handover,
        }),
    }
  }


  // Models `decide_claim`, `owners_package`.
  action takesOver(d: str): bool = all {
    val owner = hub.listed
    val x = at(d)
    all {
      ownersPackage(owner),
      d != owner,
      receives(x),
      serving(x),
      hub.uploads.forall(u => u.from != owner),
      H::claimTakes(hub.handover.get(owner), d, at(owner).link),
      not(handedElsewhere(d)),
      becomes(mc.set(d, { ...replaced(x), here: Live, restores: true }), { ...hub,
        listed: d,
        handover: hub.handover.set(owner, { state: H::Claimed, to: d, dark: false }),
      }),
    }
  }

  // Models `retire_space`, `Event::Retired`, `Change::Retired`,
  // `Retirement::AfterMove`.
  action retires(m: str): bool = all {
    val x = at(m)
    val taken = hub.handover.get(m).state == H::Claimed
    val ends = taken and (x.here != Live or not(holdsAgents(x.move)))
    val moving = taken and not(ends)
    all {
      x.link,
      x.retireDue,
      not(x.leaving),
      becomes(
        mc.set(m, if (ends) { ...x,
            here: if (x.here == Gone) Gone else Record,
            move: if (x.move == WaitingForTurn) NoMove else x.move,
            runs: false, restores: false, handing: H::Idle, retireDue: false,
          }
          else if (moving) { ...x,
            runs: false, restores: false, stopped: x.stopped or x.runs or x.restores,
            retireDue: false, retiresAfterMove: true,
          }
          else { ...x, retireDue: false }),
        if (ends) { ...hub,
          handover: hub.handover.set(m, H::NO_HANDOVER),
          keptBy: if (P::keepsRetired(hub.keptBy, m)) hub.keptBy else NONE,
        } else hub),
    }
  }

  // Models `take_over_dark_machines`.
  action hubTakesOver(d: str): bool = all {
    hub.dark.contains(hub.listed),
    takesOver(d),
  }


  action agentResumes(m: str): bool = all {
    val x = at(m)
    all {
      x.restores,
      x.here == Live,
      not(holdsAgents(x.move)),
      not(x.leaving),
      machineBecomes(m, { ...x, runs: true, restores: false }),
    }
  }


  pure def breaksStreams(machines: str -> Machine): str -> Machine =
    MACHINES.mapBy(n => { ...machines.get(n), streaming: false })

  // Models `link_end`.
  def droppedBy(m: str): Hub = {
    val announced = at(m).link and hub.restart.get(m) == Announced
    { ...hub,
      uploads: hub.uploads.filter(u => u.from != m),
      dark: if (at(m).link and at(m).atRisk and not(announced)) hub.dark.union(Set(m)) else hub.dark,
      restart: if (announced) hub.restart.set(m, InWindow(at(m).atRisk)) else hub.restart,
    }
  }

  // Models `hear_restarting`.
  action announcesRestart(m: str): bool = all {
    serving(at(m)),
    becomes(mc, { ...hub, restart: hub.restart.set(m, Announced) }),
  }

  action restartWindowEnds(m: str): bool = all {
    not(at(m).link),
    inWindow(hub.restart.get(m)),
    becomes(mc, { ...hub,
      dark: if (atRiskInWindow(hub.restart.get(m))) hub.dark.union(Set(m)) else hub.dark,
      restart: hub.restart.set(m, WindowOver),
    }),
  }

  action linkDrops(m: str): bool = all {
    at(m).link,
    becomes(breaksStreams(mc.set(m, { ...at(m), link: false, sending: false, word: false })),
      droppedBy(m)),
  }

  // Models `hear_back`.
  action linkOpens(m: str): bool = all {
    not(at(m).link),
    becomes(mc.set(m, { ...at(m), link: true, leaving: false, retireDue: true }),
      { ...hub, handover: hub.handover.set(m, H::back(hub.handover.get(m))),
        dark: hub.dark.exclude(Set(m)), restart: hub.restart.set(m, NoRestart),
        refusals: hub.refusals.set(m, NotRefused), listened: hub.listened.exclude(Set(m)) }),
  }

  // Models `ProvenRefusals::heard`.
  def knownAtRisk(m: str): bool = or {
    at(m).atRisk,
    hub.dark.contains(m),
    atRiskInWindow(hub.restart.get(m)),
    refusingAtRisk(hub.refusals.get(m)),
  }

  // Models `refuse_release`, `hear_refused`.
  action refused(m: str, proves: bool): bool = all {
    not(at(m).link),
    becomes(mc, if (M::hearsBack(proves, false))
        { ...hub, dark: hub.dark.exclude(Set(m)), restart: hub.restart.set(m, NoRestart),
          refusals: hub.refusals.set(m, Refusing(knownAtRisk(m))),
          listened: hub.listened.exclude(Set(m)) }
      else hub),
  }

  // Models `Listening`.
  action hubHearsSilence(m: str): bool = all {
    not(at(m).link),
    refusing(hub.refusals.get(m)),
    becomes(mc, { ...hub, listened: hub.listened.union(Set(m)) }),
  }

  // Models `darken_silent_machines`.
  action refusalsFallSilent(m: str): bool = all {
    not(at(m).link),
    refusing(hub.refusals.get(m)),
    hub.listened.contains(m),
    becomes(mc, { ...hub,
      dark: if (refusingAtRisk(hub.refusals.get(m))) hub.dark.union(Set(m)) else hub.dark,
      refusals: hub.refusals.set(m, NotRefused),
      listened: hub.listened.exclude(Set(m)),
    }),
  }

  action restarts(m: str): bool = all {
    becomes(breaksStreams(mc.set(m, { ...at(m),
      link: false, moveClaimed: false, sending: false, word: false, releasing: false,
      retiresAfterMove: false,
    })), droppedBy(m)),
  }

  // Models `stop_all`, `link_end`.
  action hubStopsLinks: bool = all {
    becomes(MACHINES.mapBy(m => { ...at(m),
      link: false, sending: false, word: false, streaming: false,
    }), { ...hub, uploads: Set() }),
  }

  action hubRestarts: bool = all {
    becomes(MACHINES.mapBy(m => { ...at(m),
      link: false, atRisk: false, sending: false, word: false, streaming: false,
    }), { ...hub, uploads: Set(), listened: Set() }),
  }


  action moving(m: str, a: int, flag: bool): bool = any {
    moveStarts(m, a, flag),
    attemptFails(m, a),
    turnEnds(m),
    packs(m),
    delivers(m),
    hearsArrived(m),
    hearsRefused(m),
    hearsNothing(m),
    settles(m),
    sourceEnds(m),
    sourceReportsLate(m),
    moveWorkerEnds(m),
    sweeps(m),
  }

  action importing(m: str, flag: bool): bool = any {
    destinationRecords(m),
    destinationClaims(m, flag),
    destinationOpens(m),
  }

  action living(m: str): bool = any {
    removes(m),
    restores(m),
    expires(m),
    agentResumes(m),
  }

  action packaging(m: str, flag: bool): bool = any {
    uploadBegins(m),
    all { hub.uploads != Set(), nondet u = hub.uploads.oneOf() uploadArrives(u) },
    outOfRisk(m),
    reportsRisk(m, flag),
  }

  action handingOver(m: str, dest: str, flag: bool): bool = any {
    begins(m),
    delivered(m, dest),
    packageFails(m),
    leaves(m),
    wordArrives(m, flag),
    timesOut(m),
    stays(m),
    asks(m),
  }

  action continuing(m: str, flag: bool): bool = any {
    continues(m),
    imports(m),
    continued(m, flag),
    reports(m),
  }

  action takingOver(m: str): bool = any {
    takesOver(m),
    hubTakesOver(m),
    retires(m),
  }

  action failing(m: str, flag: bool): bool = any {
    announcesRestart(m),
    restartWindowEnds(m),
    linkDrops(m),
    linkOpens(m),
    refused(m, flag),
    hubHearsSilence(m),
    refusalsFallSilent(m),
    restarts(m),
    hubStopsLinks,
    hubRestarts,
  }

  action step = {
    nondet m = MACHINES.oneOf()
    nondet a = Set(1, 2).oneOf()
    nondet flag = Bool.oneOf()
    nondet dest = MACHINES.union(Set(NONE)).oneOf()
    any {
      moving(m, a, flag),
      importing(m, flag),
      living(m),
      packaging(m, flag),
      handingOver(m, dest, flag),
      continuing(m, flag),
      takingOver(m),
      failing(m, flag),
    }
  }


  def claimants: Set[str] = MACHINES.filter(d =>
    (hub.ticket.get((other(d), at(d).claimFor)) == Claimed and at(d).importing != NoImport)
      or MACHINES.exists(f =>
        hub.handover.get(f).state == H::Importing and hub.handover.get(f).to == d))

  val hubNamesOneOwner = hub.listed == NONE or claimants.forall(d => d == hub.listed)

  val oneMachineRunsTheAgent = MACHINES.forall(m =>
    (at(m).runs and serving(at(m))) implies hub.listed == m)

  val neverLost = ended or hub.keptBy != NONE or MACHINES.exists(m => at(m).here != Gone)

  val theListedMachineHasTheSpace = hub.listed != NONE implies at(hub.listed).here != Gone

  val anEndedSpaceStaysEnded = ended implies MACHINES.forall(m => not(holds(m)))

  val noLinkedMachineIsDark = MACHINES.forall(m => at(m).link implies not(hub.dark.contains(m)))

  val noMachineIsDarkWithinItsRestartWindow = MACHINES.forall(m =>
    inWindow(hub.restart.get(m)) implies not(hub.dark.contains(m)))

  val noRefusingMachineIsDark = MACHINES.forall(m =>
    refusing(hub.refusals.get(m)) implies not(hub.dark.contains(m)))

  val invariants = and {
    noLinkedMachineIsDark,
    noMachineIsDarkWithinItsRestartWindow,
    noRefusingMachineIsDark,
    hubNamesOneOwner,
    oneMachineRunsTheAgent,
    neverLost,
    anEndedSpaceStaysEnded,
    theListedMachineHasTheSpace,
  }


  pure val LAPTOPS_PACKAGE = { from: "laptop", handedOver: false }

  run aFailedAttemptLeavesAnotherMoveTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(attemptFails("laptop", 2))
      .fail()

  run aClaimWhoseAnswerWasLostKeepsTheRecordTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", false))
      .then(restarts("desk"))
      .then(hearsNothing("laptop"))
      .then(settles("laptop"))
      .then(sourceEnds("laptop"))
      .expect(at("laptop").here == Gone and at("desk").here == Record
        and hub.listed == "desk" and invariants)
      .then(linkOpens("desk"))
      .then(retires("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .expect(at("desk").runs and invariants)

  run aClaimAfterTheSettleLeavesTheSpaceAtItsSourceTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(hearsNothing("laptop"))
      .then(settles("laptop"))
      .then(destinationClaims("desk", true))
      .then(agentResumes("laptop"))
      .expect(at("desk").here == Gone and at("laptop").runs and hub.listed == "laptop"
        and invariants)

  run aTakeoverAfterTheOwnersReconnectIsRefusedTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(takesOver("desk"))
      .fail()

  run aTakeoverBeforeTheOwnersReconnectRetiresItsCopyTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(agentResumes("desk"))
      .expect(at("laptop").runs and at("desk").runs and invariants)
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(at("laptop").here == Record and not(at("laptop").runs) and invariants)

  run aPackageGoesOnceItsSpaceMovedTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(reports("desk"))
      .then(hearsArrived("laptop"))
      .then(sourceEnds("laptop"))
      .expect(hub.keptBy == NONE and at("laptop").here == Gone and invariants)

  run aPackageGoesOnceItsSpaceIsTakenOverTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(reports("desk"))
      .expect(hub.keptBy == NONE and invariants)

  run theSweepLeavesAMoveItsClaimCarriesTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(sweeps("laptop"))
      .fail()

  run aSweepAfterARestartSettlesTheMoveTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(restarts("laptop"))
      .then(sweeps("laptop"))
      .expect(at("laptop").move == Settling and at("laptop").moveClaimed)

  run aRecordWhoseArrivalIsUnknownSettlesBeforeItsRestoreTest =
    init
      .then(removes("laptop"))
      .then(moveStarts("laptop", 1, false))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", false))
      .then(hearsNothing("laptop"))
      .then(restarts("laptop"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(not(mayRestore("laptop")))
      .then(settles("laptop"))
      .then(sourceEnds("laptop"))
      .expect(at("laptop").here == Gone and at("desk").here == Record and hub.listed == NONE
        and invariants)

  run aHandOverRetiresOnceItsMachineStaysTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(continues("laptop"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .then(agentResumes("desk"))
      .expect(at("laptop").here == Live and at("desk").runs and invariants)
      .then(stays("laptop"))
      .then(retires("laptop"))
      .expect(at("laptop").here == Record and not(at("laptop").runs) and invariants)

  run aRefusedReleaseKeepsTheRestoreTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(agentResumes("laptop"))
      .expect(at("laptop").runs and hub.listed == "laptop" and invariants)

  run aHubRestartResumesAHandOverTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(hubRestarts)
      .then(linkOpens("desk"))
      .then(retires("desk"))
      .then(continues("laptop"))
      .then(imports("laptop"))
      .then(continued("laptop", true))
      .then(reports("desk"))
      .expect(hub.listed == "desk" and hub.keptBy == NONE and invariants)

  run aLinkTheHubStopsDarkensNoMachineTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(hubStopsLinks)
      .then(linkOpens("desk"))
      .then(retires("desk"))
      .expect(hub.dark == Set() and invariants)
      .then(hubTakesOver("desk"))
      .fail()

  run aDropAtRiskOutlivesAHubRestartTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(hubRestarts)
      .then(linkOpens("desk"))
      .then(retires("desk"))
      .expect(hub.dark == Set("laptop") and invariants)
      .then(hubTakesOver("desk"))
      .expect(hub.listed == "desk" and invariants)

  run aPlannedRestartWithinItsWindowDarkensNoMachineTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(announcesRestart("laptop"))
      .then(restarts("laptop"))
      .expect(hub.dark == Set() and hub.restart.get("laptop") == InWindow(true) and invariants)
      .then(hubTakesOver("desk"))
      .fail()

  run aPlannedRestartThatOutlastsItsWindowGoesDarkTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(announcesRestart("laptop"))
      .then(restarts("laptop"))
      .then(hubRestarts)
      .then(linkOpens("desk"))
      .then(retires("desk"))
      .then(restartWindowEnds("laptop"))
      .expect(hub.dark == Set("laptop") and invariants)
      .then(hubTakesOver("desk"))
      .expect(hub.listed == "desk" and invariants)

  run aPlannedRestartOutOfRiskStaysSilentTest =
    init
      .then(announcesRestart("laptop"))
      .then(restarts("laptop"))
      .then(restartWindowEnds("laptop"))
      .expect(hub.dark == Set() and invariants)
      .then(linkOpens("laptop"))
      .expect(hub.restart.get("laptop") == NoRestart and invariants)

  run aRemovalBeforeTheHandOversAnswerTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(continues("laptop"))
      .then(imports("laptop"))
      .then(removes("desk"))
      .expect(hub.listed == NONE and invariants)
      .then(continued("laptop", true))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .expect(at("laptop").here == Record and at("desk").here == Record and invariants)

  run aNewMoveGoesOnBesideAStaleClaimTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(hearsNothing("laptop"))
      .then(settles("laptop"))
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(destinationClaims("desk", true))
      .expect(at("desk").here == Gone and invariants)
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsArrived("laptop"))
      .then(sourceEnds("laptop"))
      .expect(at("desk").runs and at("laptop").here == Gone and hub.listed == "desk"
        and invariants)

  run aRetiredRecordOutlivesTheTakeoversEndTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(reports("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .then(removes("desk"))
      .then(expires("desk"))
      .expect(not(ended) and mayRestore("laptop"))
      .then(restores("laptop"))
      .expect(at("laptop").here == Live and hub.listed == "laptop" and invariants)

  run aMoveKeepsATakenOverCopyUntilItEndsTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(moveStarts("laptop", 1, false))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(agentResumes("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(at("laptop").here == Live and not(at("laptop").runs) and invariants)
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(hearsRefused("laptop"))
      .expect(at("laptop").retireDue and not(at("laptop").restores) and invariants)
      .then(retires("laptop"))
      .expect(at("laptop").here == Record and not(at("laptop").runs) and at("desk").runs
        and invariants)

  run aRetirementEndsAMoveThatWaitsForItsTurnTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(moveStarts("laptop", 1, true))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(at("laptop").here == Record and at("laptop").move == NoMove and invariants)

  run aSettleAfterATakeoverEndsTheSourcesCopyTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(hearsNothing("laptop"))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(agentResumes("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .then(settles("laptop"))
      .then(sourceEnds("laptop"))
      .expect(at("laptop").here == Gone and hub.ticket.get(("laptop", 1)) == Claimed
        and invariants)

  run aMoveBackReplacesTheRetiredRecordTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(agentResumes("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .then(moveStarts("desk", 1, false))
      .then(packs("desk"))
      .then(delivers("desk"))
      .then(destinationRecords("laptop"))
      .then(destinationClaims("laptop", true))
      .then(destinationOpens("laptop"))
      .then(hearsArrived("desk"))
      .then(sourceEnds("desk"))
      .expect(at("laptop").here == Live and at("desk").here == Gone and hub.listed == "laptop"
        and invariants)

  run aRecordAMoveBroughtBackOutlivesItsStaleSettleTest =
    init
      .then(removes("laptop"))
      .then(moveStarts("laptop", 1, false))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsNothing("laptop"))
      .then(restarts("laptop"))
      .then(moveStarts("desk", 1, false))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .then(delivers("desk"))
      .then(destinationRecords("laptop"))
      .expect(at("laptop").move == NoMove and invariants)
      .then(destinationClaims("laptop", true))
      .then(hearsArrived("desk"))
      .then(destinationOpens("laptop"))
      .then(sourceEnds("desk"))
      .expect(at("laptop").here == Record and at("desk").here == Gone and hub.listed == NONE
        and invariants)

  run aMovedRecordStaysRemovedTest =
    init
      .then(removes("laptop"))
      .then(moveStarts("laptop", 1, false))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsArrived("laptop"))
      .then(sourceEnds("laptop"))
      .expect(at("desk").here == Record and not(at("desk").runs) and hub.listed == NONE
        and at("laptop").here == Gone and invariants)
      .then(restores("desk"))
      .expect(at("desk").here == Live and hub.listed == "desk" and invariants)

  run aMoveBackDuringAHandOversImportIsRefusedTest =
    handedToTheDeskAndRemovedHere
      .then(moveStarts("desk", 1, false))
      .then(packs("desk"))
      .then(delivers("desk"))
      .then(destinationRecords("laptop"))
      .then(destinationClaims("laptop", true))
      .expect(at("laptop").here == Gone and hub.listed == "desk" and invariants)
      .then(hearsRefused("desk"))
      .expect(at("desk").here == Live and at("desk").restores and invariants)

  run aRetirementDropsItsMachinesPackageTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(agentResumes("desk"))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(hub.keptBy == NONE and invariants)
      .then(moveStarts("desk", 1, false))
      .then(packs("desk"))
      .then(delivers("desk"))
      .then(destinationRecords("laptop"))
      .then(destinationClaims("laptop", true))
      .then(destinationOpens("laptop"))
      .then(hearsArrived("desk"))
      .then(sourceEnds("desk"))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .fail()

  run aRestoreWaitsForAHandOverElsewhereTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(continues("laptop"))
      .then(imports("laptop"))
      .then(removes("desk"))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .then(removes("laptop"))
      .expect(hub.listed == NONE and not(mayRestore("laptop")) and invariants)
      .then(continued("laptop", true))
      .then(retires("laptop"))
      .then(restores("laptop"))
      .expect(hub.listed == "laptop" and at("laptop").here == Live and invariants)

  run aHandOverCannotImportAfterTheLastRecordExpiresTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .then(removes("laptop"))
      .then(continues("laptop"))
      .then(expires("laptop"))
      .expect(ended and hub.keptBy == NONE and invariants)
      .then(imports("laptop"))
      .fail()

  run handedToTheDeskAndBackHere =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(wordArrives("laptop", true))
      .then(continues("laptop"))
      .then(imports("laptop"))
      .then(stays("laptop"))
      .then(retires("laptop"))

  run handedToTheDeskAndRemovedHere = handedToTheDeskAndBackHere.then(removes("laptop"))

  run aTakeoverDuringAHandOversImportIsRefusedTest =
    handedToTheDeskAndRemovedHere
      .then(uploadBegins("desk"))
      .then(uploadArrives({ from: "desk", handedOver: false }))
      .then(linkDrops("desk"))
      .then(takesOver("laptop"))
      .fail()

  run handedBackToTheLaptop =
    handedToTheDeskAndRemovedHere
      .then(begins("desk"))
      .then(uploadBegins("desk"))
      .then(delivered("desk", "laptop"))
      .then(leaves("desk"))
      .then(wordArrives("desk", true))
      .then(continues("desk"))

  run aHandOverBackDuringAHandOversImportIsRefusedTest =
    handedBackToTheLaptop
      .then(imports("desk"))
      .fail()

  run aRefusedHandOverBackLeavesTheSpaceOnTheDeskTest =
    handedBackToTheLaptop
      .then(continued("desk", false))
      .expect(hub.handover.get("desk") == H::NO_HANDOVER and hub.listed == "desk" and invariants)

  run aFailedAttemptRestoresOnlyWhatItsMoveStoppedTest =
    handedToTheDeskAndBackHere
      .then(moveStarts("laptop", 1, false))
      .then(attemptFails("laptop", 1))
      .expect(not(at("laptop").restores) and not(at("laptop").runs) and invariants)

  run aRetirementCountsAMovingRecordAsRetiredTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(removes("laptop"))
      .then(moveStarts("laptop", 1, false))
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .expect(hub.handover.get("laptop") == H::NO_HANDOVER and hub.keptBy == NONE
        and at("laptop").move == Delivering and invariants)

  run aSweepSettlesAMoveWhosePackageNeverLeftTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(restarts("laptop"))
      .then(sweeps("laptop"))
      .expect(at("laptop").move == Settling)
      .then(linkOpens("laptop"))
      .then(retires("laptop"))
      .then(settles("laptop"))
      .expect(at("laptop").move == NoMove and at("laptop").restores
        and hub.ticket.get(("laptop", 1)) == Fenced and invariants)

  run aLateReleaseLeavesALaterPlacementTest =
    init
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(leaves("laptop"))
      .then(timesOut("laptop"))
      .then(asks("laptop"))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .then(begins("laptop"))
      .then(uploadBegins("laptop"))
      .then(delivered("laptop", "desk"))
      .then(wordArrives("laptop", false))
      .expect(hub.handover.get("laptop").state == H::Placed and invariants)
      .then(packageFails("laptop"))
      .then(stays("laptop"))
      .then(retires("laptop"))
      .then(agentResumes("laptop"))
      .expect(at("laptop").runs and invariants)
      .then(continues("laptop"))
      .fail()

  run aRestoreAfterALateReportOfTheMovedSpaceTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsArrived("laptop"))
      .then(removes("desk"))
      .then(sourceReportsLate("laptop"))
      .expect(hub.listed == "laptop" and mayRestore("desk") and invariants)
      .then(restores("desk"))
      .then(sourceEnds("laptop"))
      .expect(hub.listed == "desk" and at("desk").here == Live and invariants)

  run aRemovalEndsTheSpaceDespiteALateReportOfItTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsArrived("laptop"))
      .then(removes("desk"))
      .then(sourceReportsLate("laptop"))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(expires("desk"))
      .expect(ended and invariants)
      .then(sourceEnds("laptop"))
      .expect(hub.listed == NONE and hub.keptBy == NONE and invariants)

  run aMovedAwayListingIsNotTakenOverTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsArrived("laptop"))
      .then(removes("desk"))
      .then(sourceReportsLate("laptop"))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .expect(hub.keptBy == "laptop" and invariants)
      .then(takesOver("desk"))
      .fail()

  run aRecordsMoveToAMachineThatMovedTheSpaceAwayStaysTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(destinationRecords("desk"))
      .then(destinationClaims("desk", true))
      .then(destinationOpens("desk"))
      .then(hearsArrived("laptop"))
      .then(removes("desk"))
      .then(sourceReportsLate("laptop"))
      .then(moveStarts("desk", 1, false))
      .then(hearsNothing("desk"))
      .then(settles("desk"))
      .expect(at("desk").move == NoMove and at("desk").here == Record
        and hub.ticket.get(("desk", 1)) == Fenced and invariants)
      .then(sourceEnds("laptop"))
      .expect(mayRestore("desk") and invariants)

  run aDarkMachineThatProvesItsKeyToARefusalIsNotTakenOverTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(refused("laptop", true))
      .expect(hub.dark == Set() and invariants)
      .then(hubTakesOver("desk"))
      .fail()

  run aRefusalWithoutAProofLeavesTheMachineDarkTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(refused("laptop", false))
      .expect(hub.dark == Set("laptop") and invariants)
      .then(hubTakesOver("desk"))
      .expect(hub.listed == "desk" and invariants)

  run aProvenRefusalEndsTheRestartWindowTest =
    init
      .then(reportsRisk("laptop", true))
      .then(announcesRestart("laptop"))
      .then(restarts("laptop"))
      .then(refused("laptop", true))
      .expect(hub.restart.get("laptop") == NoRestart and invariants)
      .then(restartWindowEnds("laptop"))
      .fail()

  run aMachineBackOnlyThroughRefusalsGoesDarkOnceTheyStopTest =
    init
      .then(reportsRisk("laptop", true))
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(refused("laptop", true))
      .expect(hub.dark == Set() and hub.refusals.get("laptop") == Refusing(true) and invariants)
      .then(hubRestarts)
      .then(refused("laptop", true))
      .then(linkOpens("desk"))
      .then(retires("desk"))
      .then(hubHearsSilence("laptop"))
      .then(refusalsFallSilent("laptop"))
      .expect(hub.dark == Set("laptop") and invariants)
      .then(hubTakesOver("desk"))
      .expect(hub.listed == "desk" and invariants)

  run aMachineRefusedOutOfRiskStaysSilentTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(restarts("laptop"))
      .then(refused("laptop", true))
      .then(hubHearsSilence("laptop"))
      .then(refusalsFallSilent("laptop"))
      .expect(hub.dark == Set() and hub.refusals.get("laptop") == NotRefused and invariants)
      .then(hubTakesOver("desk"))
      .fail()

  run aHubThatWasDownHearsNoSilenceTest =
    init
      .then(reportsRisk("laptop", true))
      .then(linkDrops("laptop"))
      .then(refused("laptop", true))
      .then(hubHearsSilence("laptop"))
      .then(hubRestarts)
      .then(refusalsFallSilent("laptop"))
      .fail()
}
