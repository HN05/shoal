// A repository directory's move into another root, as its operation
// records it and its decisions in `moves/decide.rs` carry it on, across
// daemon crashes and directories that go missing underneath it.
// docs/design/repositories.md describes the move.
module moves {
  // ---- What is on disk

  // The source directory: the repository's own, which carries the source's
  // identity, or nothing there.
  type Source = SourceInPlace | SourceGone

  // The destination: nothing, the reserved directory as a copy fills it,
  // the source renamed there, or nothing left after a removal.
  type Destination =
    | NoDestination
    | Reserved
    | PartlyCopied
    | Copied
    | Renamed

  // ---- What the store records

  type Step = Moving | RollingBack | Switched

  type Recorded = NoMove | MoveAt(Step)

  // Where the repository's records point.
  type Records = AtSource | AtDestination

  // What a running daemon is doing for the move, which a crash forgets.
  type Flight =
    | Idle
    // `move_directory` runs: a copy or a rename.
    | Copying
    // The destination is being deleted, a rollback's step.
    | RemovingDestination
    // The source is being deleted and the worktrees reconnected.
    | Settling

  type State = {
    source: Source,
    destination: Destination,
    recorded: Recorded,
    records: Records,
    // Each workspace of the repository is reserved for the move.
    reserved: bool,
    flight: Flight,
    // Whether a step of the move deleted the only whole copy of the
    // repository's directory.
    lostByMove: bool,
  }

  var st: State

