module diskEmergency {
  type Seed = Waiting | Running | Signalled
  type Sample = Idle | Reading | Interrupted

  var seed: Seed
  var held: bool
  var reserve: bool
  var sample: Sample

  action init = all {
    seed' = Waiting,
    held' = false,
    reserve' = true,
    sample' = Idle,
  }

  action admit = all {
    not(held),
    seed == Waiting,
    seed' = Running,
    held' = held,
    reserve' = reserve,
    sample' = sample,
  }

  action emergency = all {
    held' = true,
    seed' = if (seed == Running) Signalled else seed,
    reserve' = false,
    sample' = if (sample == Idle) Idle else Interrupted,
  }

  action endSeed = all {
    seed != Waiting,
    seed' = Waiting,
    held' = held,
    reserve' = reserve,
    sample' = sample,
  }

  action beginSample = all {
    sample == Idle,
    sample' = Reading,
    held' = held,
    seed' = seed,
    reserve' = reserve,
  }

  action finishSample(healthy: bool): bool = all {
    sample != Idle,
    sample' = Idle,
    seed' = seed,
    held' = (held and not(healthy and sample == Reading)),
    reserve' = (reserve or (healthy and sample == Reading)),
  }

  action step = any {
    admit, emergency, endSeed, beginSample,
    finishSample(false), finishSample(true),
  }

  val invariants = all {
    held implies seed != Running,
    not(reserve) implies held,
    sample == Interrupted implies held,
  }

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
