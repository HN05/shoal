// One space on two machines joined to a hub, as moves, packages on the hub,
// hand-overs and takeovers carry it between them, through link drops,
// daemon restarts and restarts of the hub. Each operation's own spec checks
// its states in detail; this one models each operation where it meets the
// others, the space's copies and agent, the hub's directory and records and
// the links, with the decisions those specs declare. docs/design/states.md
// says what it checks.
module machines {
  import moveSteps.* from "../../shoal-spaces/specs/moves"
  import packageSteps as P from "../../shoal-hub/specs/packages"
  import handoverSteps as H from "../../shoal-hub/specs/handovers"
  import membershipSteps as M from "../../shoal-hub/specs/membership"

  pure val MACHINES = Set("laptop", "desk")
  // No machine: the directory lists the space under none, or the hub keeps
  // no package of it.
  pure val NONE = H::NONE

  pure def other(m: str): str = if (m == "laptop") "desk" else "laptop"

  // The numbers of a machine's moves, each with a ticket of its own, which
  // bound the state space.
  pure val MOVE_NUMBERS = 1.to(3)

  // A package on its way to the hub, and whether a hand-over sends it.
  type Upload = { from: str, handedOver: bool }

  // What one machine records of the space, and its link.
  type Machine = {
    here: Here,
    // Whether its agent runs, or comes back once nothing holds it.
    runs: bool,
    restores: bool,
    // The link to the hub, as the hub records it, and whether the last
    // report on it said the machine was at risk, which the hub keeps in
    // memory.
    link: bool,
    atRisk: bool,
    // The move of its copy to the other machine, its number, whether a
    // claim of the running daemon carries its step, which attempt recorded
    // it, whether its package left, whether its stream is on its way to
    // the other machine, which takes it once, and whether its packing
    // stopped the agent, which comes back if the copy stays.
    move: MovePhase,
    moveNumber: int,
    moveClaimed: bool,
    moveOwner: int,
    sent: bool,
    streaming: bool,
    stopped: bool,
    // Its import of the other machine's move, the number of the move whose
    // ticket its claim carries, and whether the move carries a removed
    // space's record, which stays removed here.
    importing: Import,
    claimFor: int,
    importsRecord: bool,
    // Whether a claim carries an upload of its package to the hub.
    sending: bool,
    // Its hand-over of the space, whether it is leaving, the placement the
    // hub answered its final package with, its word that it releases the
    // space on its way to the hub with the placement it names, and whether
    // it waits for the hub's answer under the release's claim.
    handing: H::MachineState,
    leaving: bool,
    placedAs: int,
    word: bool,
    wordFor: int,
    releasing: bool,
    // Whether the hub has yet to have it retire what was taken from it,
    // and whether its daemon remembers that a retirement waits for its
    // copy's move.
    retireDue: bool,
    retiresAfterMove: bool,
  }

  // The hub's record of a machine's planned restart (`PlannedRestart`):
  // its notice arrived while its link is open, its link dropped since,
  // within the window and with whether its last report said it was at
  // risk, or the window ended.
  type Restart = NoRestart | Announced | InWindow(bool) | WindowOver

  pure def inWindow(r: Restart): bool = match r { | InWindow(_) => true | _ => false }

  pure def atRiskInWindow(r: Restart): bool = match r { | InWindow(atRisk) => atRisk | _ => false }

  // The hub's record of a machine's refusals for its version that it
  // answered with a proof of its key (`ProvenRefusals`), with whether the
  // hub last knew it to be at risk.
  type Refusals = NotRefused | Refusing(bool)

  pure def refusingAtRisk(r: Refusals): bool = match r { | Refusing(atRisk) => atRisk | _ => false }

  pure def refusing(r: Refusals): bool = match r { | Refusing(_) => true | _ => false }

  type Hub = {
    listed: str,
    // The outcome of each move's ticket, by its source and number.
    ticket: (str, int) -> Ticket,
    // The hand-over of the space from each machine, and the number of the
    // placements the hub made for each machine's hand-overs.
    handover: str -> H::Handover,
    placements: str -> int,
    // The package the hub keeps: the machine that sent it, and its state.
    keptBy: str,
    keptState: P::KeptState,
    uploads: Set[Upload],
    // The machines its store records as gone dark, each machine's planned
    // restart, its proven refusals, and the machines whose refusals it
    // listened for, without a gap, for the whole wait since the last.
    dark: Set[str],
    restart: str -> Restart,
    refusals: str -> Refusals,
    listened: Set[str],
  }

