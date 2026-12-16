// One `shoal run` command's pause across the daemon and its wrapper, as
// docs/design/queue.md (Paused commands) describes it. Each action names the
// code it models: the daemon's run state in `crates/shoal-agents/src/queue`
// (`state.rs`, `commands.rs`, `dispatch.rs`), and the wrapper's admission
// and scope watch in `crates/shoal-workers/src/execution` (`admission.rs`,
// `scope_memory.rs`, `supervise.rs`). The link carries at most one frame
// each way at a time, and a daemon restart drops both. After a stop, the
// wrapper asks again for the place the run waited at, which the daemon
// keeps in `state/arrivals.rs`.
module pauses {
  // The daemon's record of the run.
  type Daemon =
    | Running
    // Paused, until the wrapper reports the reclaim.
    | Reclaiming
    // Paused, its memory in swap: admission may resume it.
    | Paused
    // Asked to stop for good, after a cancel in the queue.
    | Cancelling
    // Asked to stop and run again once it fits.
    | Stopping
    // A restart forgot the run until its wrapper asks again.
    | Forgotten

  // The wrapper's command.
  type Wrapper = Runs | Frozen | Reclaimed | Ends | Ended

  // Frames from the daemon to the wrapper.
  type Frame = NoFrame | Pause | Resume | Cancel | Stop

  var daemon: Daemon
  var wrapper: Wrapper
  var connected: bool
  var toWrapper: Frame
  // The wrapper's report that the reclaim ended.
  var reclaimedSent: bool
  var cancelled: bool
  // Whether the run ended to run again.
  var runsAgain: bool

  // Where the run after a stop waits: not asked for yet, at the place the
  // first request took, or behind the work that arrived since.
  type Again = NotYet | InPlace | Anew

  // Whether the daemon still holds the run's admission, which ends once it
  // recorded the run's end.
  var admissionLives: bool
  // Whether the daemon keeps the place of the run's ended admission.
  var kept: bool
  // Whether a restart or the keep's limit lost the place the first request
  // took.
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

  // `give_memory_back`'s `pause_measured`: higher-ranked work takes the
  // memory of the running command.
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

  // The scope watch freezes the scope on the pause.
  action freeze = all {
    toWrapper == Pause,
    wrapper == Runs,
    wrapper' = Frozen,
    toWrapper' = NoFrame,
    daemon' = daemon, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // `Reclaim::run` freed enough: it reports the reclaim with its readings.
  action reclaim = all {
    wrapper == Frozen,
    not(reclaimedSent),
    wrapper' = Reclaimed,
    reclaimedSent' = true,
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // A reclaim that freed too little thaws the scope and stops the command
  // instead.
  action reclaimFails = all {
    wrapper == Frozen,
    wrapper' = Ends,
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // `OneShotAdmission::reclaimed`: the daemon reads the report.
  action readReclaimed = all {
    connected,
    reclaimedSent,
    daemon' = if (daemon == Reclaiming) Paused else daemon,
    reclaimedSent' = false,
    wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // `admit_oneshot` resumes a paused command once it fits again.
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

  // `cancel_waiting` of a paused command.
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

  // Protection's stop, or `stop_long_paused` once a pause outlasts its
  // limit.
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

  // The wrapper thaws the scope before every stop, a cancel's included.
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

  // The command ends; a stop's runs again unless it was cancelled.
  action end = all {
    wrapper == Ends,
    wrapper' = Ended,
    runsAgain' = not(cancelled),
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled,
    admissionLives' = admissionLives, kept' = kept, forgot' = forgot, again' = again,
  }

  // The daemon restarts, dropping the frames in flight and its record.
  action restart = all {
    connected,
    connected' = false,
    daemon' = Forgotten,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    wrapper' = wrapper, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = false, kept' = false, forgot' = true, again' = again,
  }

  // `Holding::again`: the wrapper asks for its admission again as the
  // running command's, which the daemon grants as running, and
  // `resume_lost_pause` thaws a paused command.
  action reconnect = all {
    not(connected),
    wrapper != Ended,
    connected' = true,
    daemon' = Running,
    wrapper' = if (wrapper == Frozen or wrapper == Reclaimed) Runs else wrapper,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    cancelled' = cancelled, runsAgain' = runsAgain,
    // The new daemon admits it at a new place.
    admissionLives' = true, kept' = kept, forgot' = forgot, again' = again,
  }

  // The daemon recorded the run's end and drops its admission, keeping
  // where it waited: `KeptArrivals::keep`.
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

  // The kept place outlasts its limit.
  action lapse = all {
    kept,
    kept' = false,
    forgot' = true,
    daemon' = daemon, wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
    admissionLives' = admissionLives, again' = again,
  }

  // The wrapper asks again, naming the stopped run, as soon as the daemon
  // acknowledged its end, perhaps before the daemon dropped its admission:
  // `AgentQueue::place_of` reads the admission that is ending, else the
  // kept place.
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

  // The daemon offers a paused command for resume only once the wrapper
  // reported its reclaim, so no pass undoes a pause that freed nothing.
  val resumesOnlyAfterTheReclaim =
    daemon == Paused implies wrapper != Frozen and wrapper != Runs

  // A frozen command is one the daemon knows paused, or one whose resume
  // is on its way; a restart's daemon never meets a frozen command it
  // admitted as running.
  val frozenOnlyWhileThePauseStands =
    (wrapper == Frozen or wrapper == Reclaimed) and connected implies
      (daemon == Reclaiming or daemon == Paused or daemon == Cancelling
        or daemon == Stopping or toWrapper == Resume)

  // A cancelled command never runs again.
  val cancelledRunsNoMore = cancelled implies not(runsAgain)

  // The run after a stop waits at the place its first request took,
  // unless a restart or the keep's limit lost it.
  val keepsItsPlaceUnlessForgotten = again == Anew implies forgot

  val invariants = resumesOnlyAfterTheReclaim and frozenOnlyWhileThePauseStands
    and cancelledRunsNoMore and keepsItsPlaceUnlessForgotten

  // A pause whose reclaim reports, then a resume.
  run aPauseResumesOnlyAfterItsReclaimTest =
    init
      .then(pause)
      .then(freeze)
      .then(all { assert(daemon == Reclaiming), reclaim })
      .then(readReclaimed)
      .then(resume)
      .then(thaw)
      .expect(wrapper == Runs and daemon == Running and invariants)

  // A restart while the command is frozen: the wrapper thaws it as it asks
  // for its admission again.
  run aRestartThawsAFrozenCommandTest =
    init
      .then(pause)
      .then(freeze)
      .then(reclaim)
      .then(restart)
      .then(reconnect)
      .expect(wrapper == Runs and daemon == Running and invariants)

  // A cancel of a paused command ends it for good.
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

  // A reclaim that frees too little stops the command, which runs again.
  run aFailedReclaimStopsTheCommandTest =
    init
      .then(pause)
      .then(freeze)
      .then(reclaimFails)
      .then(end)
      .expect(wrapper == Ended and runsAgain and invariants)

  // The wrapper asks again before the daemon dropped the stopped run's
  // admission, and still takes its place.
  run aRunAfterAStopKeepsItsPlaceBeforeTheAdmissionEndsTest =
    init
      .then(stop)
      .then(takeStop)
      .then(end)
      .then(askAgain)
      .expect(again == InPlace and invariants)

  // A restart after the stop forgets the place: the run after it arrives
  // anew.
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