  action init = st' = {
    source: SourceInPlace,
    destination: NoDestination,
    recorded: NoMove,
    records: AtSource,
    reserved: false,
    flight: Idle,
    lostByMove: false,
  }

  // What `found` reads of the directories by their recorded identities.
  pure def sourceFound(s: State): bool = s.source == SourceInPlace
  pure def renamedFound(s: State): bool = s.destination == Renamed
  pure def reservedFound(s: State): bool =
    s.destination == Reserved or s.destination == PartlyCopied or s.destination == Copied

  pure def wholeAtSource(s: State): bool = s.source == SourceInPlace
  pure def wholeAtDestination(s: State): bool =
    s.destination == Copied or s.destination == Renamed

  // ---- The move's own steps, while the daemon runs

  // `record_move`: the destination is reserved and the move recorded,
  // with the workspaces reserved, before anything moves. The model moves
  // the directory once; a rolled-back move may start again.
  action begin = all {
    st.recorded == NoMove,
    st.records == AtSource,
    st.flight == Idle,
    st.source == SourceInPlace,
    st.destination == NoDestination,
    st' = { ...st, destination: Reserved, recorded: MoveAt(Moving), reserved: true, flight: Copying },
  }

  // `move_directory` copies part of the directory.
  action copyProgresses = all {
    st.flight == Copying,
    st.source == SourceInPlace,
    st.destination == Reserved or st.destination == PartlyCopied,
    st' = { ...st, destination: PartlyCopied },
  }

  // `move_directory` finishes a copy.
  action copyEnds = all {
    st.flight == Copying,
    st.source == SourceInPlace,
    st.destination == Reserved or st.destination == PartlyCopied,
    st' = { ...st, destination: Copied },
  }

  // `move_directory` renames the directory, on the same filesystem.
  action renames = all {
    st.flight == Copying,
    st.source == SourceInPlace,
    st.destination == Reserved,
    st' = { ...st, source: SourceGone, destination: Renamed },
  }

  // The `Moved` event: the directory arrived, so the records switch.
  action moved = all {
    st.flight == Copying,
    st.recorded == MoveAt(Moving),
    wholeAtDestination(st),
    st' = { ...st, recorded: MoveAt(Switched), records: AtDestination, flight: Idle },
  }

  // A copy that fails ends the attempt; `finish_move` decides from disk.
  action copyFails = all {
    st.flight == Copying,
    st' = { ...st, flight: Idle },
  }

  // ---- Resuming from what the directories hold (`finish_move`)

  // The `Found` event, decided as `decide` does: one action for each
  // decision that goes on. Where none applies, the decision refuses and
  // the move stays as it was, for a retry once the directory is back.

  // A moving move whose source is in place rolls back.
  action foundRollsBack = all {
    st.flight == Idle,
    st.recorded == MoveAt(Moving),
    sourceFound(st),
    st' = { ...st, recorded: MoveAt(RollingBack), flight: RemovingDestination },
  }

  // A moving move whose directory was renamed switches, then settles.
  action foundSwitches = all {
    st.flight == Idle,
    st.recorded == MoveAt(Moving),
    not(sourceFound(st)),
    renamedFound(st),
    st' = { ...st, recorded: MoveAt(Switched), records: AtDestination, flight: Settling },
  }

  // A rollback goes on only while the source is in place.
  action foundRollbackGoesOn = all {
    st.flight == Idle,
    st.recorded == MoveAt(RollingBack),
    sourceFound(st),
    st' = { ...st, flight: RemovingDestination },
  }

  // A switched move settles once its destination holds the directory.
  action foundSettles = all {
    st.flight == Idle,
    st.recorded == MoveAt(Switched),
    renamedFound(st) or reservedFound(st),
    st' = { ...st, flight: Settling },
  }

  action found = any { foundRollsBack, foundSwitches, foundRollbackGoesOn, foundSettles }

  // Whether a decision on what the directories hold goes on rather than
  // refuses.
  val resumeGoesOn = match st.recorded {
    | NoMove => false
    | MoveAt(step) => match step {
      | Moving => sourceFound(st) or renamedFound(st)
      | RollingBack => sourceFound(st)
      | Switched => renamedFound(st) or reservedFound(st)
    }
  }

  // `remove_recorded` deletes the destination only while it carries the
  // reserved identity: a renamed directory carries the source's. It first
  // checks that the decision still holds (`ensure_still_due`).
  action destinationRemoved = all {
    st.flight == RemovingDestination,
    sourceFound(st),
    st' = { ...st,
      destination: if (reservedFound(st)) NoDestination else st.destination,
      lostByMove: st.lostByMove
        or (st.destination == Copied and not(wholeAtSource(st))),
    },
  }

  // `settle` deletes the source while it carries its identity, once it
  // checked that the destination still holds the directory.
  action sourceRemoved = all {
    st.flight == Settling,
    renamedFound(st) or reservedFound(st),
    st' = { ...st,
      source: SourceGone,
      lostByMove: st.lostByMove or (wholeAtSource(st) and not(wholeAtDestination(st))),
    },
  }

  // A step whose decision no longer holds fails, leaving the move recorded.
  action stepNoLongerDue = all {
    or {
      st.flight == RemovingDestination and not(sourceFound(st)),
      st.flight == Settling and not(renamedFound(st) or reservedFound(st)),
    },
    st' = { ...st, flight: Idle },
  }

  // The `StepEnded` event: the move finishes and the workspaces return to
  // their states.
  action stepEnds = all {
    st.flight == RemovingDestination or st.flight == Settling,
    st' = { ...st, recorded: NoMove, reserved: false, flight: Idle },
  }

  // ---- What happens around it

  // The daemon stops: what it was doing is forgotten, the record stays.
  action daemonCrashes = all {
    st.flight != Idle,
    st' = { ...st, flight: Idle },
  }

  // A directory goes, as when its volume unmounts or someone deletes it.
  action sourceVanishes = all {
    st.source == SourceInPlace,
    st' = { ...st, source: SourceGone },
  }

  action destinationVanishes = all {
    st.destination != NoDestination,
    st' = { ...st, destination: NoDestination },
  }

  action step = any {
    begin,
    copyProgresses,
    copyEnds,
    renames,
    moved,
    copyFails,
    found,
    destinationRemoved,
    sourceRemoved,
    stepNoLongerDue,
    stepEnds,
    daemonCrashes,
    sourceVanishes,
    destinationVanishes,
  }

  // ---- Invariants

  // No step deletes the only whole copy of the directory.
  val neverLosesTheOnlyCopy = not(st.lostByMove)

  // The records name the destination exactly from the switch on, until the
  // move finishes.
  val switchedPointsAtTheDestination =
    st.recorded == MoveAt(Switched) implies st.records == AtDestination

  // A rollback never follows a switch: the records never return to the
  // source once they named the destination.
  val rollbackKeepsTheSource =
    st.recorded == MoveAt(RollingBack) implies st.records == AtSource

  // The workspaces are reserved exactly while a move is recorded.
  val workspacesReservedWhileRecorded = st.reserved == (st.recorded != NoMove)

  val invariants = and {
    neverLosesTheOnlyCopy,
    switchedPointsAtTheDestination,
    rollbackKeepsTheSource,
    workspacesReservedWhileRecorded,
  }

  // ---- Scenarios

  // A copy that finishes switches the records, then deletes the source.
  run aCopiedMoveSettlesTest =
    init
      .then(begin)
      .then(copyEnds)
      .then(moved)
      .then(found)
      .then(sourceRemoved)
      .then(stepEnds)
      .expect(st.recorded == NoMove and st.records == AtDestination
        and st.source == SourceGone and st.destination == Copied and invariants)

  // A crash during a copy rolls the move back from the source.
  run aCrashDuringACopyRollsBackTest =
    init
      .then(begin)
      .then(copyProgresses)
      .then(daemonCrashes)
      .then(found)
      .then(destinationRemoved)
      .then(stepEnds)
      .expect(st.recorded == NoMove and st.records == AtSource
        and st.source == SourceInPlace and st.destination == NoDestination and invariants)

  // A rename the daemon did not record finishes once it starts again.
  run aRenameFoundAfterACrashSettlesTest =
    init
      .then(begin)
      .then(renames)
      .then(daemonCrashes)
      .then(found)
      .expect(st.recorded == MoveAt(Switched) and st.records == AtDestination)
      .then(sourceRemoved)
      .then(stepEnds)
      .expect(st.destination == Renamed and invariants)

  // A rollback whose source went missing keeps the copy, which may be the
  // only one left.
  run aRollbackWithoutItsSourceKeepsTheCopyTest =
    init
      .then(begin)
      .then(copyEnds)
      .then(daemonCrashes)
      .then(found)
      .then(daemonCrashes)
      .then(sourceVanishes)
      .expect(not(resumeGoesOn) and st.recorded == MoveAt(RollingBack)
        and st.destination == Copied and invariants)

  // A switched move whose destination went missing keeps its source.
  run aSwitchedMoveWithoutItsDestinationKeepsTheSourceTest =
    init
      .then(begin)
      .then(copyEnds)
      .then(moved)
      .then(destinationVanishes)
      .expect(not(resumeGoesOn) and st.source == SourceInPlace
        and st.recorded == MoveAt(Switched) and invariants)
}