  var mc: str -> Machine
  var hub: Hub
  // Whether the space ended: removed, and its last record forgotten.
  var ended: bool

  // A linked machine without a copy of the space.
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
      // Number 0 stands for no move, whose ticket nothing claims.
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

  // The ticket of the latest move of `s`.
  def ownTicket(s: str): Ticket = hub.ticket.get((s, at(s).moveNumber))

  // A step that changes the machines and the hub, and ends nothing.
  action becomes(machines: str -> Machine, h: Hub): bool = all {
    mc' = machines,
    hub' = h,
    ended' = ended,
  }

  action machineBecomes(m: str, x: Machine): bool = becomes(mc.set(m, x), hub)

  // Whether the hub serves the machine's requests: its link is up, and its
  // retirement of what was taken from it, which runs first, is done.
  pure def serving(x: Machine): bool = x.link and not(x.retireDue)

  // A machine's hand-over leaves it free for a move or a removal.
  pure def handsNothing(x: Machine): bool =
    not(x.leaving) and (x.handing == H::Idle or x.handing == H::Stayed)

  // The hub drops the package it keeps unless the directory lists its
  // space under the machine that sent it (`kept::listed`).
  def keptOnceListed(owner: str): str =
    if (P::keepsListed(hub.keptBy, owner)) hub.keptBy else NONE

  // ---- Moves, from a source to the other machine (`shoal-spaces` moves)

  // A copy whose move took nothing stays, with the restore of the agent
  // its move stopped queued (`abandon_move`'s `stopped_since`).
  pure def staysHere(x: Machine): Machine = { ...x,
    move: NoMove, moveClaimed: false, stopped: false,
    restores: x.restores or x.stopped,
  }

  // An import records the space over a removal record no claim holds,
  // which forgets what that record's own move did (`record_import`), and
  // refuses a space that is live here (`ensure_not_here`).
  pure def receives(x: Machine): bool =
    x.here != Live and x.importing == NoImport and not(x.moveClaimed)

  // A copy whose move took nothing stays, and the machine tells the hub,
  // which has it retire the copy when another machine took the space over
  // from it (`abandon_move`, `move_kept`). While the link is down, the link
  // that opens next has it retire the copy. A copy whose retirement waits
  // for the move gets none of its agents back.
  def keptHere(s: str, x: Machine): Machine = { ...staysHere(x),
    restores: x.restores or (x.stopped and not(x.retiresAfterMove)),
    retiresAfterMove: false,
    retireDue: x.retireDue or (x.link and hub.handover.get(s).state == H::Claimed),
  }

  pure def replaced(x: Machine): Machine =
    { ...x, move: NoMove, sent: false, streaming: false, stopped: false }

  // Attempt `a` records the move of a copy this machine is not importing,
  // under a ticket of its own, waiting for its agent's turn or under its
  // worker's claim at once (`records::insert`, `records::wait`). The other
  // machine may still claim with an earlier move's ticket.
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

  // An attempt that fails abandons only the move it recorded
  // (`abandon_move`).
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

  // The worker stops the agents and writes the package
  // (`export_moving_space`). A retirement may have stopped them first.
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

  // The package streams to the destination through the hub
  // (`deliver_package`).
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

  // The destination records the space as removed and that it claims it,
  // before the claim, from the stream that reached it.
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

  // Whether the hub hands the space, released, to a machine other than
  // `d`, which refuses every claim of `d`, whichever machine the space
  // leaves and whatever the directory lists (`claims::handed_elsewhere`).
  def handedElsewhere(d: str): bool =
    MACHINES.exists(f => H::handedTo(hub.handover.get(f), d))

  // The hub takes the claim with the move's ticket, which lists the space
  // there unless it carries a removed space's record, or refuses it once
  // the source settled, or while it hands the
  // space over to another machine (`ensure_not_handed_elsewhere`); its
  // answer may not come back. A refused claim forgets the record
  // (`record_import`, `claim_moved`).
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

  // The import opens the space once its claim stood, and resumes its agent
  // (`import_space`). A removed space's record stays removed
  // (`import_removed`), listed nowhere until a restore opens it.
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

  // The destination says it has the space, opened or as the removed
  // space's record it imported (`ImportedMove::Arrived`, `Recorded`).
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

