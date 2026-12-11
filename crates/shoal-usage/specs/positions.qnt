module positions {
  type Stage = Reading | Ended | Finished

  type Position = { exists: bool, execution: int, stage: Stage }

  type Taking = { active: bool, execution: int, finishes: bool }

  type Cause = TurnEnded | Exited | Started

  pure val EXECUTIONS = 3
  pure val NONE: Position = { exists: false, execution: 0, stage: Reading }
  pure val IDLE: Taking = { active: false, execution: 0, finishes: false }

  var runs: int
  var reported: bool
  var started: int
  var position: Position
  var reading: Taking

  pure def afterReport(previous: Position, execution: int): Position =
    if (previous.exists and previous.execution == execution) previous
    else { exists: true, execution: execution, stage: Reading }

  pure def afterEnd(execution: int): Position =
    { exists: true, execution: execution, stage: Ended }

  pure def standing(p: Position, recorded: bool): Stage =
    if (p.stage != Reading) p.stage
    else if (recorded) Reading
    else Ended

  pure def finishes(stage: Stage): bool = stage != Reading

  pure def superseded(previous: Position, execution: int, finished: bool): bool =
    finished and previous.exists and previous.execution != execution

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

  action start = all {
    runs == 0,
    started < EXECUTIONS,
    runs' = started + 1,
    started' = started + 1,
    reported' = false,
    position' = position,
    reading' = reading,
  }

  action report = all {
    runs != 0,
    not(reported),
    position' = afterReport(position, runs),
    reported' = true,
    runs' = runs,
    started' = started,
    reading' = reading,
  }

  action end = all {
    runs != 0,
    position' = if (reported) afterEnd(runs) else position,
    runs' = 0,
    reported' = false,
    started' = started,
    reading' = reading,
  }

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

  val runningStaysRead =
    (runs != 0 and reported) implies
      (position.execution == runs and position.stage == Reading)

  val endedNamesNoRunningAgent =
    position.stage != Reading implies position.execution != runs

  val invariants = all {
    runningStaysRead,
    endedNamesNoRunningAgent,
  }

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
