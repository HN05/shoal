// The actions model `starts.rs`, `starts/decide.rs`, `starts/driver.rs`,
// `starts/records.rs`, `records.rs`, `running.rs` and `stops.rs` in
// `crates/shoal-demos/src`, and the worker and wrapper of `shoal-workers`.
module starts {
  pure val LAUNCHES = Set("a", "b")

  type Request = Idle | Replacing | Reserving | Beginning | Waiting | Answered

  type Answer = NoAnswer | AnsweredRan | AnsweredFailed | AnsweredBusy

  // Models `Step`.
  type Start = NoStart | Placing | Running | Failed | Forgotten

  // Models `shoal_workers::demo_starts`.
  type Worker = NoWorker | WorkerPlaces | WorkerDone

  type Wrapper =
    NoWrapper | Spawned | Refused | Registering | Registered | Runs | BetweenRuns | Stopping | Ended

  type Holder = Free | AgentHolds | DemoHolds(str)

  type Launch = {
    request: Request,
    answer: Answer,
    start: Start,
    placeDue: bool,
    worker: Worker,
    wrapper: Wrapper,
    recorded: bool,
    hasRun: bool,
    connected: bool,
    stopAsked: bool,
    // Models a `DueStop`, which `shoal done` records.
    stopDue: bool,
  }

  var launches: str -> Launch
  var lease: Holder
  var removed: bool
  var restarts: int
  var stopped: Set[str]
  var ranAfterStop: bool
  var ranAfterFailing: bool
  var ranWithoutLease: bool

  pure val idle: Launch = {
    request: Idle, answer: NoAnswer, start: NoStart, placeDue: false, worker: NoWorker,
    wrapper: NoWrapper, recorded: false, hasRun: false, connected: false, stopAsked: false,
    stopDue: false,
  }

  action init = all {
    launches' = LAUNCHES.mapBy(_ => idle),
    lease' = Free,
    removed' = false,
    restarts' = 0,
    stopped' = Set(),
    ranAfterStop' = false,
    ranAfterFailing' = false,
    ranWithoutLease' = false,
  }

  def launch(l: str): Launch = launches.get(l)

  def otherRecorded(l: str): bool = LAUNCHES.exists(m => m != l and launch(m).recorded)

  def anyRecorded: bool = LAUNCHES.exists(m => launch(m).recorded)

  pure def alive(w: Wrapper): bool =
    w == Registering or w == Registered or w == Runs or w == BetweenRuns or w == Stopping

  // Models `forget_execution`, `execution_ending`. A due stop goes with its
  // demo's record.
  pure def forgotten(d: Launch): Launch = {
    ...d,
    recorded: false,
    connected: false,
    stopDue: false,
    wrapper: if (alive(d.wrapper)) Ended else d.wrapper,
    start: if (d.start == Placing and not(d.hasRun)) Failed else d.start,
  }

  pure def released(holder: Holder, l: str): Holder =
    if (holder == DemoHolds(l)) Free else holder

  // Models `stop_executions`.
  pure def askedToStop(d: Launch): Launch =
    if (d.connected) { ...d, stopAsked: true } else forgotten(d)

  action unchangedGhosts = all {
    removed' = removed, restarts' = restarts, stopped' = stopped, ranAfterStop' = ranAfterStop,
    ranAfterFailing' = ranAfterFailing, ranWithoutLease' = ranWithoutLease,
  }