  // The destination took none of it, which ends its stream.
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

  // Its answer never came (`records::settling`).
  action hearsNothing(s: str): bool = all {
    val x = at(s)
    all {
      x.move == Delivering,
      x.moveClaimed,
      machineBecomes(s, { ...x, move: afterEvent(x.move, ArrivalUnknown) }),
    }
  }

  // The hub settles the move from its ticket (`settle_move`), for the
  // move's worker or for a restore of the record it moved
  // (`settle_record_moves`), which a claim of its own carries. A ticket no
  // claim settled reads whether the directory lists the space at the
  // destination, as after a takeover, but for a listing there that
  // reported the space moved away (`tickets::settle`, `records::holder`).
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

  // The source ends the space once the destination has it
  // (`end_moved_space`), or forgets the record it moved. Its report of the
  // end drops a listing its late report made.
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

  // The source reports the space its move delivered until it ends it, and
  // that report can reach the hub after the destination listed the space
  // and removed it. The hub then lists the space under the source again
  // (`records::record`), which reported it moved away.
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

  // Whether the directory lists the space under a machine that reported it
  // moved away (`Presence::moved_away`).
  def listedMovedAway: bool =
    MACHINES.exists(f => f == hub.listed and at(f).move == Delivered)

  // The worker ends with its step done or not.
  action moveWorkerEnds(s: str): bool = all {
    at(s).moveClaimed,
    machineBecomes(s, { ...at(s), moveClaimed: false }),
  }

  // The daemon finishes a move no claim carries from its state
  // (`finish_interrupted_moves`, `finish_from`): one that delivers to the
  // other machine settles at the hub, whether or not its package left.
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

  // ---- Removal and restore

  // The machine removes its copy to a record. Its report ends the space's
  // listing there, with the package the hub keeps, so it reports over a
  // link the hub holds.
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

  // `shoal restore` reopens a record whose move, if any, settled as kept
  // (`settle_record_moves`), and lists it here again unless another
  // machine has it, which would make the restore a takeover, or the hub
  // hands it over to another machine, whatever the directory lists
  // (`local_space_owner`). A machine that reported the space moved away
  // has it no longer: the restore claims the space in the hub's
  // transaction that finds no other machine's claim
  // (`restore_claims::claim`), and its report takes the listing over.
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

  // Whether `m` holds the space: a copy or record of it, but for an import
  // whose claim the hub refuses, since its move's source settled, and a
  // source whose move the other machine claimed, which ends it.
  def holds(m: str): bool = and {
    at(m).here != Gone,
    not(at(m).importing == Claiming
      and not(claimStands(hub.ticket.get((other(m), at(m).claimFor))))),
    not(at(m).move != NoMove and ownTicket(m) == Claimed),
  }

  // Retention forgets a record the directory no longer lists. The space
  // ends with the last record of it, once the hub lists it nowhere and
  // keeps no package of it. A listing under a machine that reported the
  // space moved away, and the package that machine sent, count as none:
  // its copy ends, and its end drops both.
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

  // ---- Packages on the hub (`shoal-hub` packages)

  // A send is recorded, with its upload's claim, before its stream starts.
  // A hand-over sends its final package as it packages the space.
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

  // An upload arrives whole, which the hub keeps while the directory lists
  // the space under its machine and refuses otherwise. A hand-over's
  // package it keeps places the space instead, as `delivered` does.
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

  // A machine out of risk keeps no package on the hub, but for one a
  // hand-over sent (`Change::NotAtRisk`).
  action outOfRisk(m: str): bool = all {
    hub.keptBy == m,
    hub.keptState == P::Kept,
    becomes(mc, { ...hub, keptBy: NONE }),
  }

  // The machine reports whether it is at risk with its capacity.
  action reportsRisk(m: str, atRisk: bool): bool = all {
    at(m).link,
    machineBecomes(m, { ...at(m), atRisk: atRisk }),
  }

  // ---- Hand-overs (`shoal-hub` hand-overs)

  // `Event::Begin`, as its user walks away, recorded before the final
  // package goes: its agents stop, and come back if the space stays.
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

  // `Event::Delivered`: the final package reached the hub, which keeps it
  // and places the space on the other machine while it is connected, or
  // keeps it for want of one (`Event::Placed`).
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

  // `Event::Stays` before any release went.
  action packageFails(m: str): bool = all {
    val x = at(m)
    all {
      x.handing == H::Packaging or x.handing == H::Placing,
      machineBecomes(m, { ...x, handing: H::Stayed }),
    }
  }

