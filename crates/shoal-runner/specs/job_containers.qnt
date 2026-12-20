// The actions model `crates/shoal-runner/src/jobs/containers.rs`,
// `job_container_removal` and `remove_job_containers` in
// `crates/shoal-leases/src/containers/jobs.rs`, and the proxy of
// `crates/shoal-engine-proxy`.
module job_containers {
  type Pass = Idle | Listed | Removing

  var claimed: bool
  var ended: bool
  var launched: bool
  var recorded: bool
  var planned: bool
  var container: bool
  var volume: bool
  var up: bool
  var pass: Pass
  var listed: bool
  var cutLive: bool

  action init = all {
    claimed' = false,
    ended' = false,
    launched' = false,
    recorded' = false,
    planned' = false,
    container' = false,
    volume' = false,
    up' = true,
    pass' = Idle,
    listed' = false,
    cutLive' = false,
  }

  action claim = all {
    not(claimed), not(ended), not(launched),
    claimed' = true,
    ended' = ended, launched' = launched, recorded' = recorded,
    planned' = planned, container' = container, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // Models `record_container_job`.
  action record = all {
    claimed, not(ended), not(launched), not(recorded),
    recorded' = true,
    planned' = false,
    claimed' = claimed, ended' = ended, launched' = launched,
    container' = container, volume' = volume, up' = up, pass' = pass,
    listed' = listed, cutLive' = cutLive,
  }

  // Models `record_created_job_containers`.
  action recordCreate = all {
    pass != Removing, claimed, recorded, not(ended), not(launched),
    planned' = true,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, container' = container, volume' = volume,
    up' = up, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  action launch = all {
    claimed, recorded, planned, not(ended), not(launched), up,
    launched' = true,
    container' = true,
    volume' = true,
    claimed' = claimed, ended' = ended, recorded' = recorded,
    planned' = planned, up' = up, pass' = pass, listed' = listed,
    cutLive' = cutLive,
  }

  action end = all {
    claimed, not(ended),
    ended' = true,
    claimed' = claimed, launched' = launched, recorded' = recorded,
    planned' = planned, container' = container, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  action runnerDeletesContainer = all {
    container, not(ended), up,
    container' = false,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  action runnerDeletesVolume = all {
    not(container), volume, not(ended), up,
    volume' = false,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    up' = up, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  action unclaim = all {
    claimed, ended,
    claimed' = false,
    ended' = ended, launched' = launched, recorded' = recorded,
    planned' = planned, container' = container, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  action toggle = all {
    up' = not(up),
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // Models `remove_containers`.
  action plan = all {
    up,
    recorded' = true,
    planned' = (planned or container),
    pass' = Removing,
    claimed' = claimed, ended' = ended, launched' = launched,
    container' = container, volume' = volume, up' = up, listed' = listed,
    cutLive' = cutLive,
  }

  // Models `finish_job_containers`, `remove_stopped_job_containers`.
  action finish = all {
    pass == Idle, claimed, ended, recorded,
    plan,
  }

  // Models `unclaimed_container_jobs`.
  action sweepList = all {
    pass == Idle, up,
    pass' = Listed,
    listed' = container,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, up' = up, cutLive' = cutLive,
  }

  // Models `sweep_job_containers`.
  action sweepTake = all {
    pass == Listed, not(claimed), recorded or listed,
    plan,
  }

  action sweepLeave = all {
    pass == Listed,
    claimed or not(recorded or listed),
    pass' = Idle,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, up' = up, listed' = listed, cutLive' = cutLive,
  }

  // Models `remove_job_containers` in `shoal-leases`.
  action deleteContainer = all {
    pass == Removing, up, container,
    container' = false,
    cutLive' = (cutLive or not(ended)),
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, volume' = volume, up' = up,
    pass' = pass, listed' = listed,
  }

  action deleteVolume = all {
    pass == Removing, up, not(container), planned, volume,
    volume' = false,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    up' = up, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // Models `records::forget`.
  action forget = all {
    pass == Removing, not(container), not(planned and volume),
    recorded' = false,
    planned' = false,
    pass' = Idle,
    claimed' = claimed, ended' = ended, launched' = launched,
    container' = container, volume' = volume, up' = up, listed' = listed,
    cutLive' = cutLive,
  }

  action stop = all {
    pass != Idle,
    pass' = Idle,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, up' = up, listed' = listed, cutLive' = cutLive,
  }

  action step = any {
    claim,
    record,
    recordCreate,
    launch,
    end,
    runnerDeletesContainer,
    runnerDeletesVolume,
    unclaim,
    toggle,
    finish,
    sweepList,
    sweepTake,
    sweepLeave,
    deleteContainer,
    deleteVolume,
    forget,
    stop,
  }

  val leftoversFound = and {
    container implies recorded,
    (volume and not(container) and ended) implies (recorded and planned),
  }

  val noRunningJobCut = not(cutLive)

  val invariants = and {
    leftoversFound,
    noRunningJobCut,
  }

  run aJobsEndRemovesItsContainerAndForgetsItTest =
    init
      .then(claim)
      .then(record)
      .then(recordCreate)
      .then(launch)
      .then(end)
      .then(finish)
      .then(deleteContainer)
      .then(deleteVolume)
      .then(forget)
      .expect(not(recorded) and not(container) and not(volume) and invariants)

  run aRemovalCutShortFinishesFromItsRecordAfterTheClaimWentTest =
    init
      .then(claim)
      .then(record)
      .then(recordCreate)
      .then(launch)
      .then(end)
      .then(finish)
      .then(deleteContainer)
      .then(stop)
      .then(unclaim)
      .expect(volume and recorded and planned and invariants)
      .then(sweepList)
      .then(sweepTake)
      .then(deleteVolume)
      .then(forget)
      .expect(not(volume) and not(recorded))

  run aRemovalWhileTheRuntimeDoesNotAnswerKeepsTheRecordTest =
    init
      .then(claim)
      .then(record)
      .then(recordCreate)
      .then(launch)
      .then(end)
      .then(toggle)
      .then(unclaim)
      .expect(recorded and container and invariants)
      .then(toggle)
      .then(sweepList)
      .then(sweepTake)
      .then(deleteContainer)
      .then(deleteVolume)
      .then(forget)
      .expect(not(container) and not(volume) and not(recorded))

  run aSweepThatListedBeforeTheLaunchSparesTheJobTest =
    init
      .then(sweepList)
      .then(claim)
      .then(record)
      .then(recordCreate)
      .then(launch)
      .then(sweepLeave)
      .expect(container and recorded and not(cutLive))

  run aRunnerEndingInItsOwnCleanupLeavesItsVolumeToTheRecordTest =
    init
      .then(claim)
      .then(record)
      .then(recordCreate)
      .then(launch)
      .then(runnerDeletesContainer)
      .then(end)
      .expect(volume and not(container) and planned and invariants)
      .then(finish)
      .then(deleteVolume)
      .then(forget)
      .expect(not(volume) and not(recorded))
}
