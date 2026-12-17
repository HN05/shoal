// One `shoal run` command its space's agent handed to a runner, as
// docs/design/queue.md#who-owns-a-command says: the clients that follow it,
// the agent's turns and Shoal's stops of it, the runner's end and daemon
// restarts.
module handed_runs {
  type Agent = Working | Idle | Stopping | Stopped
  type Delivery = Pending | ToFollower | ToAgent

  type State = {
    running: bool,
    // The runner's process runs.
    runner: bool,
    // The daemon that started the runner has yet to record its process.
    handing: bool,
    recorded: bool,
    // A daemon waits on the runner, or checks its process.
    watched: bool,
    followers: int,
    kept: bool,
    // The stop being delivered kept the run.
    keptByStop: bool,
    // A client's end stopped the runner.
    cancelled: bool,
    // A stop of the agent ended a client while the run could be cancelled.
    stopCancelled: bool,
    delivery: Delivery,
    // The run ended after the agent's latest turn.
    endedIdle: bool,
    agent: Agent,
    // The agent read the result, or its next turn reads it.
    informed: bool,
  }
  var s: State

  action init = s' = {
    running: true, runner: true, handing: true, recorded: false, watched: false,
    followers: 0, kept: false, keptByStop: false, cancelled: false,
    stopCancelled: false, delivery: Pending, endedIdle: false, agent: Working,
    informed: false,
  }

  // handed_runs::cancelled_by_leaving
  pure def cancelledByLeaving(r: State): bool = r.running and not(r.kept)

  // handed_runs::end, where handed_runs::delivery says. A client's tool
  // passes a result on in a turn.
  pure def ended(r: State): State =
    val delivery = if (r.followers > 0 and not(r.kept)) ToFollower else ToAgent
    r.with("running", false).with("delivery", delivery)
      .with("endedIdle", r.agent != Working)
      .with("informed", delivery == ToAgent or r.agent == Working)

  // handed_runs::service::hand_run records the runner it started, and the
  // daemon waits on it.
  action record = all {
    s.handing,
    s' = s.with("handing", false).with("recorded", true).with("watched", true),
  }

  // A shoal run client of the agent follows the run.
  action follow = all {
    s.running, s.agent != Stopped, s.followers < 2,
    s' = s.with("followers", s.followers + 1),
  }

  // handed_runs::service::follow_run, as a client leaves.
  action leave = all {
    s.followers > 0,
    s' = s.with("followers", s.followers - 1)
      .with("cancelled", s.cancelled or (s.followers == 1 and cancelledByLeaving(s))),
  }

  action turnEnds = all { s.agent == Working, s' = s.with("agent", Idle) }

  // A client's notice or an update starts a turn, which reads the result.
  action turnStarts = all {
    s.agent == Idle,
    s' = s.with("agent", Working).with("endedIdle", false)
      .with("informed", s.informed or not(s.running)),
  }

  // control::decide_stop records a stop of the idle agent and keeps its
  // runs: handed_runs::keep_for_stop.
  action stop = all {
    s.agent == Idle,
    s' = s.with("agent", Stopping).with("kept", s.kept or s.running)
      .with("keptByStop", s.running and not(s.kept)),
  }

  // The stop is not delivered: handed_runs::release.
  action stopFails = all {
    s.agent == Stopping,
    s' = s.with("agent", Idle).with("kept", s.kept and not(s.keptByStop and s.running))
      .with("keptByStop", false),
  }

  // The stop ends the agent's clients, then handed_runs::send_missed sends
  // what handed_runs::missed says.
  action stopDelivered = all {
    s.agent == Stopping,
    val missed = not(s.running) and s.delivery == ToFollower and s.endedIdle
    s' = s.with("agent", Stopped).with("followers", 0).with("keptByStop", false)
      .with("stopCancelled", s.stopCancelled or (s.followers > 0 and cancelledByLeaving(s)))
      .with("delivery", if (missed) ToAgent else s.delivery)
      .with("informed", s.informed or missed),
  }

  // An update restores the agent, or the user resumes it.
  action restore = all {
    s.agent == Stopped,
    s' = s.with("agent", Working).with("endedIdle", false),
  }

  // The runner reports the end of its command.
  action report = all { s.running, s.runner, s' = ended(s).with("runner", false) }

  // The runner exits without reporting, as when it is killed.
  action die = all { s.running, s.runner, s' = s.with("runner", false) }

  // Manager::watch_runner ends a run whose runner exited without reporting.
  action notice = all { s.running, not(s.runner), s.watched, s' = ended(s) }

  // A daemon starts: Manager::watch_earlier_runners watches the recorded
  // runners and ends a run whose runner was never recorded.
  action restart = all {
    s' = if (s.running and s.handing) ended(s).with("handing", false)
      else s.with("handing", false).with("watched", s.recorded),
  }

  action step = any {
    record, follow, leave, turnEnds, turnStarts, stop, stopFails,
    stopDelivered, restore, report, die, notice, restart,
  }

  // A stopped agent receives every result, as an update where its clients
  // could not pass the result on.
  val noLostResult = (s.agent == Stopped and not(s.running)) implies s.informed
  // A runner gone without reporting ends its run.
  val runsEnd = (s.running and not(s.runner) and not(s.handing)) implies s.watched
  val invariants = and { noLostResult, runsEnd, not(s.stopCancelled) }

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
      .expect(not(s.running) and s.delivery == ToAgent)

  run anUnrecordedRunnerEndsItsRunAtRestartTest =
    init.then(restart).expect(not(s.running) and s.delivery == ToAgent)
}