  // `Event::Releasing`, recorded before the word goes, under the release's
  // claim: the copy keeps no restore.
  action leaves(m: str): bool = all {
    val x = at(m)
    all {
      x.handing == H::Placing,
      machineBecomes(m, { ...x, handing: H::Unconfirmed, restores: false,
        releasing: true, word: x.link, wordFor: x.placedAs }),
    }
  }

  // The word reaches the hub, which takes the release only while it waits
  // for it (`Event::Released`), and only for the placement the word names.
  // The hub calls each of a link's calls in a task of its own, so a word
  // can arrive after the machine's later calls. A machine that still waits
  // hears the answer or not.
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

  // The answer did not come in time, and the release's claim ends.
  action timesOut(m: str): bool = all {
    at(m).releasing,
    machineBecomes(m, { ...at(m), releasing: false }),
  }

  // `Event::Back`, and the hub's stay (`hear_stay`).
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

  // `Event::Answered`: the machine asks about an unconfirmed release no
  // claim waits on, and a space still its own gets its restores back.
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

  // `Event::Continue`: the machine the hub placed it on, or for a space it
  // kept, the other machine once connected.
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

  // Both claims recheck the listed owner's package in the hub write
  // (`record_takeover`, `owners_package`). A release can outlive the package.
  def ownersPackage(owner: str): bool = and {
    owner != NONE,
    hub.listed == owner,
    not(listedMovedAway),
    hub.keptBy == owner,
  }

  // The chosen machine claims the space in the write that records it
  // importing, which lists it there, and imports it, unless another
  // hand-over still takes the space elsewhere.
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

  // `Event::Continued`: the call that asked the chosen machine ended, its
  // answer lost or not. An answer moves the space there, and the machine
  // it left retires its copy once linked and back.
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

  // `record_arrivals`: the listed machine reports the space as its own,
  // which drops the package another machine sent (`kept::listed`) and ends
  // the import of a hand-over to it.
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

  // ---- Takeovers

  // `d` takes the space over from the package the hub keeps of its listed
  // machine, whose recorded link the write reads (`decide_claim`), and
  // which uploads nothing of it, unless a hand-over takes the space to
  // another machine. A machine that reported the space moved away has
  // none to take over (`owners_package`).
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

  // The retirement of a linked machine that is not leaving: its copy of a
  // space claimed elsewhere goes, kept as a record `shoal restore` reopens,
  // and so does its package on the hub (`retire_space`, `Event::Retired`,
  // `Change::Retired`). A space no longer live here counts as retired
  // (`found_spaces`), and a move that waits for its agent's turn goes with
  // the copy. A move under way keeps the copy, with its agent stopped,
  // until the move ends (`Retirement::AfterMove`, `keptHere`).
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

  // The hub takes the space of a machine it records as dark over once its
  // wait passed (`take_over_dark_machines`), by the claim `takesOver`
  // models, which a user's restore makes too.
  action hubTakesOver(d: str): bool = all {
    hub.dark.contains(hub.listed),
    takesOver(d),
  }

  // ---- The agent

  // A queued restore runs once no move or hand-over holds the agent.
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

  // ---- Links and restarts

  // A link that ends breaks a move's stream, which with two machines runs
  // to or from it.
  pure def breaksStreams(machines: str -> Machine): str -> Machine =
    MACHINES.mapBy(n => { ...machines.get(n), streaming: false })

  // The hub drops the machine's uploads as its link ends while the hub
  // runs (`link_end`). After the notice of a planned restart, the drop
  // starts the restart's window, which keeps whether the machine's last
  // report said it was at risk. Otherwise the drop counts the machine as
  // gone dark when it was at risk.
  def droppedBy(m: str): Hub = {
    val announced = at(m).link and hub.restart.get(m) == Announced
    { ...hub,
      uploads: hub.uploads.filter(u => u.from != m),
      dark: if (at(m).link and at(m).atRisk and not(announced)) hub.dark.union(Set(m)) else hub.dark,
      restart: if (announced) hub.restart.set(m, InWindow(at(m).atRisk)) else hub.restart,
    }
  }

  // The machine's daemon tells the hub it restarts, as `shoal daemon
  // restart` or an update does, which the hub records
  // (`hear_restarting`).
  action announcesRestart(m: str): bool = all {
    serving(at(m)),
    becomes(mc, { ...hub, restart: hub.restart.set(m, Announced) }),
  }

