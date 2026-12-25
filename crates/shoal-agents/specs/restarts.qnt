// The actions model `restarts/{decide,record}.rs`, `executions/decide.rs`,
// `execution_recovery.rs`, `control/restart.rs`, `control/restart/renewal.rs`
// and `saved_agents/rows` in `crates/shoal-agents/src`.
module restarts {
  import executions as X from "./executions"

  // Models `RestartState`.
  type Step = NoRestart | Waiting | Begun | Settled | Renewing | Resumed

  type Held = Running | Pausing | Paused | Resuming | RunningAgain | Out | RestoreFailed

  type Fresh = NoFresh | FreshStarts | FreshRegistered | FreshRuns | FreshFailed

  type Outcome = Pending | Ran | Failed

  type Saved = NoSaved | SavedStopping | SavedStopped | SavedLast

  type State = {
    stage: Step,
    inPlace: bool,
    // Models `Event::Starts`.
    startRecorded: bool,
    starts: int,
    outcome: Outcome,
    old: Held,
    fresh: Fresh,
    saved: Saved,
    paused: bool,
    stopAsked: bool,
  }

  var r: State

  action init = all {
    X::init,
    r' = {
      stage: NoRestart,
      inPlace: false,
      startRecorded: false,
      starts: 0,
      outcome: Pending,
      old: Running,
      fresh: NoFresh,
      saved: NoSaved,
      paused: false,
      stopAsked: false,
    },
  }

  val runsConnected = X::connected and X::wrapper == X::Runs and r.old == Running

  // Models `record::request`.
  action beginAt(place: bool): bool = all {
    r.stage == NoRestart,
    r.outcome == Pending,
    runsConnected,
    X::phase == X::Running,
    X::unchanged,
    r' = { ...r, stage: Begun, inPlace: place },
  }

  action begin = {
    nondet place = Set(true, false).oneOf()
    beginAt(place)
  }

  // Models `deferred.rs`.
  action beginAgain = all {
    r.stage == Waiting,
    runsConnected,
    X::phase == X::Running,
    X::unchanged,
    r' = { ...r, stage: Begun },
  }

  // Models `save_restart_handoff`.
  action saveHandoff = all {
    r.stage == Begun,
    runsConnected,
    r.saved == NoSaved,
    X::unchanged,
    r' = { ...r, saved: SavedStopping },
  }

  // Models `stop_for_restart`.
  action deliver = all {
    r.stage == Begun,
    runsConnected,
    r.saved == SavedStopping,
    X::unchanged,
    r' = { ...r, old: Pausing },
  }

  // Models `save_paused_agent`.
  action pause = all {
    r.old == Pausing,
    X::pauses,
    r' = { ...r, old: Paused, saved: SavedStopped, paused: true },
  }

  action pauseUnheard = all {
    r.old == Pausing,
    not(X::connected),
    X::unchanged,
    r' = { ...r, old: Paused, paused: true },
  }

  // Models `Event::Settle`, `interrupted`.
  action settle = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Begun,
    X::unchanged,
    r' = { ...r, stage: Settled },
  }

  // Models `Event::Resume`.
  action resumeInPlace = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Settled,
    r.inPlace,
    X::unchanged,
    r' = { ...r, stage: Resumed },
  }

  action deliverResume = all {
    r.old == Paused,
    r.stage == Resumed,
    r.inPlace,
    X::resumes,
    r' = { ...r, old: Resuming },
  }

  // Models `record_child`, `Event::Started`.
  action oldStartsAgent = all {
    X::connected,
    r.old == Resuming,
    X::unchanged,
    r' = {
      ...r,
      old: RunningAgain,
      saved: NoSaved,
      paused: false,
      stage: if (r.stage == Resumed) NoRestart else r.stage,
      outcome: if (r.stage == Resumed) Ran else r.outcome,
    },
  }

  // Models `exit::exit`.
  action oldFailsRestore = all {
    X::connected,
    r.old == Resuming,
    X::commandExits,
    r' = { ...r, old: RestoreFailed },
  }

  // Models `Event::HandOver`.
  action handOver = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Settled,
    not(r.inPlace),
    X::commandExits,
    r' = { ...r, stage: Renewing, old: Out },
  }

  // Models `waiting::cancelled`.
  action pausedFinishes = all {
    X::connected,
    r.old == Paused,
    X::stopRecorded or r.stage == NoRestart or r.stage == Waiting,
    X::commandExits,
    r' = { ...r, old: Out },
  }

  action agentExits = all {
    r.old == Running or r.old == RunningAgain,
    X::wrapper == X::Runs,
    X::commandExits,
    r' = { ...r, old: Out },
  }

  // Models `request_stop`, `record::cancel`.
  action stopRequested = all {
    X::requestStop,
    val cancels = r.stage != NoRestart and r.stage != Waiting
    r' = {
      ...r,
      stopAsked: true,
      stage: if (cancels) NoRestart else r.stage,
      outcome: if (cancels) Failed else r.outcome,
    },
  }

  // Models `Phase::listens`.
  action stopDelivered = all {
    r.old == Running or r.old == RunningAgain,
    X::deliverStop,
    r' = r,
  }

  // Models `save_paused_agent`.
  action pauseForStop = all {
    r.old == Running or r.old == RunningAgain,
    X::wrapper == X::StopsCommand,
    X::pauses,
    r' = { ...r, old: Paused, saved: SavedStopped, paused: true },
  }

  // Models `cancel_renewals`.
  action stopCancelsRenewal = all {
    r.stage == Renewing,
    r.fresh == NoFresh,
    X::phase == X::Gone or X::phase == X::Unknown,
    X::unchanged,
    r' = { ...r, stage: NoRestart, outcome: Failed, stopAsked: true },
  }

  // Models `keep_stopped_as_last_sessions`.
  action keepAsLastSession = all {
    r.stopAsked,
    X::phase == X::Gone,
    r.saved == SavedStopping or r.saved == SavedStopped,
    r.stage != Renewing,
    r.fresh == NoFresh or r.fresh == FreshFailed,
    X::unchanged,
    r' = { ...r, saved: SavedLast },
  }

  action stopCrossesExit = all { X::stopCrossesExit, r' = r }

  action reportExit = all { X::reportExit, r' = r }

  action stopSurvivors = all { X::stopSurvivors, r' = r }

  action verify = all { X::verify, r' = r }

  // Models `record_execution_end`, `execution_ended`, `end_agent_session`.
  action complete = all {
    X::complete,
    val ending = r.stage == Begun or r.stage == Settled or r.stage == Resumed
    val discards = (r.stage == Begun or r.stage == Settled) and not(X::connectionStop)
    val exited = not(X::connectionStop) and r.old != RestoreFailed
    r' = {
      ...r,
      stage: if (ending) NoRestart else r.stage,
      outcome: if (ending) Failed else r.outcome,
      saved: if (exited) SavedLast else if (discards) NoSaved else r.saved,
    },
  }

  action daemonRestarts = all { X::daemonRestarts, r' = r }

  // Models `await_agent_restore`, `record::reattached`.
  action reattachWaiting = all {
    r.old == Paused,
    X::reattachPaused,
    val fresh = r.stage == NoRestart or r.stage == Waiting
    r' = {
      ...r,
      saved: if (r.saved == SavedStopping) SavedStopped else r.saved,
      stage: if (r.stage == Resumed) Settled else if (fresh) Begun else r.stage,
      inPlace: if (fresh) false else r.inPlace,
    },
  }

  // Models `discard_undelivered_stop`, `record::undelivered`.
  action reattachRunning = all {
    r.old == Running or r.old == RunningAgain or r.old == Out or r.old == RestoreFailed,
    X::reattach,
    val resumed = r.stage == Resumed and r.old == RunningAgain
    r' = {
      ...r,
      saved: if (r.saved == SavedStopping) NoSaved else r.saved,
      stage: if (r.stage == Begun) Waiting else if (resumed) NoRestart else r.stage,
      outcome: if (resumed) Ran else r.outcome,
    },
  }

  // Models `forget_stopped_agent`, `record::wrapper_lost`.
  action wrapperLost = all {
    X::wrapperLost,
    val ends = r.stage != NoRestart and r.stage != Waiting
    r' = {
      ...r,
      old: Out,
      saved: if (r.saved == NoSaved) SavedStopped else r.saved,
      stage: if (ends) NoRestart else r.stage,
      outcome: if (ends) Failed else r.outcome,
    },
  }

  // Models `restart_in_new_wrapper`, `continue_interrupted_renewals`.
  action startFresh = all {
    r.stage == Renewing,
    X::phase == X::Gone,
    not(r.startRecorded),
    X::unchanged,
    r' = { ...r, startRecorded: true, starts: r.starts + 1, fresh: FreshStarts },
  }

  // Models `record::registered`.
  action freshRegisters = all {
    r.fresh == FreshStarts,
    r.stage == Renewing,
    X::unchanged,
    r' = { ...r, stage: Resumed, fresh: FreshRegistered },
  }

  // Models `record_child`.
  action freshStartsAgent = all {
    r.fresh == FreshRegistered,
    r.stage == Resumed,
    X::unchanged,
    r' = {
      ...r,
      stage: NoRestart,
      fresh: FreshRuns,
      outcome: Ran,
      saved: NoSaved,
      paused: false,
    },
  }

  action freshFails = all {
    r.fresh == FreshStarts,
    r.stage == Renewing,
    X::unchanged,
    r' = { ...r, stage: NoRestart, fresh: FreshFailed, outcome: Failed },
  }

  action step = any {
    begin,
    beginAgain,
    saveHandoff,
    deliver,
    pause,
    pauseUnheard,
    settle,
    resumeInPlace,
    deliverResume,
    oldStartsAgent,
    oldFailsRestore,
    handOver,
    pausedFinishes,
    agentExits,
    stopRequested,
    stopDelivered,
    pauseForStop,
    stopCancelsRenewal,
    keepAsLastSession,
    stopCrossesExit,
    reportExit,
    stopSurvivors,
    verify,
    complete,
    daemonRestarts,
    reattachWaiting,
    reattachRunning,
    wrapperLost,
    startFresh,
    freshRegisters,
    freshStartsAgent,
    freshFails,
  }

  val oneNewWrapper = r.starts <= 1

  val oldRunsAgent = (X::wrapper == X::Runs or X::wrapper == X::StopsCommand)
    and (r.old == Running or r.old == Resuming or r.old == RunningAgain)

  val freshRunsAgent = r.fresh == FreshRegistered or r.fresh == FreshRuns

  val oneRunningAgent = not(oldRunsAgent and freshRunsAgent)

  val placeKept = and {
    r.fresh != NoFresh implies not(r.inPlace),
    r.old == RunningAgain implies r.inPlace,
  }

  val stoppedByAWrapper = (r.stage == Begun or r.stage == Settled) implies X::phase != X::Gone

  val savedBeforeTheStop = r.old == Pausing implies r.saved != NoSaved

  val waitingAgentsSavedStopped = (X::connected and r.old == Paused)
    implies r.saved == SavedStopped

  val stoppedAgentsKept = r.paused implies r.saved != NoSaved

  val ownExitsKeepALastSession = (X::ended == X::Exited and not(r.paused))
    implies r.saved == SavedLast

  val noRecordBesideTheAgent =
    ((X::wrapper == X::Runs and r.old == RunningAgain) or r.fresh == FreshRuns)
      implies r.saved == NoSaved

  val invariants = X::invariants and oneNewWrapper and oneRunningAgent and placeKept
    and stoppedByAWrapper and savedBeforeTheStop and waitingAgentsSavedStopped
    and stoppedAgentsKept and ownExitsKeepALastSession and noRecordBesideTheAgent

  run aRestartBeforeSettlingContinuesFromTheRecordTest =
    init
      .then(beginAt(true))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(daemonRestarts)
      .then(reattachWaiting)
      .then(all { assert(r.stage == Begun and r.inPlace), settle })
      .then(resumeInPlace)
      .then(deliverResume)
      .then(oldStartsAgent)
      .expect(r.outcome == Ran and r.saved == NoSaved and invariants)

  run aResumeThatNeverArrivedSettlesAgainTest =
    init
      .then(beginAt(true))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(resumeInPlace)
      .then(daemonRestarts)
      .then(reattachWaiting)
      .then(all { assert(r.stage == Settled and r.inPlace), resumeInPlace })
      .then(deliverResume)
      .then(oldStartsAgent)
      .expect(r.outcome == Ran and invariants)

  run aRestartAfterTheHandOverStartsTheNewWrapperOnceTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(handOver)
      .then(daemonRestarts)
      .then(reattachRunning)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .then(all { assert(X::ended == X::Stopped and r.saved == SavedStopped), startFresh })
      .then(all { assert(r.startRecorded), freshRegisters })
      .then(freshStartsAgent)
      .expect(r.outcome == Ran and r.starts == 1 and r.saved == NoSaved and invariants)

  run aStopThatNeverArrivedLetsTheRestartBeginAgainTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(daemonRestarts)
      .then(reattachRunning)
      .then(all { assert(r.stage == Waiting and r.saved == NoSaved), beginAgain })
      .expect(r.stage == Begun and invariants)

  run aRestartStopThatCrossesTheExitKeepsALastSessionTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(agentExits)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(r.outcome == Failed and r.saved == SavedLast and invariants)

  run aStopDuringARestartKeepsALastSessionTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(stopRequested)
      .then(pausedFinishes)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .then(all { assert(X::ended == X::Stopped), keepAsLastSession })
      .expect(r.outcome == Failed and r.saved == SavedLast and invariants)

  run aPauseNoDaemonHeardSavesTheAgentAsStoppedTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(deliver)
      .then(daemonRestarts)
      .then(pauseUnheard)
      .then(reattachWaiting)
      .then(all { assert(r.saved == SavedStopped), settle })
      .then(handOver)
      .then(daemonRestarts)
      .then(reattachRunning)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .then(all { assert(r.saved == SavedStopped), startFresh })
      .then(freshRegisters)
      .then(freshStartsAgent)
      .expect(r.outcome == Ran and invariants)

  run aFailedNewWrapperLeavesTheRecordTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(handOver)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .then(startFresh)
      .then(freshFails)
      .expect(r.outcome == Failed and r.saved == SavedStopped and invariants)
}
