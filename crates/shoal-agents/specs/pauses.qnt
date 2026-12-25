// The daemon's actions model `queue/{state,commands,dispatch}.rs` and
// `queue/state/arrivals.rs` in `crates/shoal-agents/src`, and the wrapper's
// `execution/{admission,scope_memory,supervise}.rs` in
// `crates/shoal-workers/src`.
module pauses {
  type Daemon =
    | Running
    | Reclaiming
    | Paused
    | Cancelling
    | Stopping
    | Forgotten

  type Wrapper = Runs | Frozen | Reclaimed | Ends | Ended

  type Frame = NoFrame | Pause | Resume | Cancel | Stop

  var daemon: Daemon
  var wrapper: Wrapper
  var connected: bool
  var toWrapper: Frame
  var reclaimedSent: bool
  var cancelled: bool
  var runsAgain: bool

  type Again = NotYet | InPlace | Anew

  var admissionLives: bool
  var kept: bool
  var forgot: bool
  var again: Again

  action init = all {
    daemon' = Running,
    wrapper' = Runs,
    connected' = true,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    cancelled' = false,
    runsAgain' = false,
    admissionLives' = true,
    kept' = false,
    forgot' = false,
    again' = NotYet,
  }

  // Models `give_memory_back`, `pause_measured`.
  action pause = all {
    connected,
    daemon == Running,
    toWrapper == NoFrame,
    daemon' = Reclaiming,
    toWrapper' = Pause,
    wrapper' = wrapper, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  action freeze = all {
    toWrapper == Pause,
    wrapper == Runs,
    wrapper' = Frozen,
    toWrapper' = NoFrame,
    daemon' = daemon, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // Models `Reclaim::run`.
  action reclaim = all {
    wrapper == Frozen,
    not(reclaimedSent),
    wrapper' = Reclaimed,
    reclaimedSent' = true,
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  action reclaimFails = all {
    wrapper == Frozen,
    wrapper' = Ends,
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // Models `OneShotAdmission::reclaimed`.
  action readReclaimed = all {
    connected,
    reclaimedSent,
    daemon' = if (daemon == Reclaiming) Paused else daemon,
    reclaimedSent' = false,
    wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // Models `admit_oneshot`.
  action resume = all {
    connected,
    daemon == Paused,
    toWrapper == NoFrame,
    daemon' = Running,
    toWrapper' = Resume,
    wrapper' = wrapper, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  action thaw = all {
    toWrapper == Resume,
    wrapper' = if (wrapper == Frozen or wrapper == Reclaimed) Runs else wrapper,
    toWrapper' = NoFrame,
    daemon' = daemon, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // Models `cancel_waiting`.
  action cancel = all {
    connected,
    daemon == Paused,
    toWrapper == NoFrame,
    daemon' = Cancelling,
    toWrapper' = Cancel,
    wrapper' = wrapper, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // Models `end_long_pauses`.
  action stop = all {
    connected,
    daemon == Running or daemon == Paused,
    toWrapper == NoFrame,
    daemon' = Stopping,
    toWrapper' = Stop,
    wrapper' = wrapper, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  action takeStop = all {
    toWrapper == Stop or toWrapper == Cancel,
    wrapper != Ended,
    wrapper' = Ends,
    cancelled' = (cancelled or toWrapper == Cancel),
    toWrapper' = NoFrame,
    daemon' = daemon, connected' = connected, reclaimedSent' = reclaimedSent,
    runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  action end = all {
    wrapper == Ends,
    wrapper' = Ended,
    runsAgain' = not(cancelled),
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  action restart = all {
    connected,
    connected' = false,
    daemon' = Forgotten,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    wrapper' = wrapper, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = false, kept' = false, forgot' = true, again' = again,
  }

  // Models `Holding::again`, `resume_lost_pause`.
  action reconnect = all {
    not(connected),
    wrapper != Ended,
    connected' = true,
    daemon' = Running,
    wrapper' = if (wrapper == Frozen or wrapper == Reclaimed) Runs else wrapper,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = true, kept' = kept, forgot' = forgot, again' = again,
  }

  // Models `KeptArrivals::keep`.
  action release = all {
    connected,
    wrapper == Ended,
    admissionLives,
    admissionLives' = false,
    kept' = true,
    daemon' = daemon, wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
    forgot' = forgot, again' = again,
  }

  action lapse = all {
    kept,
    kept' = false,
    forgot' = true,
    daemon' = daemon, wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, again' = again,
  }

  // Models `AgentQueue::place_of`.
  action askAgain = all {
    wrapper == Ended,
    runsAgain,
    again == NotYet,
    again' = if (admissionLives or kept) InPlace else Anew,
    kept' = false,
    daemon' = daemon, wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, forgot' = forgot,
  }

  action step = any {
    pause, freeze, reclaim, reclaimFails, readReclaimed, resume, thaw, cancel, stop,
    takeStop, end, restart, reconnect, release, lapse, askAgain,
  }

  val resumesOnlyAfterTheReclaim =
    daemon == Paused implies wrapper != Frozen and wrapper != Runs

  val frozenOnlyWhileThePauseStands =
    (wrapper == Frozen or wrapper == Reclaimed) and connected implies
      (daemon == Reclaiming or daemon == Paused or daemon == Cancelling
        or daemon == Stopping or toWrapper == Resume)

  val cancelledRunsNoMore = cancelled implies not(runsAgain)

  val keepsItsPlaceUnlessForgotten = again == Anew implies forgot

  val invariants = resumesOnlyAfterTheReclaim and frozenOnlyWhileThePauseStands
    and cancelledRunsNoMore and keepsItsPlaceUnlessForgotten

  run aPauseResumesOnlyAfterItsReclaimTest =
    init
      .then(pause)
      .then(freeze)
      .then(all { assert(daemon == Reclaiming), reclaim })
      .then(readReclaimed)
      .then(resume)
      .then(thaw)
      .expect(wrapper == Runs and daemon == Running and invariants)

  run aRestartThawsAFrozenCommandTest =
    init
      .then(pause)
      .then(freeze)
      .then(reclaim)
      .then(restart)
      .then(reconnect)
      .expect(wrapper == Runs and daemon == Running and invariants)

  run aCancelledPauseRunsNoMoreTest =
    init
      .then(pause)
      .then(freeze)
      .then(reclaim)
      .then(readReclaimed)
      .then(cancel)
      .then(takeStop)
      .then(end)
      .expect(wrapper == Ended and not(runsAgain) and invariants)

  run aFailedReclaimStopsTheCommandTest =
    init
      .then(pause)
      .then(freeze)
      .then(reclaimFails)
      .then(end)
      .expect(wrapper == Ended and runsAgain and invariants)

  run aRunAfterAStopKeepsItsPlaceBeforeTheAdmissionEndsTest =
    init
      .then(stop)
      .then(takeStop)
      .then(end)
      .then(askAgain)
      .expect(again == InPlace and invariants)

  run aRestartAfterAStopForgetsThePlaceTest =
    init
      .then(stop)
      .then(takeStop)
      .then(end)
      .then(release)
      .then(restart)
      .then(askAgain)
      .expect(again == Anew and invariants)
}