  // The window of a machine's planned restart ends before it came back,
  // which counts a machine that was at risk as gone dark from its drop
  // (`darken_restarts`).
  action restartWindowEnds(m: str): bool = all {
    not(at(m).link),
    inWindow(hub.restart.get(m)),
    becomes(mc, { ...hub,
      dark: if (atRiskInWindow(hub.restart.get(m))) hub.dark.union(Set(m)) else hub.dark,
      restart: hub.restart.set(m, WindowOver),
    }),
  }

  // The link drops, which fails the machine's uploads and loses its word.
  action linkDrops(m: str): bool = all {
    at(m).link,
    becomes(breaksStreams(mc.set(m, { ...at(m), link: false, sending: false, word: false })),
      droppedBy(m)),
  }

  // The hub records the link as it opens, with the decision that the
  // machine is back, which forgets that it went dark, restarts or was
  // refused (`hear_back`), before the link retires what was taken over.
  action linkOpens(m: str): bool = all {
    not(at(m).link),
    becomes(mc.set(m, { ...at(m), link: true, leaving: false, retireDue: true }),
      { ...hub, handover: hub.handover.set(m, H::back(hub.handover.get(m))),
        dark: hub.dark.exclude(Set(m)), restart: hub.restart.set(m, NoRestart),
        refusals: hub.refusals.set(m, NotRefused), listened: hub.listened.exclude(Set(m)) }),
  }

  // Whether the hub knows machine `m` to be at risk as it hears a proven
  // refusal (`ProvenRefusals::heard`): its last report, kept in memory,
  // said so, or its store records it gone dark, away at risk for a planned
  // restart, or refused at risk before.
  def knownAtRisk(m: str): bool = or {
    at(m).atRisk,
    hub.dark.contains(m),
    atRiskInWindow(hub.restart.get(m)),
    refusingAtRisk(hub.refusals.get(m)),
  }

  // The hub refuses the link of a machine of another release, which
  // answers the hub's challenge (`refuse_release`). A proof of its key that
  // checks counts as hearing back from it (`hear_refused`): as `linkOpens`
  // does, the hub forgets that it went dark or restarts, and it records
  // the refusal with the risk it knows. A proof that does not check, as
  // from anyone claiming to be the machine, changes nothing. The link
  // stays down either way.
  action refused(m: str, proves: bool): bool = all {
    not(at(m).link),
    becomes(mc, if (M::hearsBack(proves, false))
        { ...hub, dark: hub.dark.exclude(Set(m)), restart: hub.restart.set(m, NoRestart),
          refusals: hub.refusals.set(m, Refusing(knownAtRisk(m))),
          listened: hub.listened.exclude(Set(m)) }
      else hub),
  }

  // The hub listens, without a gap between its looks for silent machines
  // (`Listening`), for longer than a refused machine's link waits between
  // its tries, and hears no proof of it.
  action hubHearsSilence(m: str): bool = all {
    not(at(m).link),
    refusing(hub.refusals.get(m)),
    becomes(mc, { ...hub, listened: hub.listened.union(Set(m)) }),
  }

  // A machine back only through proven refusals sent none while the hub
  // listened, which counts as a link that dropped: one the hub knew at risk
  // goes dark (`darken_silent_machines`).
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

  // The machine's daemon restarts: startup releases the claims of its
  // earlier run, and its link ends with it. Agents keep running.
  action restarts(m: str): bool = all {
    becomes(breaksStreams(mc.set(m, { ...at(m),
      link: false, moveClaimed: false, sending: false, word: false, releasing: false,
      retiresAfterMove: false,
    })), droppedBy(m)),
  }

  // The hub's daemon stops taking the hub role and ends every link itself
  // (`stop_all`), which counts no machine as gone dark (`link_end`).
  action hubStopsLinks: bool = all {
    becomes(MACHINES.mapBy(m => { ...at(m),
      link: false, sending: false, word: false, streaming: false,
    }), { ...hub, uploads: Set() }),
  }

  // The hub restarts: every link ends with its run before the hub hears of
  // it, and the reports it kept in memory go. What its store recorded
  // stays. It heard nothing while it was down, as while its machine
  // slept, so it listens for refusals anew.
  action hubRestarts: bool = all {
    becomes(MACHINES.mapBy(m => { ...at(m),
      link: false, atRisk: false, sending: false, word: false, streaming: false,
    }), { ...hub, uploads: Set(), listened: Set() }),
  }

