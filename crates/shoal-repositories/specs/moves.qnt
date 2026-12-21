// Models `moves/decide.rs`.
module moves {
  type Source = SourceInPlace | SourceGone

  type Destination =
    | NoDestination
    | Reserved
    | PartlyCopied
    | Copied
    | Renamed

  type Step = Moving | RollingBack | Switched

  type Recorded = NoMove | MoveAt(Step)

  type Records = AtSource | AtDestination

  type Flight =
    | Idle
    // Models `move_directory`.
    | Copying
    | RemovingDestination
    | Settling

  type State = {
    source: Source,
    destination: Destination,
    recorded: Recorded,
    records: Records,
    reserved: bool,
    flight: Flight,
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

  // Models `found`.
  pure def sourceFound(s: State): bool = s.source == SourceInPlace
  pure def renamedFound(s: State): bool = s.destination == Renamed
  pure def reservedFound(s: State): bool =
    s.destination == Reserved or s.destination == PartlyCopied or s.destination == Copied

  pure def wholeAtSource(s: State): bool = s.source == SourceInPlace
  pure def wholeAtDestination(s: State): bool =
    s.destination == Copied or s.destination == Renamed

  // Models `record_move`.
  action begin = all {
    st.recorded == NoMove,
    st.records == AtSource,
    st.flight == Idle,
    st.source == SourceInPlace,
    st.destination == NoDestination,
    st' = { ...st, destination: Reserved, recorded: MoveAt(Moving), reserved: true, flight: Copying },
  }

  // Models `move_directory`.
  action copyProgresses = all {
    st.flight == Copying,
    st.source == SourceInPlace,
    st.destination == Reserved or st.destination == PartlyCopied,
    st' = { ...st, destination: PartlyCopied },
  }

  // Models `move_directory`.
  action copyEnds = all {
    st.flight == Copying,
    st.source == SourceInPlace,
    st.destination == Reserved or st.destination == PartlyCopied,
    st' = { ...st, destination: Copied },
  }

  // Models `move_directory`.
  action renames = all {
    st.flight == Copying,
    st.source == SourceInPlace,
    st.destination == Reserved,
    st' = { ...st, source: SourceGone, destination: Renamed },
  }

  // Models the `Moved` event.
  action moved = all {
    st.flight == Copying,
    st.recorded == MoveAt(Moving),
    wholeAtDestination(st),
    st' = { ...st, recorded: MoveAt(Switched), records: AtDestination, flight: Idle },
  }

  action copyFails = all {
    st.flight == Copying,
    st' = { ...st, flight: Idle },
  }

  // Models the `Found` event, one action per decision that goes on. Where
  // none applies, `decide` refuses and the move stays as it was.

  action foundRollsBack = all {
    st.flight == Idle,
    st.recorded == MoveAt(Moving),
    sourceFound(st),
    st' = { ...st, recorded: MoveAt(RollingBack), flight: RemovingDestination },
  }

  action foundSwitches = all {
    st.flight == Idle,
    st.recorded == MoveAt(Moving),
    not(sourceFound(st)),
    renamedFound(st),
    st' = { ...st, recorded: MoveAt(Switched), records: AtDestination, flight: Settling },
  }

  action foundRollbackGoesOn = all {
    st.flight == Idle,
    st.recorded == MoveAt(RollingBack),
    sourceFound(st),
    st' = { ...st, flight: RemovingDestination },
  }

  action foundSettles = all {
    st.flight == Idle,
    st.recorded == MoveAt(Switched),
    renamedFound(st) or reservedFound(st),
    st' = { ...st, flight: Settling },
  }

  action found = any { foundRollsBack, foundSwitches, foundRollbackGoesOn, foundSettles }

  val resumeGoesOn = match st.recorded {
    | NoMove => false
    | MoveAt(step) => match step {
      | Moving => sourceFound(st) or renamedFound(st)
      | RollingBack => sourceFound(st)
      | Switched => renamedFound(st) or reservedFound(st)
    }
  }

  // Models `remove_recorded` after `ensure_still_due`.
  action destinationRemoved = all {
    st.flight == RemovingDestination,
    sourceFound(st),
    st' = { ...st,
      destination: if (reservedFound(st)) NoDestination else st.destination,
      lostByMove: st.lostByMove
        or (st.destination == Copied and not(wholeAtSource(st))),
    },
  }

  // Models `settle`.
  action sourceRemoved = all {
    st.flight == Settling,
    renamedFound(st) or reservedFound(st),
    st' = { ...st,
      source: SourceGone,
      lostByMove: st.lostByMove or (wholeAtSource(st) and not(wholeAtDestination(st))),
    },
  }

  action stepNoLongerDue = all {
    or {
      st.flight == RemovingDestination and not(sourceFound(st)),
      st.flight == Settling and not(renamedFound(st) or reservedFound(st)),
    },
    st' = { ...st, flight: Idle },
  }

  // Models the `StepEnded` event.
  action stepEnds = all {
    st.flight == RemovingDestination or st.flight == Settling,
    st' = { ...st, recorded: NoMove, reserved: false, flight: Idle },
  }

  action daemonCrashes = all {
    st.flight != Idle,
    st' = { ...st, flight: Idle },
  }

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

  val neverLosesTheOnlyCopy = not(st.lostByMove)

  val switchedPointsAtTheDestination =
    st.recorded == MoveAt(Switched) implies st.records == AtDestination

  val rollbackKeepsTheSource =
    st.recorded == MoveAt(RollingBack) implies st.records == AtSource

  val workspacesReservedWhileRecorded = st.reserved == (st.recorded != NoMove)

  val invariants = and {
    neverLosesTheOnlyCopy,
    switchedPointsAtTheDestination,
    rollbackKeepsTheSource,
    workspacesReservedWhileRecorded,
  }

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

  run aSwitchedMoveWithoutItsDestinationKeepsTheSourceTest =
    init
      .then(begin)
      .then(copyEnds)
      .then(moved)
      .then(destinationVanishes)
      .expect(not(resumeGoesOn) and st.source == SourceInPlace
        and st.recorded == MoveAt(Switched) and invariants)
}
