// The usage position of one agent session, as docs/design/usage.md (When
// sessions are read) describes it: the agents that run the session, their
// reports of it and their ends, and the readings that take it, each of
// which decides at its start and records at its commit, with daemon
// restarts between them. Each action stands for a decision of
// `crates/shoal-usage/src/positions.rs` or `plan.rs`, which
// `src/specs/positions.rs` replays.
module positions {
  type Stage = Reading | Ended | Finished

  // What the store keeps of the session, once an agent reported it.
  type Position = { exists: bool, execution: int, stage: Stage }

  // A reading under way: the execution it reads for, and whether it
  // finishes the session.
  type Taking = { active: bool, execution: int, finishes: bool }

  // What asks for a reading.
  type Cause = TurnEnded | Exited | Started

  pure val EXECUTIONS = 3
  pure val NONE: Position = { exists: false, execution: 0, stage: Reading }
  pure val IDLE: Taking = { active: false, execution: 0, finishes: false }

  // The execution that runs the session, whose record the store keeps; 0
  // while none does.
  var runs: int
  // Whether that execution reported the session yet. It writes responses
  // only once it did.
  var reported: bool
  // The executions started so far.
  var started: int
  var position: Position
  var reading: Taking

  // `Position::after_report`: an execution that reports the session takes
  // it over, keeping what the readings recorded.
  pure def afterReport(previous: Position, execution: int): Position =
    if (previous.exists and previous.execution == execution) previous
    else { exists: true, execution: execution, stage: Reading }

  // `Position::after_end`.
  pure def afterEnd(execution: int): Position =
    { exists: true, execution: execution, stage: Ended }

  // `plan::standing`: where the agent of the session stands.
  pure def standing(p: Position, recorded: bool): Stage =
    if (p.stage != Reading) p.stage
    else if (recorded) Reading
    else Ended

  // `plan::step`, for a session with bytes to read: whether a reading
  // that takes it finishes it. A running agent's session is read but never
  // finished; an ended one's is finished, again where it holds more.
  pure def finishes(stage: Stage): bool = stage != Reading

  // `Position::superseded`: a finishing reading of another execution than
  // the one the store names comes too late.
  pure def superseded(previous: Position, execution: int, finished: bool): bool =
    finished and previous.exists and previous.execution != execution

  // `Position::after_reading`: what a reading that did not come too late
  // leaves. Another execution that took the session over meanwhile keeps
  // it, as an end recorded meanwhile does.
  pure def afterReading(previous: Position, execution: int, finished: bool): Position =
    if (previous.exists and previous.execution != execution) previous
    else if (finished) { exists: true, execution: execution, stage: Finished }
    else if (previous.stage == Ended) previous
    else { exists: true, execution: execution, stage: Reading }

  action init = all {
    runs' = 0,
    reported' = false,
    started' = 0,
    position' = NONE,
    reading' = IDLE,
  }

  // An agent starts the session, or resumes it.
  action start = all {
    runs == 0,
    started < EXECUTIONS,
    runs' = started + 1,
    started' = started + 1,
    reported' = false,
    position' = position,
    reading' = reading,
  }

  // Its hook reports the session, in the transaction that records it.
  action report = all {
    runs != 0,
    not(reported),
    position' = afterReport(position, runs),
    reported' = true,
    runs' = runs,
    started' = started,
    reading' = reading,
  }

  // The agent ends: its end forgets its execution's record and, once it
  // reported the session, records the end in the same transaction.
  action end = all {
    runs != 0,
    position' = if (reported) afterEnd(runs) else position,
    runs' = 0,
    reported' = false,
    started' = started,
    reading' = reading,
  }

  // A reading starts: it reads where the agent stands, and decides whether
  // it finishes the session.
  action beginReading = {
    nondet cause = Set(TurnEnded, Exited, Started).oneOf()
    val stage = standing(position, runs == position.execution)
    all {
      position.exists,
      not(reading.active),
      reading' = { active: true, execution: position.execution, finishes: finishes(stage) },
      runs' = runs,
      reported' = reported,
      started' = started,
      position' = position,
    }
  }

  // The reading records its responses and where it ended, unless it came
  // too late, which forgets it.
  action commitReading = all {
    reading.active,
    position' =
      if (superseded(position, reading.execution, reading.finishes)) position
      else afterReading(position, reading.execution, reading.finishes),
    reading' = IDLE,
    runs' = runs,
    reported' = reported,
    started' = started,
  }

  // The daemon restarts: a reading under way is lost, and what the store
  // keeps stays.
  action restart = all {
    reading.active,
    reading' = IDLE,
    runs' = runs,
    reported' = reported,
    started' = started,
    position' = position,
  }

  action step = any {
    start,
    report,
    end,
    beginReading,
    commitReading,
    restart,
  }

  // The session of an agent that reported it stays the one the store
  // reads for it, and no reading finishes it.
  val runningStaysRead =
    (runs != 0 and reported) implies
      (position.execution == runs and position.stage == Reading)

  // An ended or finished session names no execution that runs.
  val endedNamesNoRunningAgent =
    position.stage != Reading implies position.execution != runs

  val invariants = all {
    runningStaysRead,
    endedNamesNoRunningAgent,
  }

  // An agent resumes the session while a reading that finishes it for the
  // agent that ended is under way: the reading comes too late.
  run resumeDuringFinishTest =
    init
      .then(start)
      .then(report)
      .then(end)
      .then(beginReading)
      .then(start)
      .then(report)
      .then(commitReading)
      .expect(position == { exists: true, execution: 2, stage: Reading })

  // An agent ends while a reading that keeps its session open is under
  // way: the end stays for the next reading, which finishes the session.
  run endDuringReadingTest =
    init
      .then(start)
      .then(report)
      .then(beginReading)
      .then(end)
      .then(commitReading)
      .then(beginReading)
      .then(commitReading)
      .expect(position == { exists: true, execution: 1, stage: Finished })
}