  // ---- Every event

  // The events of one operation, or of the links. The simulator picks a
  // group, then one of its events, so each operation moves on as often as
  // the failures that interrupt it.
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

  // ---- Rules that hold in every state

  // The machines that a claim the hub took names, while that claim's
  // import has not ended: a move's ticket and a hand-over's import.
  def claimants: Set[str] = MACHINES.filter(d =>
    (hub.ticket.get((other(d), at(d).claimFor)) == Claimed and at(d).importing != NoImport)
      or MACHINES.exists(f =>
        hub.handover.get(f).state == H::Importing and hub.handover.get(f).to == d))

  // The hub names at most one owner of the space: while its directory
  // lists the space, each claim it took names that machine. A machine that
  // claimed the space may remove it before its import's answer arrives.
  val hubNamesOneOwner = hub.listed == NONE or claimants.forall(d => d == hub.listed)

  // At most one machine runs the space's agent: the one the directory
  // lists it under. A machine the hub cannot reach, or that has yet to
  // retire what was taken from it, may run a copy until it does.
  val oneMachineRunsTheAgent = MACHINES.forall(m =>
    (at(m).runs and serving(at(m))) implies hub.listed == m)

  // A space that has not ended is on some machine, live or as a record
  // `shoal restore` reopens, or in a package the hub keeps.
  val neverLost = ended or hub.keptBy != NONE or MACHINES.exists(m => at(m).here != Gone)

  // The machine the directory lists the space under has it.
  val theListedMachineHasTheSpace = hub.listed != NONE implies at(hub.listed).here != Gone

  // A space that ended stays so: no machine holds it again.
  val anEndedSpaceStaysEnded = ended implies MACHINES.forall(m => not(holds(m)))

  // The hub records no machine as gone dark while its link is open.
  val noLinkedMachineIsDark = MACHINES.forall(m => at(m).link implies not(hub.dark.contains(m)))

  // A machine whose only absence is a planned restart within its window
  // never counts as gone dark, so the hub takes none of its spaces over.
  val noMachineIsDarkWithinItsRestartWindow = MACHINES.forall(m =>
    inWindow(hub.restart.get(m)) implies not(hub.dark.contains(m)))

  // A machine that counts as back through its proven refusals is not dark.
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

  // ---- Scenarios: each finding of #3842, where the operations meet

  // The laptop's package reaches the hub, which keeps it.
  pure val LAPTOPS_PACKAGE = { from: "laptop", handedOver: false }

  // #3272: an attempt that fails abandons no move another attempt recorded.
  run aFailedAttemptLeavesAnotherMoveTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(attemptFails("laptop", 2))
      .fail()

  // #3313: the desk records the space before it claims it, so a claim whose
  // answer was lost, and the desk's restart, keep the record, which the
  // repeated claim finds claimed. The space is on the desk throughout.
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

  // #3313: a source that settled first fences the ticket, so the claim that
  // comes later forgets the desk's record and the laptop's agent comes back.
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

  // #3352 and #3842's race: an owner whose link opened before the
  // takeover's write keeps the space, since the write reads the recorded
  // link.
  run aTakeoverAfterTheOwnersReconnectIsRefusedTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(linkOpens("laptop"))
      .then(takesOver("desk"))
      .fail()

  // #3352 and #3842's race: a takeover recorded while the owner was dark
  // is what the owner's link retires first, before it serves anything
  // else, so the owner's copy stops and stays as a record.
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

  // #3352: the laptop's package goes once the machine its space moved to
  // reports it.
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

  // #3352: the package a takeover went by goes once the machine that took
  // the space over reports it, so no later takeover goes by it.
  run aPackageGoesOnceItsSpaceIsTakenOverTest =
    init
      .then(uploadBegins("laptop"))
      .then(uploadArrives(LAPTOPS_PACKAGE))
      .then(linkDrops("laptop"))
      .then(takesOver("desk"))
      .then(reports("desk"))
      .expect(hub.keptBy == NONE and invariants)

  // #3393: while a claim carries the move's step, the sweep leaves it.
  run theSweepLeavesAMoveItsClaimCarriesTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(sweeps("laptop"))
      .fail()

