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

  // Models `AgentRestart` without its permissions.
  type Options = { now: bool, clears: bool, prompts: bool, inPlace: bool }

  // Models `RestartBrief` in the saved agent.
  type Brief = { clears: bool, prompts: bool }

  type State = {
    stage: Step,
    turn: bool,
    asked: Options,
    brief: Brief,
    // Whether a restart settled on leaving the conversation behind.
    cleared: bool,
    promptOwed: bool,
    told: int,
    // Whether an agent went on from the conversation after `cleared`.
    replayed: bool,
    // Whether a restart that waits for the turn stopped one.
    cutShort: bool,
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

  pure val plain = { now: true, clears: false, prompts: false, inPlace: false }

  pure val noBrief = { clears: false, prompts: false }

  // Models `AgentRestart::brief`, `restarted_with`.
  pure def briefed(state: State): State = {
    val clears = state.asked.clears or state.brief.clears
    val prompts = state.asked.prompts or state.brief.prompts
    {
      ...state,
      brief: { clears: clears, prompts: prompts },
      cleared: state.cleared or clears,
      promptOwed: state.promptOwed or state.asked.prompts,
    }
  }

  // An agent starts from what was saved of it.
  pure def startsSaved(state: State): State = {
    ...state,
    told: if (state.brief.prompts) state.told + 1 else state.told,
    promptOwed: if (state.brief.prompts) false else state.promptOwed,
    replayed: state.replayed or (state.cleared and not(state.brief.clears)),
    brief: noBrief,
    saved: NoSaved,
    paused: false,
    turn: false,
  }

  action init = all {
    X::init,
    r' = {
      stage: NoRestart,
      turn: false,
      asked: plain,
      brief: noBrief,
      cleared: false,
      promptOwed: false,
      told: 0,
      replayed: false,
      cutShort: false,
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

  // Models `start_woken_turn`, which refuses a turn once a restart began.
  action turnStarts = all {
    runsConnected,
    X::phase == X::Running,
    r.stage == NoRestart or r.stage == Waiting,
    not(r.turn),
    X::unchanged,
    r' = { ...r, turn: true },
  }

  action turnEnds = all {
    r.old == Running,
    r.turn,
    X::unchanged,
    r' = { ...r, turn: false },
  }

  // Models `waits_for_turn`.
  def due(options: Options): bool = options.now or not(r.turn)

  // Models `record::request`.
  action beginAt(options: Options): bool = all {
    r.stage == NoRestart or r.stage == Waiting,
    r.outcome == Pending,
    runsConnected,
    X::phase == X::Running,
    not(options.clears and options.inPlace),
    due(options),
    X::unchanged,
    r' = { ...r, stage: Begun, asked: options, cutShort: r.turn and not(options.now) },
  }

  // Models `keep_restart`, which replaces the restart kept before.
  action waitWith(options: Options): bool = all {
    r.stage == NoRestart or r.stage == Waiting,
    r.outcome == Pending,
    runsConnected,
    not(options.clears and options.inPlace),
    not(due(options)),
    X::unchanged,
    r' = { ...r, stage: Waiting, asked: options },
  }

  // Models `RestartRecord::joined`.
  action joinWith(options: Options): bool = all {
    r.stage == Begun,
    not(options.clears and options.inPlace),
    X::unchanged,
    r' = { ...r, asked: options },
  }

  action request = {
    nondet now = Set(true, false).oneOf()
    nondet clears = Set(true, false).oneOf()
    nondet prompts = Set(true, false).oneOf()
    nondet inPlace = Set(true, false).oneOf()
    val options = { now: now, clears: clears, prompts: prompts, inPlace: inPlace }
    any { beginAt(options), waitWith(options), joinWith(options) }
  }

  // Models `cancel_restart`.
  action cancelWaiting = all {
    r.stage == Waiting,
    X::unchanged,
    r' = { ...r, stage: NoRestart, asked: plain },
  }

  // Models `deferred.rs`.
  action beginAgain = all {
    r.stage == Waiting,
    runsConnected,
    X::phase == X::Running,
    due(r.asked),
    X::unchanged,
    r' = { ...r, stage: Begun, cutShort: r.turn and not(r.asked.now) },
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
    r' = { ...r, old: Paused, saved: SavedStopped, paused: true, turn: false },
  }

  action pauseUnheard = all {
    r.old == Pausing,
    not(X::connected),
    X::unchanged,
    r' = { ...r, old: Paused, paused: true, turn: false },
  }

  // Models `Event::Settle`, `interrupted`.
  action settle = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Begun,
    X::unchanged,
    r' = { ...briefed(r), stage: Settled },
  }

  // Models `Event::Resume`.
  action resumeInPlace = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Settled,
    r.asked.inPlace,
    X::unchanged,
    r' = { ...r, stage: Resumed },
  }

  action deliverResume = all {
    r.old == Paused,
    r.stage == Resumed,
    r.asked.inPlace,
    X::resumes,
    r' = { ...r, old: Resuming },
  }

  // Models `record_child`, `Event::Started`.
  action oldStartsAgent = all {
    X::connected,
    r.old == Resuming,
    X::unchanged,
    r' = {
      ...startsSaved(r),
      old: RunningAgain,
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
    not(r.asked.inPlace),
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
    val kept = exited or (r.saved != NoSaved and not(discards))
    val ended = if (r.stage == Begun and kept) briefed(r) else r
    r' = {
      ...ended,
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
      asked: if (fresh) plain else r.asked,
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
    val ended = if (r.stage == Begun) briefed(r) else r
    r' = {
      ...ended,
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
    r' = { ...startsSaved(r), stage: NoRestart, fresh: FreshRuns, outcome: Ran },
  }

  action freshFails = all {
    r.fresh == FreshStarts,
    r.stage == Renewing,
    X::unchanged,
    r' = { ...r, stage: NoRestart, fresh: FreshFailed, outcome: Failed },
  }

  // Models `shoal resume` of what a restart that failed left.
  action resumeLater = all {
    r.stage == NoRestart or r.stage == Waiting,
    X::phase == X::Gone,
    r.saved != NoSaved,
    r.fresh == NoFresh or r.fresh == FreshFailed,
    X::unchanged,
    r' = { ...startsSaved(r), stage: NoRestart, fresh: FreshRuns },
  }

  action step = any {
    turnStarts,
    turnEnds,
    request,
    cancelWaiting,
    resumeLater,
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
    (r.startRecorded and r.stage != Waiting) implies not(r.asked.inPlace),
    (r.old == RunningAgain and r.stage != Waiting) implies r.asked.inPlace,
  }

  val stoppedByAWrapper = (r.stage == Begun or r.stage == Settled) implies X::phase != X::Gone

  val savedBeforeTheStop = r.old == Pausing implies r.saved != NoSaved

  val waitingAgentsSavedStopped = (X::connected and r.old == Paused)
    implies r.saved == SavedStopped

  val stoppedAgentsKept = r.paused implies r.saved != NoSaved

  val ownExitsKeepALastSession = (X::ended == X::Exited and not(r.paused) and r.fresh != FreshRuns)
    implies r.saved == SavedLast

  val noRecordBesideTheAgent =
    ((X::wrapper == X::Runs and r.old == RunningAgain) or r.fresh == FreshRuns)
      implies r.saved == NoSaved

  val turnsRunToTheirEnd = not(r.cutShort)

  val clearedConversationsStayBehind = not(r.replayed)

  val promptsToldOnce = r.told <= 1

  val untoldPromptsStaySaved = (r.promptOwed and r.saved != NoSaved) implies r.brief.prompts

  val clearedStartsNeedANewWrapper =
    (r.stage == Settled and r.asked.clears) implies not(r.asked.inPlace)

  val invariants = X::invariants and oneNewWrapper and oneRunningAgent and placeKept
    and stoppedByAWrapper and savedBeforeTheStop and waitingAgentsSavedStopped
    and stoppedAgentsKept and ownExitsKeepALastSession and noRecordBesideTheAgent
    and turnsRunToTheirEnd and clearedConversationsStayBehind and promptsToldOnce
    and untoldPromptsStaySaved and clearedStartsNeedANewWrapper

  run aRestartBeforeSettlingContinuesFromTheRecordTest =
    init
      .then(beginAt({ ...plain, inPlace: true }))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(daemonRestarts)
      .then(reattachWaiting)
      .then(all { assert(r.stage == Begun and r.asked.inPlace), settle })
      .then(resumeInPlace)
      .then(deliverResume)
      .then(oldStartsAgent)
      .expect(r.outcome == Ran and r.saved == NoSaved and invariants)

  run aResumeThatNeverArrivedSettlesAgainTest =
    init
      .then(beginAt({ ...plain, inPlace: true }))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(resumeInPlace)
      .then(daemonRestarts)
      .then(reattachWaiting)
      .then(all { assert(r.stage == Settled and r.asked.inPlace), resumeInPlace })
      .then(deliverResume)
      .then(oldStartsAgent)
      .expect(r.outcome == Ran and invariants)

  run aRestartAfterTheHandOverStartsTheNewWrapperOnceTest =
    init
      .then(beginAt(plain))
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
      .then(beginAt(plain))
      .then(saveHandoff)
      .then(daemonRestarts)
      .then(reattachRunning)
      .then(all { assert(r.stage == Waiting and r.saved == NoSaved), beginAgain })
      .expect(r.stage == Begun and invariants)

  run aRestartStopThatCrossesTheExitKeepsALastSessionTest =
    init
      .then(beginAt(plain))
      .then(saveHandoff)
      .then(agentExits)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(r.outcome == Failed and r.saved == SavedLast and invariants)

  run aStopDuringARestartKeepsALastSessionTest =
    init
      .then(beginAt(plain))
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
      .then(beginAt(plain))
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
      .then(beginAt(plain))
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

  pure val clearing = { now: false, clears: true, prompts: true, inPlace: false }

  run aFreshRestartWaitsForTheTurnAndTellsItsPromptOnceTest =
    init
      .then(turnStarts)
      .then(waitWith(clearing))
      .then(daemonRestarts)
      .then(reattachRunning)
      .then(all { assert(r.stage == Waiting), turnEnds })
      .then(beginAgain)
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(handOver)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .then(startFresh)
      .then(freshRegisters)
      .then(freshStartsAgent)
      .expect(r.told == 1 and r.cleared and not(r.replayed) and r.outcome == Ran and invariants)

  run aTurnThatStartsFirstKeepsTheRestartWaitingTest =
    init
      .then(turnStarts)
      .then(waitWith(clearing))
      .then(turnEnds)
      .then(turnStarts)
      .then(beginAgain)
      .fail()

  run aNewerRestartDropsTheOptionsOfTheWaitingOneTest =
    init
      .then(turnStarts)
      .then(waitWith(clearing))
      .then(beginAt(plain))
      .then(saveHandoff)
      .then(deliver)
      .then(pause)
      .then(settle)
      .expect(not(r.cleared) and not(r.promptOwed) and invariants)

  run aFreshRestartWhoseWrapperDiesResumesWithoutTheConversationTest =
    init
      .then(beginAt(clearing))
      .then(saveHandoff)
      .then(deliver)
      .then(daemonRestarts)
      .then(wrapperLost)
      .then(all { assert(r.outcome == Failed and r.brief.clears), resumeLater })
      .expect(r.told == 1 and not(r.replayed) and invariants)

  run aFailedFreshStartKeepsItsPromptForTheNextTest =
    init
      .then(beginAt(clearing))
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
      .then(all { assert(r.promptOwed and r.told == 0), resumeLater })
      .expect(r.told == 1 and not(r.replayed) and invariants)
}