  // Models `Demos::start`, `started`.
  action ask(l: str): bool = all {
    not(removed),
    launch(l).request == Idle,
    launch(l).answer == NoAnswer,
    val begun = launch(l).start != NoStart or launch(l).recorded
    launches' = launches.set(l, { ...launch(l), request: if (begun) Waiting else Replacing }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `replace_running`, `decide::replacement`.
  action replaceStops(l: str, m: str): bool = all {
    launch(l).request == Replacing,
    m != l,
    launch(m).recorded,
    not(launch(m).stopAsked),
    launches' = launches.set(m, askedToStop(launch(m))),
    lease' = if (launch(m).connected) lease else released(lease, m),
    unchangedGhosts,
  }

  // Models `Replacement::Done`.
  action replaced(l: str): bool = all {
    launch(l).request == Replacing,
    not(otherRecorded(l)),
    launches' = launches.set(l, { ...launch(l), request: Reserving }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `Replacement::Fail`.
  action replaceTimesOut(l: str): bool = all {
    launch(l).request == Replacing,
    LAUNCHES.exists(m => m != l and launch(m).recorded and launch(m).stopAsked),
    launches' = launches.set(l, { ...launch(l), request: Answered, answer: AnsweredFailed }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `Provider::provide`.
  action reserve(l: str): bool = all {
    launch(l).request == Reserving,
    match lease {
      | DemoHolds(m) => all {
          launches' = launches.set(l, { ...launch(l), request: Answered, answer: AnsweredBusy }),
          lease' = lease,
        }
      | _ => all {
          launches' = launches.set(l, { ...launch(l), request: Beginning }),
          lease' = AgentHolds,
        }
    },
    unchangedGhosts,
  }

  // Models `Demos::begin`, `decide::begin`.
  action begin(l: str): bool = all {
    launch(l).request == Beginning,
    if (launch(l).start != NoStart) all {
      launches' = launches.set(l, { ...launch(l), request: Waiting }),
    } else if (anyRecorded) all {
      launches' = launches.set(l, { ...launch(l), request: Replacing }),
    } else all {
      launches' = LAUNCHES.mapBy(m =>
        if (m == l) { ...launch(m), request: Waiting, start: Placing, placeDue: true }
        else if (launch(m).start == Placing) { ...launch(m), start: Failed }
        else launch(m)),
    },
    lease' = lease,
    unchangedGhosts,
  }

  // Models `Demos::apply` of `Effect::Place`.
  action place(l: str): bool = all {
    launch(l).placeDue,
    launches' = launches.set(l, { ...launch(l), placeDue: false, worker: WorkerPlaces }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `demo_starts::place`, `fail_start`.
  action workerFails(l: str): bool = all {
    launch(l).worker == WorkerPlaces,
    launches' = launches.set(l, {
      ...launch(l),
      worker: WorkerDone,
      start: if (launch(l).start == Placing) Failed else launch(l).start,
    }),
    lease' = lease,
    unchangedGhosts,
  }

  action workerPlaces(l: str): bool = all {
    launch(l).worker == WorkerPlaces,
    launches' = launches.set(l, { ...launch(l), worker: WorkerDone, wrapper: Spawned }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `records::record`.
  action register(l: str): bool = all {
    launch(l).wrapper == Spawned,
    val refused = removed or anyRecorded
      or LAUNCHES.exists(m => m != l and launch(m).start == Placing)
      or launch(l).start == Running or launch(l).start == Failed
    launches' = launches.set(l,
      if (refused) { ...launch(l), wrapper: Refused }
      else { ...launch(l), wrapper: Registering, recorded: true, connected: true }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `Executions::give_demo_its_leases`, `fail_demo_start`.
  action giveLease(l: str): bool = all {
    launch(l).wrapper == Registering,
    launch(l).connected,
    if (lease == AgentHolds) all {
      launches' = launches.set(l, { ...launch(l), wrapper: Registered }),
      lease' = DemoHolds(l),
    } else all {
      val failed = if (launch(l).start == Placing) Failed else launch(l).start
      launches' = launches.set(l, { ...forgotten(launch(l)), wrapper: Refused, start: failed }),
      lease' = lease,
    },
    unchangedGhosts,
  }

  // Models `record_child`, `mark_run`.
  action runCommand(l: str): bool = {
    val inFlight = launch(l).wrapper == Registered and launch(l).stopAsked
    all {
      launch(l).connected,
      launch(l).wrapper == Registered
        or (launch(l).wrapper == BetweenRuns and not(launch(l).stopAsked)),
      launches' = launches.set(l, { ...launch(l), wrapper: Runs, hasRun: true }),
      lease' = lease,
      removed' = removed,
      restarts' = restarts,
      stopped' = stopped,
      ranAfterStop' = (ranAfterStop or (stopped.contains(l) and not(inFlight))),
      ranAfterFailing' = (ranAfterFailing or launch(l).start == Failed),
      ranWithoutLease' = (ranWithoutLease or lease != DemoHolds(l)),
    }
  }

  action commandExits(l: str): bool = all {
    launch(l).wrapper == Runs,
    launches' = launches.set(l, { ...launch(l), wrapper: BetweenRuns }),
    lease' = lease,
    unchangedGhosts,
  }

  action deliverStop(l: str): bool = all {
    launch(l).connected,
    launch(l).stopAsked,
    launch(l).wrapper == Registered or launch(l).wrapper == Runs or launch(l).wrapper == BetweenRuns,
    launches' = launches.set(l, { ...launch(l), wrapper: Stopping }),
    lease' = lease,
    unchangedGhosts,
  }

  action finish(l: str): bool = all {
    launch(l).connected,
    launch(l).wrapper == Stopping,
    launches' = launches.set(l, forgotten(launch(l))),
    lease' = released(lease, l),
    unchangedGhosts,
  }

  action wrapperDies(l: str): bool = all {
    alive(launch(l).wrapper),
    launches' = launches.set(l, { ...launch(l), wrapper: Ended, connected: false }),
    lease' = lease,
    unchangedGhosts,
  }

  action forgetLost(l: str): bool = all {
    launch(l).recorded,
    launch(l).wrapper == Ended,
    launches' = launches.set(l, forgotten(launch(l))),
    lease' = released(lease, l),
    unchangedGhosts,
  }

  action daemonRestarts = all {
    restarts < 2,
    launches' = LAUNCHES.mapBy(m => {
      ...launch(m),
      request: if (launch(m).request == Answered) Answered else Idle,
      placeDue: false,
      connected: false,
      wrapper: if (launch(m).wrapper == Registering) Ended else launch(m).wrapper,
    }),
    lease' = lease,
    removed' = removed,
    restarts' = restarts + 1,
    stopped' = stopped,
    ranAfterStop' = ranAfterStop,
    ranAfterFailing' = ranAfterFailing,
    ranWithoutLease' = ranWithoutLease,
  }

  action reattach(l: str): bool = all {
    launch(l).recorded,
    not(launch(l).connected),
    alive(launch(l).wrapper),
    launches' = launches.set(l, { ...launch(l), connected: true }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `decide::advance`.
  action driverRuns(l: str): bool = all {
    launch(l).start == Placing,
    launch(l).recorded,
    launch(l).hasRun,
    launches' = launches.set(l, { ...launch(l), start: Running }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `decide::advance`, `Demos::time_out`.
  action driverTimesOut(l: str): bool = all {
    launch(l).start == Placing,
    not(launch(l).recorded),
    launches' = launches.set(l, { ...launch(l), start: Failed }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `records::forget_ended`.
  action forgetStart(l: str): bool = all {
    launch(l).start == Running or launch(l).start == Failed,
    launch(l).worker != WorkerPlaces,
    launch(l).wrapper != Spawned,
    not(launch(l).placeDue),
    launches' = launches.set(l, { ...launch(l), start: Forgotten }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `Demos::outcome`.
  action answer(l: str): bool = all {
    launch(l).request == Waiting,
    launch(l).start != Placing,
    val ran = launch(l).start != Failed and launch(l).recorded
    launches' = launches.set(l, {
      ...launch(l),
      request: Answered,
      answer: if (ran) AnsweredRan else AnsweredFailed,
    }),
    lease' = lease,
    unchangedGhosts,
  }

  // Models `Demos::stop`, `fail_stopped_starts`.
  action stopDemos(removes: bool): bool = all {
    not(removed),
    LAUNCHES.exists(m => launch(m).recorded or launch(m).start == Placing),
    launches' = LAUNCHES.mapBy(m =>
      if (launch(m).recorded) askedToStop(launch(m))
      else if (launch(m).start == Placing) { ...launch(m), start: Failed }
      else launch(m)),
    lease' = LAUNCHES.fold(lease, (holder, m) =>
      if (launch(m).recorded and not(launch(m).connected)) released(holder, m) else holder),
    removed' = (removed or removes),
    restarts' = restarts,
    stopped' = stopped.union(LAUNCHES.filter(m => launch(m).recorded or launch(m).start == Placing)),
    ranAfterStop' = ranAfterStop,
    ranAfterFailing' = ranAfterFailing,
    ranWithoutLease' = ranWithoutLease,
  }

  // Models `stops::plan`, in the transaction of `shoal done`.
  action planStops: bool = all {
    not(removed),
    LAUNCHES.exists(m => launch(m).recorded or launch(m).start == Placing),
    launches' = LAUNCHES.mapBy(m =>
      if (launch(m).recorded) { ...launch(m), stopDue: true }
      else if (launch(m).start == Placing) { ...launch(m), start: Failed }
      else launch(m)),
    lease' = lease,
    removed' = removed,
    restarts' = restarts,
    stopped' = stopped.union(LAUNCHES.filter(m => not(launch(m).recorded) and launch(m).start == Placing)),
    ranAfterStop' = ranAfterStop,
    ranAfterFailing' = ranAfterFailing,
    ranWithoutLease' = ranWithoutLease,
  }