  // #3393: a restart releases the claim, and the sweep settles an import
  // that may have happened instead of starting over.
  run aSweepAfterARestartSettlesTheMoveTest =
    init
      .then(moveStarts("laptop", 1, false))
      .then(packs("laptop"))
      .then(delivers("laptop"))
      .then(restarts("laptop"))
      .then(sweeps("laptop"))
      .expect(at("laptop").move == Settling and at("laptop").moveClaimed)

  // #3423: a removed space's record, moved with its arrival unknown, never
  // reopens before the hub settles its move, which here finds the desk has
  // it.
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

  // #3445: a hand-over continues on the desk, and the laptop retires its
  // copy once its user is back, never while it is leaving, so a cancelled
  // shutdown leaves the space running on one machine.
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

  // #3445: a release the hub refused, since the laptop came back first,
  // keeps the space and its restore, and its agent comes back.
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

  // A restart of the hub keeps the hand-over it recorded, which goes on
  // once the desk's link opens, and the desk's report drops the package.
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

  // #5027: the hub ends the link of a laptop at risk itself without
  // counting it as gone dark, so the hub takes none of its spaces over.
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

  // A link that drops while the hub runs counts a laptop at risk as gone
  // dark, which the hub's restart keeps, so the hub takes its space over.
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

  // #5028: a laptop at risk that announced its restart is away within its
  // window, which no takeover counts as gone dark, and is back with its
  // space once its link opens.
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

  // #5028: a laptop at risk that has not come back by its restart's window
  // end counts as gone dark from its drop, though the hub restarted
  // meanwhile, so the hub takes its space over.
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

  // #5028: a laptop that was not at risk as its restart's window ended
  // stays silent, and its link opening forgets the restart.
  run aPlannedRestartOutOfRiskStaysSilentTest =
    init
      .then(announcesRestart("laptop"))
      .then(restarts("laptop"))
      .then(restartWindowEnds("laptop"))
      .expect(hub.dark == Set() and invariants)
      .then(linkOpens("laptop"))
      .expect(hub.restart.get("laptop") == NoRestart and invariants)

  // The desk the hub continued a hand-over on may remove the space before
  // its answer arrives; the answer then moves the hand-over to claimed, and
  // the laptop retires its copy.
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

  // A move has a ticket of its own: the laptop moves again while the desk
  // still claims with the ticket the first move's settle fenced, which the
  // hub refuses, and the second move ends on the desk.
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

  // A space ends only with its last record: once the desk's record of a
  // space it took over expires, the laptop's retired record still reopens.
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

  // #4690: a move recorded while its machine was dark keeps that machine's
  // copy, with its agent stopped, once the link opens. The desk has the
  // space and refuses the package, and the move's end restores no agent
  // and has the hub ask again, so the copy retires and the desk alone runs
  // the agent.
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

  // A move that waits for its agent's turn never began, so it goes with
  // the copy that the retirement ends.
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

  // A move whose answer was lost settles once the desk took the space
  // over: the hub finds the space listed there, so the laptop's copy ends
  // instead of running beside the desk's.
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

  // The desk moves the space back to the laptop, whose retirement kept a
  // record of it: the import replaces that record.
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

  // The laptop's record moved to the desk, which claimed it, while the
  // laptop's daemon restarted before it learned so. The desk moves the
  // record back: the import replaces the record and forgets its move, so
  // no settle of that move forgets the record that came back.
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

  // A removed space's record moves to the desk and stays removed there,
  // listed nowhere and with no agent, until a restore on the desk opens
  // it.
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

  // The laptop's copy, removed once the hub asked the desk to continue its
  // hand-over, gives the desk's move back no claim while that hand-over
  // imports: the hub refuses it, and the laptop forgets the record the
  // move brought.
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

  // The laptop retires its copy, which the desk took over, and the hub
  // drops the laptop's package with it. Once the space moves back and the
  // laptop goes away, no takeover goes by that obsolete package.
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

  // The desk removes the space its hand-over imports, and the laptop
  // removes its own copy: the laptop restores its record only once the
  // hand-over's answer has it retire that copy.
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

  // #6380: the source returns and removes its copy before the desk
  // claims it. The outstanding hand-over cannot recreate the expired space.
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

  // The laptop hands the space to the desk, which imports it, and the
  // laptop is back with the copy the hand-over left it.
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

  // The laptop then removes that copy.
  run handedToTheDeskAndRemovedHere = handedToTheDeskAndBackHere.then(removes("laptop"))

