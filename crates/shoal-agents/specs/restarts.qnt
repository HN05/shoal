// One agent's restart across daemon restarts, as
// docs/design/agent-lifecycle.md (The daemon owns restarts) describes it.
// Each action names the code it models in `crates/shoal-agents/src`: the
// decisions of `restarts/decide.rs`, which `restarts/record.rs` applies, the
// restart's wait that `executions/decide.rs` decides and
// `execution_recovery.rs` and `control/restart.rs` carry out, and the new
// wrapper of `control/restart/renewal.rs`.
module restarts {
  // The restart's recorded stage (`RestartState`); none once it ended.
  type Step = NoRestart | Waiting | Begun | Settled | Renewing | Resumed

  // What the agent's first wrapper does.
  type Old = OldRuns | OldPauses | OldPaused | OldResumes | OldRunsAgain | OldFinishes | OldGone

  // The first wrapper's execution record: connected to the running daemon,
  // unknown after a daemon restart until the wrapper reattaches, or
  // forgotten.
  type Record = Connected | Unknown | Forgotten

  // What the new wrapper of a restart in a new wrapper does.
  type Fresh = NoFresh | FreshStarts | FreshRegistered | FreshRuns

  // How the restart ended.
  type Outcome = Pending | Ran | Failed

  var stage: Step
  var inPlace: bool
  // Whether the restart recorded the queue entry that starts its new
  // wrapper (`Event::Starts`).
  var startRecorded: bool
  // How many new wrappers a restart started.
  var starts: int
  var old: Old
  var record: Record
  var fresh: Fresh
  var outcome: Outcome

  action init = all {
    stage' = NoRestart,
    inPlace' = false,
    startRecorded' = false,
    starts' = 0,
    old' = OldRuns,
    record' = Connected,
    fresh' = NoFresh,
    outcome' = Pending,
  }

  // `record::request`: a request records the restart begun, in place or in
  // a new wrapper, before the wrapper hears of it.
  action beginAt(place: bool): bool = all {
    stage == NoRestart,
    old == OldRuns,
    record == Connected,
    stage' = Begun,
    inPlace' = place,
    startRecorded' = startRecorded, starts' = starts, old' = old, record' = record,
    fresh' = fresh, outcome' = outcome,
  }

  action begin = {
    nondet place = Set(true, false).oneOf()
    beginAt(place)
  }

  // The watcher begins a restart that waits again (`deferred.rs`).
  action beginAgain = all {
    stage == Waiting,
    old == OldRuns,
    record == Connected,
    stage' = Begun,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, old' = old,
    record' = record, fresh' = fresh, outcome' = outcome,
  }

  // `stop_for_restart` sends the stop, which the wrapper pauses the agent
  // for.
  action deliver = all {
    stage == Begun,
    old == OldRuns,
    record == Connected,
    old' = OldPauses,
    stage' = stage, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    record' = record, fresh' = fresh, outcome' = outcome,
  }

  action pause = all {
    old == OldPauses,
    old' = OldPaused,
    stage' = stage, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    record' = record, fresh' = fresh, outcome' = outcome,
  }

  // `Event::Settle`, once the agent's processes stopped.
  action settle = all {
    record == Connected,
    old == OldPaused,
    stage == Begun,
    stage' = Settled,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, old' = old,
    record' = record, fresh' = fresh, outcome' = outcome,
  }

  // `Event::Resume`: the daemon records that the wrapper resumes the agent
  // in place, then sends the resume.
  action resumeInPlace = all {
    record == Connected,
    old == OldPaused,
    stage == Settled,
    inPlace,
    stage' = Resumed,
    old' = old, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    record' = record, fresh' = fresh, outcome' = outcome,
  }

  action deliverResume = all {
    record == Connected,
    old == OldPaused,
    stage == Resumed,
    inPlace,
    old' = OldResumes,
    stage' = stage, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    record' = record, fresh' = fresh, outcome' = outcome,
  }

  // `Event::Started` of the wrapper that resumed the agent.
  action oldStartsAgent = all {
    record == Connected,
    old == OldResumes,
    stage == Resumed,
    stage' = NoRestart,
    old' = OldRunsAgain,
    outcome' = Ran,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, record' = record,
    fresh' = fresh,
  }

  // `Event::HandOver`: the wrapper finishes for a new one.
  action handOver = all {
    record == Connected,
    old == OldPaused,
    stage == Settled,
    not(inPlace),
    stage' = Renewing,
    old' = OldFinishes,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, record' = record,
    fresh' = fresh, outcome' = outcome,
  }

  // `finish` forgets the finished wrapper's execution; a renewing restart
  // stays (`execution_ended`).
  action oldFinishes = all {
    record == Connected,
    old == OldFinishes,
    old' = OldGone,
    record' = Forgotten,
    stage' = stage, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    fresh' = fresh, outcome' = outcome,
  }

  // `restart_in_new_wrapper`, from the finished wrapper's connection or the
  // next daemon's start (`continue_interrupted_renewals`): one start only.
  action startFresh = all {
    stage == Renewing,
    record == Forgotten,
    not(startRecorded),
    startRecorded' = true,
    starts' = starts + 1,
    fresh' = FreshStarts,
    stage' = stage, inPlace' = inPlace, old' = old, record' = record, outcome' = outcome,
  }

  // `record::registered`: the new wrapper registers the agent from its
  // entry, applying the restart's options.
  action freshRegisters = all {
    fresh == FreshStarts,
    stage == Renewing,
    startRecorded,
    stage' = Resumed,
    fresh' = FreshRegistered,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, old' = old,
    record' = record, outcome' = outcome,
  }

