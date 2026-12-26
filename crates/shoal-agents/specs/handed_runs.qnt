// One `shoal run` command its space's agent handed to a runner, as
// docs/design/queue.md#who-owns-a-command says: the clients that follow it,
// the agent's turns and Shoal's stops of it, the runner's end and the result
// it writes, daemon restarts, and a hand-over that carries it to another
// machine with its space, as docs/design/hub.md#hand-over says.
module handed_runs {
  type Agent = Working | Idle | Stopping | Stopped
  type Delivery = Pending | ToFollower | ToAgent | Carried

  type State = {
    running: bool,
    // The runner's process runs.
    runner: bool,
    // The runner wrote its command's result beside the run's output.
    written: bool,
    // The runner reported its command's result.
    reported: bool,
    // The run ended without a result, its exit code unknown.
    lost: bool,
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
    // A hand-over of its space carries the run on.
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

  // handed_runs::cancelled_by_leaving
  pure def cancelledByLeaving(r: State): bool = r.running and not(r.kept)

  // handed_runs::end, where handed_runs::delivery says, with a result or as
  // lost. A client's tool passes a result on in a turn. A carried run's result
  // goes nowhere here.
  pure def endedAs(r: State, lost: bool): State =
    val delivery = if (r.carried) Carried
      else if (r.followers > 0 and not(r.kept)) ToFollower
      else ToAgent
    r.with("running", false).with("delivery", delivery).with("lost", lost)
      .with("endedIdle", r.agent != Working)
      .with("informed", delivery == ToAgent or (r.agent == Working and delivery != Carried))

  // The daemon ends a run whose runner exited without reporting: with the
  // result the runner wrote, or as lost where it wrote none.
  pure def ended(r: State): State = endedAs(r, not(r.written))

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

  // handed_runs::record_end: the runner's command ended, and the runner
  // writes the result beside the run's output before it reports it.
  action write = all { s.runner, not(s.written), s' = s.with("written", true) }

  // The runner reports the end of its command, whether or not the disk took
  // the result it wrote.
  action report = all {
    s.running, s.runner,
    s' = endedAs(s, false).with("runner", false).with("reported", true),
  }

  // The runner exits without reporting: it was killed, or the daemon was
  // away or refused the report.
  action die = all { s.running, s.runner, s' = s.with("runner", false) }

  // Manager::watch_runner ends a run whose runner exited without reporting,
  // with the result the runner wrote, trying again while the end cannot be
  // recorded.
  action notice = all { s.running, not(s.runner), s.watched, s' = ended(s) }

  // handed_runs::carried::uncarried: the run is its space's here again, and
  // a result the hand-over's stop ended goes to the agent as an update.
  pure def uncarried(r: State): State =
    val sent = r.delivery == Carried
    r.with("carried", false)
      .with("delivery", if (sent) ToAgent else r.delivery)
      .with("informed", r.informed or sent)

  // A daemon starts: Agents::uncarry_earlier_runs gives back the runs of a
  // hand-over the earlier daemon did not finish, whose space is still here,
  // then Manager::watch_earlier_runners watches the recorded runners and
  // ends a run whose runner was never recorded.
  action restart = all {
    val here = uncarried(s)
    s' = if (here.running and here.handing) ended(here).with("handing", false)
      else here.with("handing", false).with("watched", here.recorded),
  }

  // handed_runs::carried::carry, before a hand-over's stop ends the run.
  action carry = all {
    s.running, not(s.carried),
    s' = s.with("carried", true),
  }

  // handed_runs::carried::uncarry, as the space stays here after all: a
  // result the hand-over's stop ended goes to the agent as an update.
  action stay = all { s.carried, s' = uncarried(s) }

  action step = any {
    record, follow, leave, turnEnds, turnStarts, stop, stopFails,
    stopDelivered, restore, write, report, die, notice, restart, carry, stay,
  }

  // A stopped agent receives every result, as an update where its clients
  // could not pass the result on, unless a hand-over carries the run on.
  val noLostResult =
    (s.agent == Stopped and not(s.running) and not(s.carried)) implies s.informed
  // Only a run a hand-over carries ends without a result here.
  val carriedOn = s.delivery == Carried implies s.carried
  // A runner gone without reporting ends its run.
  val runsEnd = (s.running and not(s.runner) and not(s.handing)) implies s.watched
  // A run ends with a result only where its runner wrote or reported one.
  val noInventedResult = (not(s.running) and not(s.lost)) implies (s.written or s.reported)
  // A recorded runner's result is never lost. Only a restart ends the run
  // of a runner never recorded, which may write its result after.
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
