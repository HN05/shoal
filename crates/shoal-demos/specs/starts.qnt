// The starts of one demo name in one workspace, from each start's request
// to the demo's stop, across daemon restarts, as docs/design/demos.md
// (Starting a demo) describes them. Each action names the code it models in
// `crates/shoal-demos/src`: the request of `starts.rs`, the decisions of
// `starts/decide.rs` that it and the driver of `starts/driver.rs` apply, the
// records of `starts/records.rs` and `records.rs`, and the stops of
// `running.rs`. The worker that places a demo and the wrapper that runs it
// are processes of their own, in `shoal-workers`. The demo's preset leases
// the workspace's simulator for an agent, and the lease passes to the demo
// once its wrapper registers (`give_demo_its_leases`).
module starts {
  // Two launches, so a start replaces or supersedes another of its name.
  pure val LAUNCHES = Set("a", "b")

  // Where a request stands: not sent or lost with its daemon, stopping the
  // running demo of its name, reserving what its preset needs, recording
  // its start, waiting for its start's outcome, or answered.
  type Request = Idle | Replacing | Reserving | Beginning | Waiting | Answered

  type Answer = NoAnswer | AnsweredRan | AnsweredFailed | AnsweredBusy

  // The start's record (`Step`); forgotten an hour after it ran or failed.
  type Start = NoStart | Placing | Running | Failed | Forgotten

  // The worker that places the demo (`shoal_workers::demo_starts`).
  type Worker = NoWorker | WorkerPlaces | WorkerDone

  // The demo's wrapper: spawned in its place, refused its registration,
  // recorded and waiting for its registration's answer, registered,
  // running its command, waiting to run it again, stopping it for the
  // daemon's stop, or ended.
  type Wrapper =
    NoWrapper | Spawned | Refused | Registering | Registered | Runs | BetweenRuns | Stopping | Ended

  // Who holds the workspace's simulator lease the preset takes.
  type Holder = Free | AgentHolds | DemoHolds(str)

  type Launch = {
    request: Request,
    answer: Answer,
    start: Start,
    // Whether the start's place effect waits to start after its commit.
    placeDue: bool,
    worker: Worker,
    wrapper: Wrapper,
    // Whether the demo is recorded with its execution (`demos` row).
    recorded: bool,
    hasRun: bool,
    // Whether its wrapper is connected to the running daemon.
    connected: bool,
    // Whether a stop is recorded for its execution.
    stopAsked: bool,
  }

  var launches: str -> Launch
  var lease: Holder
  var removed: bool
  // How many times the daemon restarted, which bounds the restarts a trace
  // spends its steps on.
  var restarts: int
  // The launches a stop covered: each start that claimed the name and each
  // recorded demo, when the stop ran.
  var stopped: Set[str]
  // Whether a covered demo began a run after its stop, other than the first
  // run its wrapper spawned while the stop was on its way.
  var ranAfterStop: bool
  // Whether a demo began a run once its start had failed.
  var ranAfterFailing: bool
  // Whether a demo began a run without holding its simulator lease.
  var ranWithoutLease: bool