  // Models `Demos::run_stop`, after the commit or in `resume_stops` after a
  // restart.
  action runDueStop(l: str): bool = all {
    launch(l).stopDue,
    launches' = launches.set(l, { ...askedToStop(launch(l)), stopDue: false }),
    lease' = if (launch(l).connected) lease else released(lease, l),
    removed' = removed,
    restarts' = restarts,
    stopped' = stopped.union(Set(l)),
    ranAfterStop' = ranAfterStop,
    ranAfterFailing' = ranAfterFailing,
    ranWithoutLease' = ranWithoutLease,
  }

  action agentEnds = all {
    lease == AgentHolds,
    lease' = Free,
    launches' = launches,
    unchangedGhosts,
  }

  action step = {
    nondet l = LAUNCHES.oneOf()
    nondet m = LAUNCHES.oneOf()
    any {
      ask(l),
      replaceStops(l, m),
      replaced(l),
      replaceTimesOut(l),
      reserve(l),
      begin(l),
      place(l),
      workerFails(l),
      workerPlaces(l),
      register(l),
      giveLease(l),
      runCommand(l),
      commandExits(l),
      deliverStop(l),
      finish(l),
      wrapperDies(l),
      forgetLost(l),
      reattach(l),
      driverRuns(l),
      driverTimesOut(l),
      forgetStart(l),
      answer(l),
      stopDemos(false),
      stopDemos(true),
      planStops,
      runDueStop(l),
      daemonRestarts,
      agentEnds,
    }
  }

