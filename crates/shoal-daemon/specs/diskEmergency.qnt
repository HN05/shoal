module diskEmergency {
  type Seed = Waiting | Running | Signalled
  type Sample = Idle | Reading | Interrupted

  var seed: Seed
  var held: bool
  var reserve: bool
  var sample: Sample

  // An agent the disk signal stops, which stands while `held` does. Its
  // wrapper waits for the restore after the stop it holds, which the store
  // may lack: a full disk refuses the record, and an idle stop that loses to
  // the signal forgets the one it wrote. Only a stop request cancels the
  // restore.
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

  // The relay pauses a working agent while the signal stands, and the
  // store records the stop or not.
  action signalStop(record: bool): bool = all {
    held,
    agent == Active,
    agent' = Awaiting,
    recorded' = record,
    requested' = requested,
    keepDisk,
  }

  // Each disk pass while the signal stands stops an agent whose stop has no
  // record, and records it when the store can. A pass the store refuses
  // leaves the agent to the signal, without a stop request.
  action diskPass(writable: bool): bool = all {
    held,
    agent != Halted,
    not(recorded),
    agent' = Awaiting,
    recorded' = writable,
    requested' = requested,
    keepDisk,
  }

  // An idle stop records itself and stops the working agent, or finds the
  // agent stopping already and forgets its record.
  action idleStop = all {
    agent != Halted,
    agent' = Awaiting,
    recorded' = agent == Active,
    requested' = requested,
    keepDisk,
  }

  // `shoal stop` records the user's request, which cancels the restore.
  action stopRequest = all {
    agent' = Halted,
    recorded' = false,
    requested' = true,
    keepDisk,
  }

  // The queue admits the waiting restore once the signal ends. It resumes
  // after the stop the wait holds, whatever the store recorded.
  action restore = all {
    not(held),
    agent == Awaiting,
    agent' = Active,
    recorded' = false,
    requested' = requested,
    keepDisk,
  }

  // An agent start without a queue entry, such as `shoal resume --focus`,
  // is refused while the signal stands, which would stop the agent at once.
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
