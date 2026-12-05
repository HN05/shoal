// One agent's restart and what its stops saved for `shoal resume`, across
// daemon restarts, as docs/design/agent-lifecycle.md (The daemon owns
// restarts, Where saved agents are recorded) describes them. The agent's
// first wrapper is the execution `executions.qnt` models. Each action names
// the code it models in `crates/shoal-agents/src`: the decisions of
// `restarts/decide.rs`, which `restarts/record.rs` applies, the restart's
// wait that `executions/decide.rs` decides and `execution_recovery.rs` and
// `control/restart.rs` carry out, the new wrapper of
// `control/restart/renewal.rs`, and the writers of `saved_agents/rows`.
module restarts {
  import executions as X from "./executions"

  // The restart's recorded stage (`RestartState`); none once it ended.
  type Step = NoRestart | Waiting | Begun | Settled | Renewing | Resumed

  // What the first wrapper does with its agent while its command runs:
  // runs it, pauses it for a stop, holds it paused to restore it or until
  // it finishes, starts it again in place, or runs it again. Once the
  // wrapper's command exited, its agent is out, or failed to start again.
  type Held = Running | Pausing | Paused | Resuming | RunningAgain | Out | RestoreFailed

  // What the new wrapper of a restart in a new wrapper does.
  type Fresh = NoFresh | FreshStarts | FreshRegistered | FreshRuns | FreshFailed

  // How the restart ended.
  type Outcome = Pending | Ran | Failed

  // The agent's row in `saved_work`, by the stage its lifecycle names.
  type Saved = NoSaved | SavedStopping | SavedStopped | SavedLast

  type State = {
    stage: Step,
    inPlace: bool,
    // Whether the restart recorded the queue entry that starts its new
    // wrapper (`Event::Starts`).
    startRecorded: bool,
    // How many new wrappers a restart started.
    starts: int,
    outcome: Outcome,
    old: Held,
    fresh: Fresh,
    saved: Saved,
    // Whether a stop paused the agent and no wrapper has run it since.
    paused: bool,
    // Whether `shoal stop` asked for the agent to stay down.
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

  // The first wrapper runs the agent and its daemon hears it.
  val runsConnected = X::connected and X::wrapper == X::Runs and r.old == Running

  // `record::request`: a request records the restart begun, in place or in
  // a new wrapper, before the wrapper hears of it.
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

  // The watcher begins a restart that waits again (`deferred.rs`).
  action beginAgain = all {
    r.stage == Waiting,
    runsConnected,
    X::phase == X::Running,
    X::unchanged,
    r' = { ...r, stage: Begun },
  }

  // `save_restart_handoff` saves the agent's record at `stopping` before
  // the restart's stop reaches the wrapper.
  action saveHandoff = all {
    r.stage == Begun,
    runsConnected,
    r.saved == NoSaved,
    X::unchanged,
    r' = { ...r, saved: SavedStopping },
  }

  // `stop_for_restart` sends the stop, which the wrapper pauses the agent
  // for. It records no stop request.
  action deliver = all {
    r.stage == Begun,
    runsConnected,
    r.saved == SavedStopping,
    X::unchanged,
    r' = { ...r, old: Pausing },
  }

  // The wrapper reports its pause, and `save_paused_agent` saves its agent
  // at `stopped`.
  action pause = all {
    r.old == Pausing,
    X::pauses,
    r' = { ...r, old: Paused, saved: SavedStopped, paused: true },
  }

  // The wrapper pauses while no daemon hears it, and waits to restore the
  // agent from the record a daemon saved before.
  action pauseUnheard = all {
    r.old == Pausing,
    not(X::connected),
    X::unchanged,
    r' = { ...r, old: Paused, paused: true },
  }

  // `Event::Settle`, once the agent's processes stopped. A stop recorded
  // for the agent reaches the waiting wrapper first (`interrupted`).
  action settle = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Begun,
    X::unchanged,
    r' = { ...r, stage: Settled },
  }

  // `Event::Resume`: the daemon records that the wrapper resumes the agent
  // in place, then sends the resume.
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

  // The wrapper starts the agent it resumed, and its start forgets the
  // record it restores (`record_child`). `Event::Started` ends a restart
  // that resumed it.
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