  action freshStartsAgent = all {
    fresh == FreshRegistered,
    stage == Resumed,
    stage' = NoRestart,
    fresh' = FreshRuns,
    outcome' = Ran,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, old' = old,
    record' = record,
  }

  // `record::cancel`: a stop request cancels the restart before it
  // resumes the agent.
  action stopCancels = all {
    record == Connected,
    stage == Begun or stage == Settled,
    stage' = NoRestart,
    outcome' = Failed,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, old' = old,
    record' = record, fresh' = fresh,
  }

  // The daemon stops; the next marks the connected execution unknown and
  // keeps the restart's record.
  action daemonRestarts = all {
    record == Connected,
    record' = Unknown,
    stage' = stage, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    old' = old, fresh' = fresh, outcome' = outcome,
  }

  // `record::reattached`: a wrapper that waits to restore the agent
  // continues the restart under way, settled again when the resume never
  // reached it, or else one in a new wrapper.
  action reattachWaiting = all {
    record == Unknown,
    old == OldPaused,
    record' = Connected,
    stage' = if (stage == Resumed) Settled else if (stage == NoRestart or stage == Waiting) Begun
      else stage,
    inPlace' = if (stage == NoRestart or stage == Waiting) false else inPlace,
    startRecorded' = startRecorded, starts' = starts, old' = old, fresh' = fresh,
    outcome' = outcome,
  }

  // `record::undelivered`: a wrapper still running the agent lets a begun
  // restart begin again, and ends one that resumed it.
  action reattachRunning = all {
    record == Unknown,
    old == OldRuns or old == OldRunsAgain,
    record' = Connected,
    stage' = if (stage == Begun) Waiting else if (stage == Resumed) NoRestart else stage,
    outcome' = if (stage == Resumed) Ran else outcome,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, old' = old,
    fresh' = fresh,
  }

  // A wrapper that reported its finish reattaches and reports it again.
  action reattachFinishing = all {
    record == Unknown,
    old == OldFinishes,
    record' = Connected,
    stage' = stage, inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts,
    old' = old, fresh' = fresh, outcome' = outcome,
  }

  // `record::wrapper_lost`: reconciliation forgets a wrapper that never
  // came back, and its restart ends.
  action wrapperLost = all {
    record == Unknown,
    old' = OldGone,
    record' = Forgotten,
    stage' = if (stage == NoRestart or stage == Waiting) stage else NoRestart,
    outcome' = if (stage == NoRestart or stage == Waiting) outcome else Failed,
    inPlace' = inPlace, startRecorded' = startRecorded, starts' = starts, fresh' = fresh,
  }

  action step = any {
    begin,
    beginAgain,
    deliver,
    pause,
    settle,
    resumeInPlace,
    deliverResume,
    oldStartsAgent,
    handOver,
    oldFinishes,
    startFresh,
    freshRegisters,
    freshStartsAgent,
    stopCancels,
    daemonRestarts,
    reattachWaiting,
    reattachRunning,
    reattachFinishing,
    wrapperLost,
  }

  // A restart starts at most one new wrapper, whichever daemon starts it.
  val oneNewWrapper = starts <= 1

  // The agent runs in at most one wrapper.
  val oneRunningAgent = not(
    (old == OldRuns or old == OldResumes or old == OldRunsAgain)
      and (fresh == FreshRegistered or fresh == FreshRuns)
  )

  // A new wrapper starts the agent only for a restart that does not
  // restart it in place, and the first runs it again only for one that does.
  val placeKept = and {
    fresh != NoFresh implies not(inPlace),
    old == OldRunsAgain implies inPlace,
  }

  // A restart that stops the agent has a wrapper that does.
  val stoppedByAWrapper = (stage == Begun or stage == Settled) implies old != OldGone

  val invariants = oneNewWrapper and oneRunningAgent and placeKept and stoppedByAWrapper

  // A daemon restart before the wrapper settled the restart: the
  // reattached wrapper continues it in place.
  run aRestartBeforeSettlingContinuesFromTheRecordTest =
    init
      .then(beginAt(true))
      .then(deliver)
      .then(pause)
      .then(daemonRestarts)
      .then(reattachWaiting)
      .then(all { assert(stage == Begun and inPlace), settle })
      .then(resumeInPlace)
      .then(deliverResume)
      .then(oldStartsAgent)
      .expect(outcome == Ran and invariants)

  // A daemon restart after the resume was recorded but before it reached
  // the wrapper: the restart settles again and keeps its place.
  run aResumeThatNeverArrivedSettlesAgainTest =
    init
      .then(beginAt(true))
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(resumeInPlace)
      .then(daemonRestarts)
      .then(reattachWaiting)
      .then(all { assert(stage == Settled and inPlace), resumeInPlace })
      .then(deliverResume)
      .then(oldStartsAgent)
      .expect(outcome == Ran and invariants)

  // A daemon restart after the wrapper finished for a new one: the next
  // daemon starts that wrapper, once.
  run aRestartAfterTheHandOverStartsTheNewWrapperOnceTest =
    init
      .then(beginAt(false))
      .then(deliver)
      .then(pause)
      .then(settle)
      .then(handOver)
      .then(daemonRestarts)
      .then(reattachFinishing)
      .then(oldFinishes)
      .then(startFresh)
      // Its recorded start keeps any other from starting a second wrapper.
      .then(all { assert(startRecorded), freshRegisters })
      .then(freshStartsAgent)
      .expect(outcome == Ran and starts == 1 and invariants)
}
