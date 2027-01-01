module diskEmergency {
  type Seed = Waiting | Running | Signalled
  type Sample = Idle | Reading | Interrupted

  var seed: Seed
  var held: bool
  var reserve: bool
  var sample: Sample

  type Agent = Active | Awaiting | Halted

  var agent: Agent
  var recorded: bool
  var requested: bool

  action init = all {
    seed' = Waiting,
    held' = false,
    reserve' = true,
    sample' = Idle,
    agent' = Active,
    recorded' = false,
    requested' = false,
  }

  action keepAgent = all {
    agent' = agent,
    recorded' = recorded,
    requested' = requested,
  }

  action keepDisk = all {
    seed' = seed,
    held' = held,
    reserve' = reserve,
    sample' = sample,
  }

  action admit = all {
    not(held),
    seed == Waiting,
    seed' = Running,
    held' = held,
    reserve' = reserve,
    sample' = sample,
    keepAgent,
  }

  action emergency = all {
    held' = true,
    seed' = if (seed == Running) Signalled else seed,
    reserve' = false,
    sample' = if (sample == Idle) Idle else Interrupted,
    keepAgent,
  }

  action endSeed = all {
    seed != Waiting,
    seed' = Waiting,
    held' = held,
    reserve' = reserve,
    sample' = sample,
    keepAgent,
  }

  action beginSample = all {
    sample == Idle,
    sample' = Reading,
    held' = held,
    seed' = seed,
    reserve' = reserve,
    keepAgent,
  }

  action finishSample(healthy: bool): bool = all {
    sample != Idle,
    sample' = Idle,
    seed' = seed,
    held' = (held and not(healthy and sample == Reading)),
    reserve' = (reserve or (healthy and sample == Reading)),
    keepAgent,
  }

  action signalStop(record: bool): bool = all {
    held,
    agent == Active,
    agent' = Awaiting,
    recorded' = record,
    requested' = requested,
    keepDisk,
  }

  action diskPass(writable: bool): bool = all {
    held,
    agent != Halted,
    not(recorded),
    agent' = Awaiting,
    recorded' = writable,
    requested' = requested,
    keepDisk,
  }

  action idleStop = all {
    agent != Halted,
    agent' = Awaiting,
    recorded' = agent == Active,
    requested' = requested,
    keepDisk,
  }

  action stopRequest = all {
    agent' = Halted,
    recorded' = false,
    requested' = true,
    keepDisk,
  }

  action restore = all {
    not(held),
    agent == Awaiting,
    agent' = Active,
    recorded' = false,
    requested' = requested,
    keepDisk,
  }

  action startUnqueued = all {
    not(held),
    agent == Halted,
    agent' = Active,
    recorded' = false,
    requested' = false,
    keepDisk,
  }

  action step = any {
    admit, emergency, endSeed, beginSample,
    finishSample(false), finishSample(true),
    signalStop(false), signalStop(true), diskPass(false), diskPass(true),
    idleStop, stopRequest, restore,
    startUnqueued,
  }

  val invariants = all {
    held implies seed != Running,
    not(reserve) implies held,
    sample == Interrupted implies held,
    agent == Halted implies requested,
  }

  run aSignalStopWithoutARecordRestoresTest =
    init.then(emergency).then(signalStop(false))
      .then(beginSample).then(finishSample(true)).then(restore)
      .expect(agent == Active and invariants)

  run aDiskPassTheStoreRefusesKeepsTheRestoreTest =
    init.then(emergency).then(signalStop(false)).then(diskPass(false))
      .then(beginSample).then(finishSample(true)).then(restore)
      .expect(agent == Active and invariants)

  run anIdleStopBesideTheSignalKeepsTheRestoreTest =
    init.then(emergency).then(signalStop(true)).then(idleStop)
      .then(beginSample).then(finishSample(true)).then(restore)
      .expect(agent == Active and not(recorded) and invariants)

  run aStopRequestCancelsTheRestoreTest =
    init.then(emergency).then(signalStop(false)).then(stopRequest)
      .then(beginSample).then(finishSample(true))
      .expect(agent == Halted and invariants)
      .then(restore.fail())

  run anUnqueuedStartWaitsOutTheSignalTest =
    init.then(emergency).then(signalStop(true)).then(stopRequest)
      .then(startUnqueued.fail())

  run anUnqueuedStartRunsOnceTheSignalEndsTest =
    init.then(emergency).then(signalStop(true)).then(stopRequest)
      .then(beginSample).then(finishSample(true)).then(startUnqueued)
      .expect(agent == Active and invariants)

  run aSecondFillInvalidatesRecoveryTest =
    init.then(admit).then(emergency).then(endSeed)
      .then(beginSample).then(emergency).then(finishSample(true))
      .expect(held and not(reserve) and invariants)

  run onlyAFreshSampleReopensAdmissionTest =
    init.then(emergency).then(beginSample).then(finishSample(false))
      .then(beginSample).then(finishSample(true)).then(admit)
      .expect(seed == Running and reserve and invariants)

  type Wrapper = Working | Pausing | Recovering | Cancelled

  pure def stop(wrapper: Wrapper, manual: bool): Wrapper =
    if (manual) Cancelled
    else if (wrapper == Working) Pausing
    else wrapper

  pure def paused(wrapper: Wrapper): Wrapper =
    if (wrapper == Pausing) Recovering else wrapper

  run delayedDiskStopKeepsRecoveryTest =
    init.expect(
      stop(paused(stop(Working, false)), false) == Recovering and
      paused(stop(stop(Working, false), false)) == Recovering and
      stop(paused(stop(Working, false)), true) == Cancelled
    )

  type Job = Preparing | Launching | Launched | Deferred
  type Plan = WatchLaunch | Rerun | Released

  pure def afterSnapshot(job: Job): Job =
    match job {
      | Preparing => Deferred
      | Launching => Launched
      | _ => job
    }

  pure def settle(plan: Plan, job: Job): Plan =
    if (plan != WatchLaunch) plan
    else if (job == Launched) Rerun
    else if (job == Deferred) Released
    else WatchLaunch

  run anInFlightLaunchKeepsItsRerunTest =
    init.expect(
      settle(WatchLaunch, Launching) == WatchLaunch and
      settle(WatchLaunch, afterSnapshot(Launching)) == Rerun and
      settle(WatchLaunch, afterSnapshot(Preparing)) == Released
    )
}