  // The wrapper finishes before the agent it resumed started, which leaves
  // the agent's record for `shoal resume` (`failed_restore`).
  action oldFailsRestore = all {
    X::connected,
    r.old == Resuming,
    X::commandExits,
    r' = { ...r, old: RestoreFailed },
  }

  // `Event::HandOver`: the wrapper finishes for a new one.
  action handOver = all {
    X::connected,
    not(X::stopRecorded),
    r.old == Paused,
    r.stage == Settled,
    not(r.inPlace),
    X::commandExits,
    r' = { ...r, stage: Renewing, old: Out },
  }

  // A waiting wrapper whose restart a stop cancelled, or that a recorded
  // stop reaches, finishes (`waiting::cancelled`).
  action pausedFinishes = all {
    X::connected,
    r.old == Paused,
    X::stopRecorded or r.stage == NoRestart or r.stage == Waiting,
    X::commandExits,
    r' = { ...r, old: Out },
  }

  // The agent exits on its own.
  action agentExits = all {
    r.old == Running or r.old == RunningAgain,
    X::wrapper == X::Runs,
    X::commandExits,
    r' = { ...r, old: Out },
  }

  // `request_stop`: `shoal stop` records its request with the stopping
  // phase and cancels the restart under way in one transaction
  // (`record::cancel`).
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

  // The connection sends the stop to a wrapper that runs its agent; one
  // that a restart's stop paused already holds it (`Phase::listens`).
  action stopDelivered = all {
    r.old == Running or r.old == RunningAgain,
    X::deliverStop,
    r' = r,
  }

  // The wrapper pauses the agent for the stop, and `save_paused_agent`
  // saves it for `shoal resume`.
  action pauseForStop = all {
    r.old == Running or r.old == RunningAgain,
    X::wrapper == X::StopsCommand,
    X::pauses,
    r' = { ...r, old: Paused, saved: SavedStopped, paused: true },
  }

  // `cancel_renewals`: a stop of the space cancels a restart whose new
  // wrapper the agent queue has not started yet.
  action stopCancelsRenewal = all {
    r.stage == Renewing,
    r.fresh == NoFresh,
    X::phase == X::Gone or X::phase == X::Unknown,
    X::unchanged,
    r' = { ...r, stage: NoRestart, outcome: Failed, stopAsked: true },
  }

  // `keep_stopped_as_last_sessions`: once the stopped agent's execution
  // ended, the stop keeps what it saved as a last session.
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

  // A verified end forgets the execution (`record_execution_end`) and
  // ends a restart no new wrapper continues (`execution_ended`). The
  // connection then forgets a restart's handoff that its wrapper never
  // paused for, and an agent that exited on its own keeps a last session
  // (`end_agent_session`).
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

