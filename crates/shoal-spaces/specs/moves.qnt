
module moveSteps {
  type Here = Live | Record | Gone

  // Models `Waiting`, `move`.
  type MovePhase = NoMove | WaitingForTurn | Packing | Delivering | Settling | Delivered

  // Models `records::decide::Event`.
  type MoveEvent = PackageWritten | DestinationHas | ArrivalUnknown

  // Models `decide`.
  pure def afterEvent(p: MovePhase, e: MoveEvent): MovePhase = match e {
    | PackageWritten => if (p == Packing) Delivering else p
    | DestinationHas => if (p == Packing or p == Delivering or p == Settling) Delivered else p
    | ArrivalUnknown => if (p == Delivering) Settling else p
  }

  pure def holdsAgents(p: MovePhase): bool = p != NoMove and p != WaitingForTurn

  pure def mayHaveLeft(p: MovePhase): bool =
    p == Delivering or p == Settling or p == Delivered

  // Models `TicketOutcome`.
  type Ticket = Unsettled | Claimed | Fenced

  // Models `tickets::claimed`.
  pure def claimStands(t: Ticket): bool = t != Fenced

  // Models `tickets::settled`.
  pure def settleTicket(t: Ticket, holds: bool): (bool, Ticket) = match t {
    | Claimed => (true, Claimed)
    | Fenced => (false, Fenced)
    | Unsettled => if (holds) (true, Claimed) else (false, Fenced)
  }

  // Models `ImportState::Claiming`.
  type Import = NoImport | Claiming | Stood
}

module moves {
  import moveSteps.*

  pure val DESTINATION_HOLDS = false

  type State = {
    phase: MovePhase,
    claimed: bool,
    // Models `insert`.
    owner: int,
    source: Here,
    sourceRuns: bool,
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

  def mayEditSourceLabels: bool = m.source == Live and not(holdsAgents(m.phase))

  // Models `records::insert`, `records::wait`.
  action moveStarts(a: int, waits: bool): bool = all {
    m.phase == NoMove,
    m.source != Gone,
    m' = { ...m,
      phase: if (m.source == Record) Delivering else if (waits) WaitingForTurn else Packing,
      claimed: not(waits),
      owner: a,
    },
  }

  // Models `abandon_move`.
  action attemptFails(a: int): bool = all {
    m.phase != NoMove,
    m' = if (m.owner == a and not(mayHaveLeft(m.phase))) staysHere else m,
  }

  // Models `start_moves_after_turns`, `take_waiting`.
  action turnEnds(a: int): bool = all {
    m.phase == WaitingForTurn,
    m' = if (m.owner == a) { ...m, phase: Packing, claimed: true } else m,
  }

  // Models `export_moving_space`.
  action packs = all {
    m.phase == Packing,
    m.claimed,
    m.source == Live,
    m' = { ...m, sourceRuns: false, phase: afterEvent(m.phase, PackageWritten) },
  }

  // Models `deliver_package`.
  action delivers = all {
    m.phase == Delivering,
    m.claimed,
    not(m.sent),
    m' = { ...m, sent: true },
  }

  // Models `ImportedMove::Arrived`.
  action hearsArrived = all {
    m.phase == Delivering,
    m.claimed,
    m.claim == Stood or m.destination == Live,
    m' = { ...m, phase: afterEvent(m.phase, DestinationHas) },
  }

  // Models `ImportedMove::Refused`.
  action hearsRefused = all {
    m.phase == Delivering,
    m.claimed,
    m.sent,
    m.destination == Gone,
    m.claim == NoImport,
    not(m.ticket == Claimed),
    m' = { ...staysHere, sent: false },
  }

  // Models `records::settling`.
  action hearsNothing = all {
    m.phase == Delivering,
    m.claimed,
    m' = { ...m, phase: afterEvent(m.phase, ArrivalUnknown) },
  }

  // Models `settle_move`.
  action settles = all {
    m.phase == Settling,
    m.claimed,
    val settled = settleTicket(m.ticket, DESTINATION_HOLDS)
    m' = if (settled._1) { ...m, phase: Delivered, ticket: settled._2 }
      else { ...staysHere, ticket: settled._2 },
  }

  // Models `end_moved_space`.
  action sourceEnds = all {
    m.phase == Delivered,
    m.claimed,
    m' = { ...m, phase: NoMove, claimed: false, source: Gone, sourceRuns: false },
  }

  // Models `stays_here`.
  def staysHere: State = { ...m,
    phase: NoMove, claimed: false,
    sourceRuns: m.source == Live,
  }

  action claimReleased = all {
    m.claimed,
    m' = { ...m, claimed: false },
  }

  // Models `finish_interrupted_moves`, `finish_from`.
  def maySweep: bool = not(m.claimed) and holdsAgents(m.phase)

  action sweeps = all {
    maySweep,
    m' = { ...m,
      claimed: true,
      phase: afterEvent(m.phase, ArrivalUnknown),
    },
  }

  // Models `settle_record_moves`.
  def mayRestoreSource: bool = m.source == Record and m.phase == NoMove

  action sourceRestores = all {
    mayRestoreSource,
    m' = { ...m, source: Live, sourceRuns: true },
  }

  // Models `settle_record_moves`.
  action sourceRestoreSettles = all {
    m.source == Record,
    m.phase == Settling,
    not(m.claimed),
    val settled = settleTicket(m.ticket, DESTINATION_HOLDS)
    m' = if (settled._1) { ...m, phase: NoMove, source: Gone, ticket: settled._2 }
      else { ...m, phase: NoMove, ticket: settled._2 },
  }

  // Models `record_import`.
  action destinationRecords = all {
    m.sent,
    m.destination == Gone,
    m.claim == NoImport,
    m' = { ...m, destination: Record, claim: Claiming },
  }

  // Models `record_import`, `claim_moved`.
  action destinationClaims(answered: bool): bool = all {
    m.claim == Claiming,
    m' = if (not(claimStands(m.ticket))) {
        if (answered) { ...m, destination: Gone, claim: NoImport } else m
      } else { ...m, ticket: Claimed, claim: if (answered) Stood else Claiming },
  }

  // Models `import_space`.
  action destinationOpens = all {
    m.destination == Record,
    m.claim == Stood,
    m' = { ...m, destination: Live, claim: NoImport, destinationRuns: true },
  }

  // Models `settle_record_moves`.
  def mayRestoreDestination: bool = m.destination == Record and m.claim != Claiming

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

  val neverRunsOnBoth = not(m.sourceRuns and m.destinationRuns)

  val neverLost = m.source != Gone or m.destination != Gone

  val endsOnlyOnceClaimed = and {
    m.source == Gone implies m.ticket == Claimed,
    m.destination == Live implies m.ticket == Claimed,
  }

  val agentsStayStoppedWhileMoving = holdsAgents(m.phase) and m.phase != Packing
    implies not(m.sourceRuns)

  val invariants = and {
    neverRunsOnBoth,
    neverLost,
    endsOnlyOnceClaimed,
    agentsStayStoppedWhileMoving,
  }

  run aFailedAttemptLeavesAnotherMoveTest =
    init
      .then(moveStarts(1, false))
      .then(attemptFails(2))
      .expect(m.phase == Packing and m.owner == 1)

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

  run theSweepLeavesAMoveItsClaimCarriesTest =
    init
      .then(moveStarts(1, false))
      .then(packs)
      .then(delivers)
      .expect(not(maySweep))
      .then(claimReleased)
      .then(sweeps)
      .expect(m.phase == Settling and m.claimed)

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