  val oneDemo = LAUNCHES.filter(l => launch(l).recorded).size() <= 1
    and LAUNCHES.filter(l => launch(l).wrapper == Runs).size() <= 1

  val oneClaim = LAUNCHES.filter(l => launch(l).start == Placing).size() <= 1

  val stoppedStaysStopped = not(ranAfterStop)

  val failedStaysUnrun = not(ranAfterFailing)

  val answeredRan = LAUNCHES.forall(l => launch(l).answer == AnsweredRan implies launch(l).hasRun)

  val runsWithItsLease = not(ranWithoutLease)

  // A due stop names a recorded demo, so it never reaches a later demo of
  // the name.
  val dueStopsAreRecorded = LAUNCHES.forall(l => launch(l).stopDue implies launch(l).recorded)

  val invariants = oneDemo and oneClaim and stoppedStaysStopped and failedStaysUnrun and answeredRan
    and runsWithItsLease and dueStopsAreRecorded

  action placed(l: str): bool = ask(l)
    .then(replaced(l))
    .then(reserve(l))
    .then(begin(l))
    .then(place(l))
    .then(workerPlaces(l))

  run aStartRunsItsDemoTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(runCommand("a"))
      .then(driverRuns("a"))
      .then(answer("a"))
      .expect(launch("a").answer == AnsweredRan and invariants)