  // The daemon stops; the next marks the connected execution unknown and
  // keeps the restart's record.
  action daemonRestarts = all { X::daemonRestarts, r' = r }

  // A wrapper that waits to restore the agent reattaches with its pause,
  // which saves a handoff at `stopped` (`await_agent_restore`).
  // `record::reattached` continues the restart under way, settled again
  // when the resume never reached it, or else one in a new wrapper.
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

  // A wrapper that runs the agent, or finished, reattaches. It discards a
  // handoff whose stop never arrived (`discard_undelivered_stop`).
  // `record::undelivered` lets a begun restart begin again, and ends one
  // that resumed the agent.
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

  // `forget_stopped_agent`: reconciliation forgets a wrapper that never
  // came back, saves its agent for `shoal resume` unless it saved it, and
  // ends its restart (`record::wrapper_lost`).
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

  // `restart_in_new_wrapper`, from the finished wrapper's connection or the
  // next daemon's start (`continue_interrupted_renewals`): one start only.
  action startFresh = all {
    r.stage == Renewing,
    X::phase == X::Gone,
    not(r.startRecorded),
    X::unchanged,
    r' = { ...r, startRecorded: true, starts: r.starts + 1, fresh: FreshStarts },
  }

  // `record::registered`: the new wrapper registers the agent from its
  // entry, applying the restart's options.
  action freshRegisters = all {
    r.fresh == FreshStarts,
    r.stage == Renewing,
    X::unchanged,
    r' = { ...r, stage: Resumed, fresh: FreshRegistered },
  }

  // The new wrapper starts the agent, and its start forgets the record it
  // restores (`record_child`).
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

  // A start that fails, or leaves the queue before the agent registers,
  // fails the restart and leaves the record for `shoal resume`.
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

  // A restart starts at most one new wrapper, whichever daemon starts it.
  val oneNewWrapper = r.starts <= 1

  val oldRunsAgent = (X::wrapper == X::Runs or X::wrapper == X::StopsCommand)
    and (r.old == Running or r.old == Resuming or r.old == RunningAgain)

  val freshRunsAgent = r.fresh == FreshRegistered or r.fresh == FreshRuns

  // The agent runs in at most one wrapper.
  val oneRunningAgent = not(oldRunsAgent and freshRunsAgent)

  // A new wrapper starts the agent only for a restart that does not
  // restart it in place, and the first runs it again only for one that does.
  val placeKept = and {
    r.fresh != NoFresh implies not(r.inPlace),
    r.old == RunningAgain implies r.inPlace,
  }

  // A restart that stops the agent has a wrapper that does.
  val stoppedByAWrapper = (r.stage == Begun or r.stage == Settled) implies X::phase != X::Gone

  // The daemon saves the agent's record before the restart's stop reaches
  // it.
  val savedBeforeTheStop = r.old == Pausing implies r.saved != NoSaved

  // A wrapper the daemon hears, which holds its agent paused, has it saved
  // as stopped: no update waits for its pause.
  val waitingAgentsSavedStopped = (X::connected and r.old == Paused)
    implies r.saved == SavedStopped

  // A stopped agent keeps a record for `shoal resume` until a wrapper runs
  // it again.
  val stoppedAgentsKept = r.paused implies r.saved != NoSaved

  // An agent that exited on its own keeps a last session.
  val ownExitsKeepALastSession = (X::ended == X::Exited and not(r.paused))
    implies r.saved == SavedLast

  // A restored agent's start takes its record, so `shoal resume` restores
  // no second copy beside it.
  val noRecordBesideTheAgent =
    ((X::wrapper == X::Runs and r.old == RunningAgain) or r.fresh == FreshRuns)
      implies r.saved == NoSaved

  val invariants = X::invariants and oneNewWrapper and oneRunningAgent and placeKept
    and stoppedByAWrapper and savedBeforeTheStop and waitingAgentsSavedStopped
    and stoppedAgentsKept and ownExitsKeepALastSession and noRecordBesideTheAgent

  // A daemon restart before the wrapper settled the restart: the
  // reattached wrapper continues it in place.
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

  // A daemon restart after the resume was recorded but before it reached
  // the wrapper: the restart settles again and keeps its place.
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

  // A daemon restart after the wrapper finished for a new one: the
  // reattached wrapper's end is the restart's stop, which keeps the
  // agent's record, and the next daemon starts the new wrapper, once.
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
      // Its recorded start keeps any other from starting a second wrapper.
      .then(all { assert(r.startRecorded), freshRegisters })
      .then(freshStartsAgent)
      .expect(r.outcome == Ran and r.starts == 1 and r.saved == NoSaved and invariants)

  // A daemon restart before the restart's stop reached the wrapper: the
  // reattached wrapper still runs the agent, discards the handoff and lets
  // the restart begin again.
  run aStopThatNeverArrivedLetsTheRestartBeginAgainTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(daemonRestarts)
      .then(reattachRunning)
      .then(all { assert(r.stage == Waiting and r.saved == NoSaved), beginAgain })
      .expect(r.stage == Begun and invariants)

  // A restart's stop that crossed the agent's own exit: the handoff goes,
  // and the exit keeps a last session.
  run aRestartStopThatCrossesTheExitKeepsALastSessionTest =
    init
      .then(beginAt(false))
      .then(saveHandoff)
      .then(agentExits)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(r.outcome == Failed and r.saved == SavedLast and invariants)

  // `shoal stop` while the restart holds the agent paused: the restart
  // ends, and the stopped agent becomes a last session.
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

  // A daemon restart after the restart's stop reached the wrapper but
  // before its pause did: the reattached wrapper's pause saves its agent
  // as stopped, so no update waits for that pause and a later reattach
  // keeps the record for the new wrapper.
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

  // A new wrapper that fails to start leaves the agent's record for
  // `shoal resume`.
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
