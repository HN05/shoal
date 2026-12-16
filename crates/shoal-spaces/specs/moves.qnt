// A move of a space between joined machines, as docs/design/moves.md
// describes it: the state each side records, the source's, the
// destination's and the hub's, and what a crash, a lost answer or a restore
// leaves of them. Each action names the code whose decision it models.

// The closed sets of the move's states and the decisions over them, which
// the spaces and machines specs import.
module moveSteps {
  // Where a space is on one machine: running, kept as a removal record, or
  // gone.
  type Here = Live | Record | Gone

  // How far the source's move got (`MovePhase`, whose `Waiting` this calls
  // `WaitingForTurn`, since the spaces spec's agents wait too); `NoMove`
  // stands for no operation of kind `move`.
  type MovePhase = NoMove | WaitingForTurn | Packing | Delivering | Settling | Delivered

  // What happens to the source's move (`records::decide::Event`).
  type MoveEvent = PackageWritten | DestinationHas | ArrivalUnknown

  // The move's next phase for `e` at `p`, or `p` itself when the decision
  // stays or refuses (`decide`).
  pure def afterEvent(p: MovePhase, e: MoveEvent): MovePhase = match e {
    | PackageWritten => if (p == Packing) Delivering else p
    | DestinationHas => if (p == Packing or p == Delivering or p == Settling) Delivered else p
    | ArrivalUnknown => if (p == Delivering) Settling else p
  }

  // Whether the agents of the spaces a move in `p` takes stay stopped here:
  // a move under way holds them, one that waits holds nothing yet.
  pure def holdsAgents(p: MovePhase): bool = p != NoMove and p != WaitingForTurn

  // Whether whatever reaches the destination may have arrived there.
  pure def mayHaveLeft(p: MovePhase): bool =
    p == Delivering or p == Settling or p == Delivered

  // The outcome of a move's ticket at the hub (`TicketOutcome`).
  type Ticket = Unsettled | Claimed | Fenced

  // A claim with the ticket stands unless the source settled the move
  // first (`tickets::claimed`).
  pure def claimStands(t: Ticket): bool = t != Fenced

  // Whether a settle finds that the destination has the space, and the
  // ticket it leaves (`tickets::settled`). A ticket no claim settled yet
  // reads whether the destination `holds` the space, claimed or owned.
  pure def settleTicket(t: Ticket, holds: bool): (bool, Ticket) = match t {
    | Claimed => (true, Claimed)
    | Fenced => (false, Fenced)
    | Unsettled => if (holds) (true, Claimed) else (false, Fenced)
  }

  // Where the destination's import of the record stands: none, claiming
  // at the hub (`ImportState::Claiming`), or claimed.
  type Import = NoImport | Claiming | Stood
}

module moves {
  import moveSteps.*

  // Only the move's claim gives the destination the space here, and that
  // claim settles its ticket, so a settle never finds it held otherwise.
  pure val DESTINATION_HOLDS = false

  type State = {
    // The source's move and whether a claim of the running daemon carries
    // its step: the move's worker, or a request that reads its package.
    phase: MovePhase,
    claimed: bool,
    // Which attempt recorded the move, of those that try to (`insert`).
    owner: int,
    source: Here,
    sourceRuns: bool,
    // Whether the package left for the destination.
    sent: bool,
    destination: Here,
    claim: Import,
    destinationRuns: bool,
    ticket: Ticket,
  }

  var m: State