  run aDemoThatTookTheNameIsReplacedTest =
    init
      .then(placed("a"))
      .then(ask("b"))
      .then(replaced("b"))
      .then(reserve("b"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(all { assert(lease == DemoHolds("a")), begin("b") })
      .then(all { assert(launch("b").request == Replacing), replaceStops("b", "a") })
      .expect(launch("a").stopAsked and invariants)

  run aLaterStartSupersedesAPlacingOneTest =
    init
      .then(placed("a"))
      .then(ask("b"))
      .then(replaced("b"))
      .then(reserve("b"))
      .then(begin("b"))
      .then(all { assert(launch("a").start == Failed), register("a") })
      .expect(launch("a").wrapper == Refused and not(launch("a").recorded) and invariants)

  run aRequestSentAgainFindsItsStartTest =
    init
      .then(ask("a"))
      .then(replaced("a"))
      .then(reserve("a"))
      .then(begin("a"))
      .then(daemonRestarts)
      .then(ask("a"))
      .expect(launch("a").request == Waiting and launch("a").start == Placing and invariants)

  run aStopWhileAStartPlacesItsDemoFailsItTest =
    init
      .then(ask("a"))
      .then(replaced("a"))
      .then(reserve("a"))
      .then(begin("a"))
      .then(place("a"))
      .then(stopDemos(false))
      .then(workerPlaces("a"))
      .then(register("a"))
      .then(answer("a"))
      .expect(launch("a").wrapper == Refused and launch("a").answer == AnsweredFailed and invariants)

  run aDueStopRunsAfterARestartTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(runCommand("a"))
      .then(planStops)
      .then(daemonRestarts)
      .then(runDueStop("a"))
      .expect(not(launch("a").recorded) and not(launch("a").stopDue) and invariants)

  run aDueStopSparesTheLaterDemoOfItsNameTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(runCommand("a"))
      .then(planStops)
      .then(daemonRestarts)
      .then(wrapperDies("a"))
      .then(forgetLost("a"))
      .then(placed("b"))
      .then(register("b"))
      .then(giveLease("b"))
      .then(runCommand("b"))
      .expect(not(LAUNCHES.exists(m => launch(m).stopDue)) and launch("b").wrapper == Runs
        and not(launch("b").stopAsked) and invariants)

  run aPlannedStopFailsAStartStillPlacingTest =
    init
      .then(placed("a"))
      .then(planStops)
      .then(register("a"))
      .expect(launch("a").wrapper == Refused and launch("a").start == Failed and invariants)

  run aRecordedDemoKeepsItsStartFromTimingOutTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(driverTimesOut("a"))
      .fail()

  run aSlowWrapperAnswersItsDemoOnceItRunsTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(runCommand("a"))
      .then(driverRuns("a"))
      .then(answer("a"))
      .expect(launch("a").answer == AnsweredRan and invariants)

  run aDemoWhoseLeaseEndedIsRefusedTest =
    init
      .then(placed("a"))
      .then(agentEnds)
      .then(register("a"))
      .then(giveLease("a"))
      .then(answer("a"))
      .expect(launch("a").wrapper == Refused and not(launch("a").recorded)
        and launch("a").answer == AnsweredFailed and invariants)
}