  pure val idle: Launch = {
    request: Idle, answer: NoAnswer, start: NoStart, placeDue: false, worker: NoWorker,
    wrapper: NoWrapper, recorded: false, hasRun: false, connected: false, stopAsked: false,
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

  // Whether another launch than `l` has its demo recorded under the name.
  def otherRecorded(l: str): bool = LAUNCHES.exists(m => m != l and launch(m).recorded)

  def anyRecorded: bool = LAUNCHES.exists(m => launch(m).recorded)

  pure def alive(w: Wrapper): bool =
    w == Registering or w == Registered or w == Runs or w == BetweenRuns or w == Stopping

  // `forget_execution`: once the demo's processes are proven stopped, its
  // leases go, then `execution_ending` fails a start whose command never
  // ran, then its record goes with the execution.
  pure def forgotten(d: Launch): Launch = {
    ...d,
    recorded: false,
    connected: false,
    wrapper: if (alive(d.wrapper)) Ended else d.wrapper,
    start: if (d.start == Placing and not(d.hasRun)) Failed else d.start,
  }

  pure def released(holder: Holder, l: str): Holder =
    if (holder == DemoHolds(l)) Free else holder

  // `stop_executions`: a connected wrapper is asked to stop, which its
  // record keeps; a disconnected one has its processes stopped and is
  // forgotten.
  pure def askedToStop(d: Launch): Launch =
    if (d.connected) { ...d, stopAsked: true } else forgotten(d)

  action unchangedGhosts = all {
    removed' = removed, restarts' = restarts, stopped' = stopped, ranAfterStop' = ranAfterStop,
    ranAfterFailing' = ranAfterFailing, ranWithoutLease' = ranWithoutLease,
  }

  // `Demos::start`: a client sends the request, or sends it again after a
  // daemon restart lost it. `started` finds a start its launch began, by its
  // record or its running demo, and waits for it.
  action ask(l: str): bool = all {
    not(removed),
    launch(l).request == Idle,
    launch(l).answer == NoAnswer,
    val begun = launch(l).start != NoStart or launch(l).recorded
    launches' = launches.set(l, { ...launch(l), request: if (begun) Waiting else Replacing }),
    lease' = lease,
    unchangedGhosts,
  }

  // `replace_running` with `decide::replacement`: the request asks the
  // running demo of its name to stop once.
  action replaceStops(l: str, m: str): bool = all {
    launch(l).request == Replacing,
    m != l,
    launch(m).recorded,
    not(launch(m).stopAsked),
    launches' = launches.set(m, askedToStop(launch(m))),
    lease' = if (launch(m).connected) lease else released(lease, m),
    unchangedGhosts,
  }

  // `decide::replacement` returns `Done` once no other demo has the name.
  action replaced(l: str): bool = all {
    launch(l).request == Replacing,
    not(otherRecorded(l)),
    launches' = launches.set(l, { ...launch(l), request: Reserving }),
    lease' = lease,
    unchangedGhosts,
  }

  // `Replacement::Fail`: the demo it asked to stop did not end in time.
  action replaceTimesOut(l: str): bool = all {
    launch(l).request == Replacing,
    LAUNCHES.exists(m => m != l and launch(m).recorded and launch(m).stopAsked),
    launches' = launches.set(l, { ...launch(l), request: Answered, answer: AnsweredFailed }),
    lease' = lease,
    unchangedGhosts,
  }

  // `Provider::provide`: the agent's lease of the workspace's simulator,
  // which a request repeats safely; busy while another demo holds it.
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

  // `Demos::begin` with `decide::begin`: a start recorded before stays; a
  // demo that took the name sends the request back to replace it; else the
  // start claims the name, failing an earlier claim, and its place effect
  // waits for the commit.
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

  // `Demos::apply` of `Effect::Place`: the daemon starts the worker.
  action place(l: str): bool = all {
    launch(l).placeDue,
    launches' = launches.set(l, { ...launch(l), placeDue: false, worker: WorkerPlaces }),
    lease' = lease,
    unchangedGhosts,
  }

  // `demo_starts::place` fails before its wrapper runs, and `fail_start`
  // fails its start.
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

  // The host opens the demo's place and spawns its wrapper there.
  action workerPlaces(l: str): bool = all {
    launch(l).worker == WorkerPlaces,
    launches' = launches.set(l, { ...launch(l), worker: WorkerDone, wrapper: Spawned }),
    lease' = lease,
    unchangedGhosts,
  }

  // `records::record` in the transaction that registers the wrapper's
  // execution. A name another demo holds or another start claims refuses
  // it, and so does its own start once ended.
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

  // `Executions::give_demo_its_leases` before registration answers: the
  // agent's lease becomes the demo's; when no lease holds the device any
  // more, `fail_demo_start` fails the start and the execution is forgotten,
  // refusing the wrapper.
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

  // `record_child` with `mark_run`: the wrapper's first run spawns its
  // command at once, even while a stop is on its way; a later run waits for
  // the daemon's release, which a recorded stop overtakes.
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

  // The command exits, and the wrapper waits to run it again.
  action commandExits(l: str): bool = all {
    launch(l).wrapper == Runs,
    launches' = launches.set(l, { ...launch(l), wrapper: BetweenRuns }),
    lease' = lease,
    unchangedGhosts,
  }

  // The recorded stop reaches the connected wrapper, which stops its
  // command.
  action deliverStop(l: str): bool = all {
    launch(l).connected,
    launch(l).stopAsked,
    launch(l).wrapper == Registered or launch(l).wrapper == Runs or launch(l).wrapper == BetweenRuns,
    launches' = launches.set(l, { ...launch(l), wrapper: Stopping }),
    lease' = lease,
    unchangedGhosts,
  }

  // The stopped wrapper finishes, and the daemon forgets its execution.
  action finish(l: str): bool = all {
    launch(l).connected,
    launch(l).wrapper == Stopping,
    launches' = launches.set(l, forgotten(launch(l))),
    lease' = released(lease, l),
    unchangedGhosts,
  }

  // The wrapper dies, as when its terminal closes; its record stays until
  // the daemon proves its processes stopped.
  action wrapperDies(l: str): bool = all {
    alive(launch(l).wrapper),
    launches' = launches.set(l, { ...launch(l), wrapper: Ended, connected: false }),
    lease' = lease,
    unchangedGhosts,
  }

  // Recovery forgets an execution whose wrapper is gone.
  action forgetLost(l: str): bool = all {
    launch(l).recorded,
    launch(l).wrapper == Ended,
    launches' = launches.set(l, forgotten(launch(l))),
    lease' = released(lease, l),
    unchangedGhosts,
  }

  // The daemon restarts: requests and effects that waited in its memory
  // go, and wrappers lose their connections. Records stay.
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

  // A live wrapper reattaches to the new daemon.
  action reattach(l: str): bool = all {
    launch(l).recorded,
    not(launch(l).connected),
    alive(launch(l).wrapper),
    launches' = launches.set(l, { ...launch(l), connected: true }),
    lease' = lease,
    unchangedGhosts,
  }

  // `decide::advance`: the driver moves a start whose demo ran to running.
  action driverRuns(l: str): bool = all {
    launch(l).start == Placing,
    launch(l).recorded,
    launch(l).hasRun,
    launches' = launches.set(l, { ...launch(l), start: Running }),
    lease' = lease,
    unchangedGhosts,
  }

  // `decide::advance` with `Demos::time_out`: a start whose wrapper did not
  // record its demo within the limit fails. A recorded demo's start ends
  // with the demo.
  action driverTimesOut(l: str): bool = all {
    launch(l).start == Placing,
    not(launch(l).recorded),
    launches' = launches.set(l, { ...launch(l), start: Failed }),
    lease' = lease,
    unchangedGhosts,
  }

  // `records::forget_ended`, an hour after the start ran or failed, by
  // when its worker placed its wrapper and the wrapper registered.
  action forgetStart(l: str): bool = all {
    launch(l).start == Running or launch(l).start == Failed,
    launch(l).worker != WorkerPlaces,
    launch(l).wrapper != Spawned,
    not(launch(l).placeDue),
    launches' = launches.set(l, { ...launch(l), start: Forgotten }),
    lease' = lease,
    unchangedGhosts,
  }

  // `Demos::outcome`: the request answers its start's outcome once it
  // leaves `placing`.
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

  // `Demos::stop`, which `shoal demo stop` and `shoal done` run, and a
  // removal: `fail_stopped_starts` fails a start that claims the name while
  // its demo is not recorded, then every recorded demo of the name is asked
  // to stop. A removal also deletes the workspace with its starts, which
  // refuses what registers there after.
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

  // The agent that holds the simulator lease stops, which ends its leases.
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
      daemonRestarts,
      agentEnds,
    }
  }

  // At most one demo of the name is recorded, so at most one runs its
  // command.
  val oneDemo = LAUNCHES.filter(l => launch(l).recorded).size() <= 1
    and LAUNCHES.filter(l => launch(l).wrapper == Runs).size() <= 1

  // At most one start claims the name (`demo_start_claims`).
  val oneClaim = LAUNCHES.filter(l => launch(l).start == Placing).size() <= 1

  // A stopped demo never runs again.
  val stoppedStaysStopped = not(ranAfterStop)

  // A start that failed never runs its demo.
  val failedStaysUnrun = not(ranAfterFailing)

  // A request answers that its demo ran only for a demo that did.
  val answeredRan = LAUNCHES.forall(l => launch(l).answer == AnsweredRan implies launch(l).hasRun)

  // A demo runs only while it holds its preset's lease.
  val runsWithItsLease = not(ranWithoutLease)

  val invariants = oneDemo and oneClaim and stoppedStaysStopped and failedStaysUnrun and answeredRan
    and runsWithItsLease

  // A request records its start, and its worker places the demo.
  action placed(l: str): bool = ask(l)
    .then(replaced(l))
    .then(reserve(l))
    .then(begin(l))
    .then(place(l))
    .then(workerPlaces(l))

  // A start runs its demo and answers it.
  run aStartRunsItsDemoTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(runCommand("a"))
      .then(driverRuns("a"))
      .then(answer("a"))
      .expect(launch("a").answer == AnsweredRan and invariants)

  // A demo that took the name since the request replaced the earlier one
  // sends the request back to replace it.
  run aDemoThatTookTheNameIsReplacedTest =
    init
      .then(placed("a"))
      .then(ask("b"))
      .then(replaced("b"))
      .then(reserve("b"))
      .then(register("a"))
      .then(giveLease("a"))
      // The demo took the lease the request reserved.
      .then(all { assert(lease == DemoHolds("a")), begin("b") })
      .then(all { assert(launch("b").request == Replacing), replaceStops("b", "a") })
      .expect(launch("a").stopAsked and invariants)

  // A later start takes over the name from one that still places its
  // demo, whose wrapper is then refused.
  run aLaterStartSupersedesAPlacingOneTest =
    init
      .then(placed("a"))
      .then(ask("b"))
      .then(replaced("b"))
      .then(reserve("b"))
      .then(begin("b"))
      .then(all { assert(launch("a").start == Failed), register("a") })
      .expect(launch("a").wrapper == Refused and not(launch("a").recorded) and invariants)

  // A request sent again after a daemon restart finds its start by its
  // launch and waits for it, without recording it again.
  run aRequestSentAgainFindsItsStartTest =
    init
      .then(ask("a"))
      .then(replaced("a"))
      .then(reserve("a"))
      .then(begin("a"))
      .then(daemonRestarts)
      .then(ask("a"))
      .expect(launch("a").request == Waiting and launch("a").start == Placing and invariants)

  // A stop while a start still places its demo fails the start, so its
  // wrapper, placed after, never runs the demo.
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

  // A wrapper that records its demo before the limit but runs its command
  // after it, as behind a slow setup, keeps its start from timing out.
  run aRecordedDemoKeepsItsStartFromTimingOutTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(driverTimesOut("a"))
      .fail()

  // That start then answers the demo once it runs.
  run aSlowWrapperAnswersItsDemoOnceItRunsTest =
    init
      .then(placed("a"))
      .then(register("a"))
      .then(giveLease("a"))
      .then(runCommand("a"))
      .then(driverRuns("a"))
      .then(answer("a"))
      .expect(launch("a").answer == AnsweredRan and invariants)

  // The agent that leased the simulator ends before the demo's wrapper
  // registers: the demo is refused instead of running on a device nobody
  // leases.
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