  action init = all {
    m' = {
      phase: NoMove, claimed: false, owner: 0,
      source: Live, sourceRuns: true, sent: false,
      destination: Gone, claim: NoImport, destinationRuns: false,
      ticket: Unsettled,
    },
  }

  // ---- The source

  def mayEditSourceLabels: bool = m.source == Live and not(holdsAgents(m.phase))

  // Attempt `a` records the move, waiting for its agent's turn or under its
  // worker's claim at once; another move of the space refuses it
  // (`records::insert`, `records::wait`). A removed space's record moves in
  // one request, which delivers at once.
  action moveStarts(a: int, waits: bool): bool = all {
    m.phase == NoMove,
    m.source != Gone,
    m' = { ...m,
      phase: if (m.source == Record) Delivering else if (waits) WaitingForTurn else Packing,
      claimed: not(waits),
      owner: a,
    },
  }

  // An attempt that fails abandons only the move it recorded
  // (`abandon_move`), never another's.
  action attemptFails(a: int): bool = all {
    m.phase != NoMove,
    m' = if (m.owner == a and not(mayHaveLeft(m.phase))) staysHere else m,
  }

  // The agent's turn ends, and the move's worker takes the space
  // (`start_moves_after_turns`, `take_waiting`).
  action turnEnds(a: int): bool = all {
    m.phase == WaitingForTurn,
    m' = if (m.owner == a) { ...m, phase: Packing, claimed: true } else m,
  }

  // The worker stops the agents and writes the package
  // (`export_moving_space`).
  action packs = all {
    m.phase == Packing,
    m.claimed,
    m.source == Live,
    m' = { ...m, sourceRuns: false, phase: afterEvent(m.phase, PackageWritten) },
  }

  // The package streams to the destination (`deliver_package`).
  action delivers = all {
    m.phase == Delivering,
    m.claimed,
    not(m.sent),
    m' = { ...m, sent: true },
  }

  // The destination says it has the space (`ImportedMove::Arrived`).
  action hearsArrived = all {
    m.phase == Delivering,
    m.claimed,
    m.claim == Stood or m.destination == Live,
    m' = { ...m, phase: afterEvent(m.phase, DestinationHas) },
  }

  // The destination says it took none of it (`ImportedMove::Refused`),
  // which ends its stream, so nothing of the package arrives later.
  action hearsRefused = all {
    m.phase == Delivering,
    m.claimed,
    m.sent,
    m.destination == Gone,
    m.claim == NoImport,
    not(m.ticket == Claimed),
    m' = { ...staysHere, sent: false },
  }

  // Its answer never came, so whether it claimed the space is unknown
  // (`records::settling`).
  action hearsNothing = all {
    m.phase == Delivering,
    m.claimed,
    m' = { ...m, phase: afterEvent(m.phase, ArrivalUnknown) },
  }

  // The hub settles the move from the ticket's outcome (`settle_move`).
  action settles = all {
    m.phase == Settling,
    m.claimed,
    val settled = settleTicket(m.ticket, DESTINATION_HOLDS)
    m' = if (settled._1) { ...m, phase: Delivered, ticket: settled._2 }
      else { ...staysHere, ticket: settled._2 },
  }

  // The source ends the space here once the destination has it
  // (`end_moved_space`), or forgets the record it moved.
  action sourceEnds = all {
    m.phase == Delivered,
    m.claimed,
    m' = { ...m, phase: NoMove, claimed: false, source: Gone, sourceRuns: false },
  }

  // Nothing of the space is the destination's, so it stays here with its
  // agent's restore queued (`stays_here`).
  def staysHere: State = { ...m,
    phase: NoMove, claimed: false,
    sourceRuns: m.source == Live,
  }

  // The worker ends, or the daemon restarts and startup releases the
  // claims of its earlier run.
  action claimReleased = all {
    m.claimed,
    m' = { ...m, claimed: false },
  }

  // The daemon finishes a move no claim carries from its state
  // (`finish_interrupted_moves`, `finish_from`): a move that delivers
  // settles at the hub, whether or not its package left.
  def maySweep: bool = not(m.claimed) and holdsAgents(m.phase)

  action sweeps = all {
    maySweep,
    m' = { ...m,
      claimed: true,
      phase: afterEvent(m.phase, ArrivalUnknown),
    },
  }

  // A restore of the source's record opens it only once the move it went
  // on, if any, settled as kept (`settle_record_moves`).
  def mayRestoreSource: bool = m.source == Record and m.phase == NoMove

  action sourceRestores = all {
    mayRestoreSource,
    m' = { ...m, source: Live, sourceRuns: true },
  }

  // A restore of a record whose move settles asks the hub first, under the
  // record's claim (`settle_record_moves`).
  action sourceRestoreSettles = all {
    m.source == Record,
    m.phase == Settling,
    not(m.claimed),
    val settled = settleTicket(m.ticket, DESTINATION_HOLDS)
    m' = if (settled._1) { ...m, phase: NoMove, source: Gone, ticket: settled._2 }
      else { ...m, phase: NoMove, ticket: settled._2 },
  }

  // ---- The destination

  // The import records the space as removed and that it claims it, in one
  // transaction, before the claim (`record_import`).
  action destinationRecords = all {
    m.sent,
    m.destination == Gone,
    m.claim == NoImport,
    m' = { ...m, destination: Record, claim: Claiming },
  }

  // The hub takes or refuses the claim; its answer may not come back. A
  // refused claim forgets the record (`record_import`, `claim_moved`).
  action destinationClaims(answered: bool): bool = all {
    m.claim == Claiming,
    m' = if (not(claimStands(m.ticket))) {
        if (answered) { ...m, destination: Gone, claim: NoImport } else m
      } else { ...m, ticket: Claimed, claim: if (answered) Stood else Claiming },
  }

  // The import opens the space once its claim stood, and resumes its agent
  // (`import_space`).
  action destinationOpens = all {
    m.destination == Record,
    m.claim == Stood,
    m' = { ...m, destination: Live, claim: NoImport, destinationRuns: true },
  }

  // A restore of a record whose claim's answer never came claims the space
  // again first (`settle_record_moves`), which `destinationClaims` models.
  def mayRestoreDestination: bool = m.destination == Record and m.claim != Claiming

  // ---- Every event

  action step = {
    nondet a = Set(1, 2).oneOf()
    nondet flag = Set(true, false).oneOf()
    any {
      moveStarts(a, flag),
      attemptFails(a),
      turnEnds(a),
      packs,
      delivers,
      hearsArrived,
      hearsRefused,
      hearsNothing,
      settles,
      sourceEnds,
      claimReleased,
      sweeps,
      sourceRestores,
      sourceRestoreSettles,
      destinationRecords,
      destinationClaims(flag),
      destinationOpens,
    }
  }

  // ---- Rules that hold in every state

  // The space's agent never runs on both machines.
  val neverRunsOnBoth = not(m.sourceRuns and m.destinationRuns)

  // The space is never lost: one machine runs it or keeps its record.
  val neverLost = m.source != Gone or m.destination != Gone

  // The source ends the space only once the hub records the destination's
  // claim, and the destination opens it only then.
  val endsOnlyOnceClaimed = and {
    m.source == Gone implies m.ticket == Claimed,
    m.destination == Live implies m.ticket == Claimed,
  }

  // A move that holds the agents keeps them stopped here.
  val agentsStayStoppedWhileMoving = holdsAgents(m.phase) and m.phase != Packing
    implies not(m.sourceRuns)

  val invariants = and {
    neverRunsOnBoth,
    neverLost,
    endsOnlyOnceClaimed,
    agentsStayStoppedWhileMoving,
  }

  // ---- Scenarios: each finding of #3842 that the states rule out

  // #3272: an attempt that fails before it recorded anything abandons no
  // other attempt's move.
  run aFailedAttemptLeavesAnotherMoveTest =
    init
      .then(moveStarts(1, false))
      .then(attemptFails(2))
      .expect(m.phase == Packing and m.owner == 1)

  // #3313: the destination records the space before it claims it, and a
  // claim whose answer never came keeps the record, which a repeated claim
  // finds claimed.
  run aClaimWhoseAnswerNeverCameKeepsTheRecordTest =
    init
      .then(moveStarts(1, false))
      .then(packs)
      .then(delivers)
      .then(destinationRecords)
      .expect(m.destination == Record and m.claim == Claiming)
      .then(destinationClaims(false))
      .expect(m.destination == Record and m.ticket == Claimed and not(mayRestoreDestination))
      .then(hearsNothing)
      .then(settles)
      .then(sourceEnds)
      .then(destinationClaims(true))
      .then(destinationOpens)
      .expect(m.source == Gone and m.destination == Live and m.destinationRuns)

  // #3313: a source that settled first fences the ticket, so the claim that
  // comes later forgets the record and the space stays at its source.
  run aClaimAfterTheSettleFindsTheTicketFencedTest =
    init
      .then(moveStarts(1, false))
      .then(packs)
      .then(delivers)
      .then(destinationRecords)
      .then(hearsNothing)
      .then(settles)
      .then(destinationClaims(true))
      .expect(m.destination == Gone and m.source == Live and m.sourceRuns
        and m.ticket == Fenced)

  // #3393: while a claim carries the move's step, the sweep leaves it; a
  // restart releases the claim, and the sweep settles an import that may
  // have happened instead of starting over.
  run theSweepLeavesAMoveItsClaimCarriesTest =
    init
      .then(moveStarts(1, false))
      .then(packs)
      .then(delivers)
      .expect(not(maySweep))
      .then(claimReleased)
      .then(sweeps)
      .expect(m.phase == Settling and m.claimed)

  // #3423: a removed space's record whose arrival is unknown never opens
  // here before the hub settles it.
  run aRecordWhoseArrivalIsUnknownSettlesBeforeItsRestoreTest =
    init
      .then(all { m' = { ...m, source: Record, sourceRuns: false } })
      .then(moveStarts(1, false))
      .then(delivers)
      .then(destinationRecords)
      .then(destinationClaims(false))
      .then(hearsNothing)
      .then(claimReleased)
      .expect(not(mayRestoreSource))
      .then(sourceRestoreSettles)
      .expect(m.source == Gone and m.destination == Record and m.ticket == Claimed)

  run aRefusedMoveReleasesTheSourceLabelsTest =
    init
      .then(moveStarts(1, true))
      .expect(mayEditSourceLabels)
      .then(turnEnds(1))
      .expect(not(mayEditSourceLabels))
      .then(packs)
      .then(delivers)
      .expect(not(mayEditSourceLabels))
      .then(hearsRefused)
      .expect(mayEditSourceLabels)

  // A move that waits for its agent's turn holds nothing until then.
  run aWaitingMoveHoldsNothingTest =
    init
      .then(moveStarts(1, true))
      .expect(m.sourceRuns and not(maySweep))
      .then(turnEnds(2))
      .then(attemptFails(2))
      .expect(m.phase == WaitingForTurn and not(m.claimed))
      .then(turnEnds(1))
      .then(packs)
      .expect(not(m.sourceRuns) and m.claimed)
}
