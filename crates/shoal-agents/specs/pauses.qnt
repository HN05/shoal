// One `shoal run` command's pause across the daemon and its wrapper, as
// docs/design/queue.md (Paused commands) describes it. Each action names the
// code it models: the daemon's run state in `crates/shoal-agents/src/queue`
// (`state.rs`, `commands.rs`, `dispatch.rs`), and the wrapper's admission
// and scope watch in `crates/shoal-workers/src/execution` (`admission.rs`,
// `scope_memory.rs`, `supervise.rs`). The link carries at most one frame
// each way at a time, and a daemon restart drops both.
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

  action init = all {
    daemon' = Running,
    wrapper' = Runs,
    connected' = true,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    cancelled' = false,
    runsAgain' = false,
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
  }

  // The scope watch freezes the scope on the pause.
  action freeze = all {
    toWrapper == Pause,
    wrapper == Runs,
    wrapper' = Frozen,
    toWrapper' = NoFrame,
    daemon' = daemon, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
  }

  // `Reclaim::run` freed enough: it reports the reclaim with its readings.
  action reclaim = all {
    wrapper == Frozen,
    not(reclaimedSent),
    wrapper' = Reclaimed,
    reclaimedSent' = true,
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    cancelled' = cancelled, runsAgain' = runsAgain,
  }

  // A reclaim that freed too little thaws the scope and stops the command
  // instead.
  action reclaimFails = all {
    wrapper == Frozen,
    wrapper' = Ends,
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled, runsAgain' = runsAgain,
  }

  // `OneShotAdmission::reclaimed`: the daemon reads the report.
  action readReclaimed = all {
    connected,
    reclaimedSent,
    daemon' = if (daemon == Reclaiming) Paused else daemon,
    reclaimedSent' = false,
    wrapper' = wrapper, connected' = connected, toWrapper' = toWrapper,
    cancelled' = cancelled, runsAgain' = runsAgain,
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
  }

  action thaw = all {
    toWrapper == Resume,
    wrapper' = if (wrapper == Frozen or wrapper == Reclaimed) Runs else wrapper,
    toWrapper' = NoFrame,
    daemon' = daemon, connected' = connected, reclaimedSent' = reclaimedSent,
    cancelled' = cancelled, runsAgain' = runsAgain,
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
  }

  // The command ends; a stop's runs again unless it was cancelled.
  action end = all {
    wrapper == Ends,
    wrapper' = Ended,
    runsAgain' = not(cancelled),
    daemon' = daemon, connected' = connected, toWrapper' = toWrapper,
    reclaimedSent' = reclaimedSent, cancelled' = cancelled,
  }

  // The daemon restarts, dropping the frames in flight and its record.
  action restart = all {
    connected,
    connected' = false,
    daemon' = Forgotten,
    toWrapper' = NoFrame,
    reclaimedSent' = false,
    wrapper' = wrapper, cancelled' = cancelled, runsAgain' = runsAgain,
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
  }

  action step = any {
    pause, freeze, reclaim, reclaimFails, readReclaimed, resume, thaw, cancel, stop,
    takeStop, end, restart, reconnect,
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

  val invariants = resumesOnlyAfterTheReclaim and frozenOnlyWhileThePauseStands
    and cancelledRunsNoMore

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
}