  // The laptop's record takes nothing over from the desk's package while
  // the hand-over to the desk imports.
  run aTakeoverDuringAHandOversImportIsRefusedTest =
    handedToTheDeskAndRemovedHere
      .then(uploadBegins("desk"))
      .then(uploadArrives({ from: "desk", handedOver: false }))
      .then(linkDrops("desk"))
      .then(takesOver("laptop"))
      .fail()

  // The desk hands the space back to the laptop before the first
  // hand-over's import ended.
  run handedBackToTheLaptop =
    handedToTheDeskAndRemovedHere
      .then(begins("desk"))
      .then(uploadBegins("desk"))
      .then(delivered("desk", "laptop"))
      .then(leaves("desk"))
      .then(wordArrives("desk", true))
      .then(continues("desk"))

  // The laptop does not claim it.
  run aHandOverBackDuringAHandOversImportIsRefusedTest =
    handedBackToTheLaptop
      .then(imports("desk"))
      .fail()

  // The second hand-over, which no claim reached, ends with the space on
  // the desk.
  run aRefusedHandOverBackLeavesTheSpaceOnTheDeskTest =
    handedBackToTheLaptop
      .then(continued("desk", false))
      .expect(hub.handover.get("desk") == H::NO_HANDOVER and hub.listed == "desk" and invariants)

  // The laptop's move, which the hand-over's copy starts and an attempt
  // abandons before it packs, stopped no agent, so none comes back there.
  run aFailedAttemptRestoresOnlyWhatItsMoveStoppedTest =
    handedToTheDeskAndBackHere
      .then(moveStarts("laptop", 1, false))
      .then(attemptFails("laptop", 1))
      .expect(not(at("laptop").restores) and not(at("laptop").runs) and invariants)

  // The laptop, offline while the desk took its space over, removed its
  // copy and moved the record: its retirement counts the record as
  // retired, which ends the takeover and drops the laptop's package.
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

  // The laptop's daemon restarts after its move packed and before the
  // package left: the sweep settles the move at the hub, which fences its
  // ticket, so the space stays with the agent the move stopped restored.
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

  // A release whose answer timed out arrives once the laptop asked, came
  // back and handed the space over again: the hub refuses it for the new
  // placement, so the laptop's agent resumes when that hand-over fails,
  // and no machine continues the space.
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

  // #4897: the laptop's report of the space it delivered reaches the hub
  // after the desk listed and removed it, so the hub lists it under the
  // laptop again. The desk's restore claims it and lists it there, and the
  // laptop's end leaves that listing.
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

  // #4957: after the laptop's late report, the desk's record of the space
  // it removed expires instead, which ends the space, and the laptop then
  // ends its copy and its package on the hub.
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

  // #4957: the desk takes nothing over from the package the laptop sent
  // after its late report, though the laptop went dark, so the space the
  // desk removed stays removed.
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

  // #4957: after the laptop's late report, the desk moves the record of
  // the space it removed, and the move's answer is lost. The laptop's
  // listing reported the space moved away, so the move settles as kept,
  // and the record stays for a restore once the laptop ends its copy.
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

  // #5029: a laptop that went dark, refused for its version, proves its key
  // in answer, which the hub counts as hearing back from it, so the hub
  // takes none of its spaces over.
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

  // #5029: a refusal without a proof that checks leaves the laptop dark,
  // so the hub takes its space over.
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

  // #5029: a laptop refused for its version within its planned restart's
  // window proves its key, which ends the window, so its end darkens
  // nothing.
  run aProvenRefusalEndsTheRestartWindowTest =
    init
      .then(reportsRisk("laptop", true))
      .then(announcesRestart("laptop"))
      .then(restarts("laptop"))
      .then(refused("laptop", true))
      .expect(hub.restart.get("laptop") == NoRestart and invariants)
      .then(restartWindowEnds("laptop"))
      .fail()

  // #5169: a laptop at risk back only through proven refusals stops
  // sending them, which takes it dark again, though the hub restarted
  // between its refusals, so the hub takes its space over.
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

  // #5169: a laptop refused out of risk that stops sending refusals stays
  // silent, so the hub takes none of its spaces over.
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

  // #5169: a hub that restarts, or whose machine sleeps, after a laptop's
  // proven refusal heard no silence of it, so the laptop stays back until
  // the hub listens for a whole wait anew.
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
