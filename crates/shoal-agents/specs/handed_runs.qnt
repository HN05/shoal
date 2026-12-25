// The actions model `handed_runs.rs` and its modules in
// `crates/shoal-agents/src`, and `daemon/agent_service/runners.rs` in
// `crates/shoal-daemon/src`.
module handed_runs {
  type Agent = Working | Idle | Stopping | Stopped
  type Delivery = Pending | ToFollower | ToAgent | Carried

  type State = {
    running: bool,
    runner: bool,
    written: bool,
    reported: bool,
    lost: bool,
    handing: bool,
    recorded: bool,
    watched: bool,
    followers: int,
    kept: bool,
    keptByStop: bool,
    cancelled: bool,
    stopCancelled: bool,
    delivery: Delivery,
    endedIdle: bool,
    agent: Agent,
    informed: bool,
    carried: bool,
  }
  var s: State

  action init = s' = {
    running: true, runner: true, written: false, reported: false, lost: false,
    handing: true,
    recorded: false, watched: false,
    followers: 0, kept: false, keptByStop: false, cancelled: false,
    stopCancelled: false, delivery: Pending, endedIdle: false, agent: Working,
    informed: false, carried: false,
  }

  // Models `cancelled_by_leaving`.
  pure def cancelledByLeaving(r: State): bool = r.running and not(r.kept)

  // Models `end`, `delivery`.
  pure def endedAs(r: State, lost: bool): State =
    val delivery = if (r.carried) Carried
      else if (r.followers > 0 and not(r.kept)) ToFollower
      else ToAgent
    r.with("running", false).with("delivery", delivery).with("lost", lost)
      .with("endedIdle", r.agent != Working)
      .with("informed", delivery == ToAgent or (r.agent == Working and delivery != Carried))

  pure def ended(r: State): State = endedAs(r, not(r.written))

  // Models `service::hand_run`.
  action record = all {
    s.handing,
    s' = s.with("handing", false).with("recorded", true).with("watched", true),
  }

  action follow = all {
    s.running, s.agent != Stopped, s.followers < 2,
    s' = s.with("followers", s.followers + 1),
  }

  // Models `service::follow_run`.
  action leave = all {
    s.followers > 0,
    s' = s.with("followers", s.followers - 1)
      .with("cancelled", s.cancelled or (s.followers == 1 and cancelledByLeaving(s))),
  }

  action turnEnds = all { s.agent == Working, s' = s.with("agent", Idle) }

  action turnStarts = all {
    s.agent == Idle,
    s' = s.with("agent", Working).with("endedIdle", false)
      .with("informed", s.informed or not(s.running)),
  }

  // Models `control::decide_stop`, `keep_for_stop`.
  action stop = all {
    s.agent == Idle,
    s' = s.with("agent", Stopping).with("kept", s.kept or s.running)
      .with("keptByStop", s.running and not(s.kept)),
  }

  // Models `release`.
  action stopFails = all {
    s.agent == Stopping,
    s' = s.with("agent", Idle).with("kept", s.kept and not(s.keptByStop and s.running))
      .with("keptByStop", false),
  }

  // Models `send_missed`, `missed`.
  action stopDelivered = all {
    s.agent == Stopping,
    val missed = not(s.running) and s.delivery == ToFollower and s.endedIdle
    s' = s.with("agent", Stopped).with("followers", 0).with("keptByStop", false)
      .with("stopCancelled", s.stopCancelled or (s.followers > 0 and cancelledByLeaving(s)))
      .with("delivery", if (missed) ToAgent else s.delivery)
      .with("informed", s.informed or missed),
  }

  action restore = all {
    s.agent == Stopped,
    s' = s.with("agent", Working).with("endedIdle", false),
  }

  // Models `record_end` in `crates/shoal-workers/src/handed_runs.rs`.
  action write = all { s.runner, not(s.written), s' = s.with("written", true) }

  action report = all {
    s.running, s.runner,
    s' = endedAs(s, false).with("runner", false).with("reported", true),
  }

  action die = all { s.running, s.runner, s' = s.with("runner", false) }

  // Models `watch_runner`.
  action notice = all { s.running, not(s.runner), s.watched, s' = ended(s) }

  // Models `carried::uncarried`.
  pure def uncarried(r: State): State =
    val sent = r.delivery == Carried
    r.with("carried", false)
      .with("delivery", if (sent) ToAgent else r.delivery)
      .with("informed", r.informed or sent)

  // Models `uncarry_earlier_runs`, `watch_earlier_runners`.
  action restart = all {
    val here = uncarried(s)
    s' = if (here.running and here.handing) ended(here).with("handing", false)
      else here.with("handing", false).with("watched", here.recorded),
  }

  // Models `carried::carry`.
  action carry = all {
    s.running, not(s.carried),
    s' = s.with("carried", true),
  }

  // Models `carried::uncarry`.
  action stay = all { s.carried, s' = uncarried(s) }

  action step = any {
    record, follow, leave, turnEnds, turnStarts, stop, stopFails,
    stopDelivered, restore, write, report, die, notice, restart, carry, stay,
  }

  val noLostResult =
    (s.agent == Stopped and not(s.running) and not(s.carried)) implies s.informed
  val carriedOn = s.delivery == Carried implies s.carried
  val runsEnd = (s.running and not(s.runner) and not(s.handing)) implies s.watched
  val noInventedResult = (not(s.running) and not(s.lost)) implies (s.written or s.reported)
  val writtenResultKept = (s.lost and s.written) implies not(s.recorded)
  val invariants = and {
    noLostResult, carriedOn, runsEnd, noInventedResult, writtenResultKept,
    not(s.stopCancelled),
  }

  run anAsleepAgentIsRestoredByItsRunsEndTest =
    init.then(record).then(follow).then(turnEnds).then(stop).then(stopDelivered)
      .expect(s.kept and not(s.cancelled) and not(s.stopCancelled))
      .then(report).expect(s.delivery == ToAgent and s.informed)
      .then(restore).expect(s.agent == Working)

  run aResultTheClientReceivedAfterTheTurnReachesTheStoppedAgentTest =
    init.then(record).then(follow).then(turnEnds).then(report)
      .expect(s.delivery == ToFollower and not(s.informed))
      .then(stop).then(stopDelivered).expect(s.delivery == ToAgent and s.informed)

  run aResultReadInATurnIsNotSentAgainTest =
    init.then(record).then(follow).then(turnEnds).then(report).then(turnStarts)
      .then(turnEnds).then(stop).then(stopDelivered)
      .expect(s.delivery == ToFollower and s.informed)

  run aFailedStopReleasesItsRunsTest =
    init.then(record).then(follow).then(turnEnds).then(stop).then(stopFails)
      .expect(not(s.kept)).then(leave).expect(s.cancelled)

  run aLeavingClientCancelsTheRunTest =
    init.then(record).then(follow).then(follow).then(leave).expect(not(s.cancelled))
      .then(leave).expect(s.cancelled)

  run aRestartedDaemonEndsARunWhoseRunnerDiedTest =
    init.then(record).then(restart).then(die).then(notice)
      .expect(not(s.running) and s.delivery == ToAgent and s.lost)

  run aResultWrittenBeforeAMissedReportEndsTheRunTest =
    init.then(record).then(write).then(die).then(restart).then(notice)
      .expect(not(s.running) and not(s.lost) and s.delivery == ToAgent)

  run aCarriedRunEndsWithoutAResultUnlessItsSpaceStaysTest =
    init.then(record).then(turnEnds).then(carry).then(stop).then(stopDelivered)
      .then(report).expect(s.delivery == Carried and not(s.informed))
      .then(stay).expect(s.delivery == ToAgent and s.informed and not(s.carried))

  run aRestartGivesBackTheRunsOfAnUnfinishedHandOverTest =
    init.then(record).then(turnEnds).then(carry).then(stop).then(stopDelivered)
      .then(report).expect(s.delivery == Carried and not(s.informed))
      .then(restart).expect(s.delivery == ToAgent and s.informed and not(s.carried))

  run anUnrecordedRunnerEndsItsRunAtRestartTest =
    init.then(restart).expect(not(s.running) and s.delivery == ToAgent)
}
