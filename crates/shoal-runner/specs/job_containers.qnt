// The removal of a CI job's containers, as docs/design/runner.md (Leftover
// containers) describes it: the job's claim and record come before its
// containers, a removal records what it deletes before it deletes anything,
// and the sweep lists the containers before it reads the claims and
// records. Each action names the code it models: `record_container_job`,
// `record_created_job_containers`, `record_running_job_containers`,
// `finish_job_containers`,
// `sweep_job_containers`, `unclaimed_container_jobs` and
// `remove_containers` in `crates/shoal-runner/src/jobs/containers.rs`,
// `job_container_removal` and `remove_job_containers` in
// `crates/shoal-leases/src/containers/jobs.rs`, and the proxy of
// `crates/shoal-engine-proxy`.
//
// One job, with one container that mounts one volume, on the runtime API the
// job's record names. The store keeps what a crash leaves; a pass's step is
// lost. The API may stop answering at any time, or a request outlast its
// limit. forgejo-runner's own cleanup at the job's end deletes the
// container, then its volume, and may end between the two. The proxy that
// the job's wrapper serves the runner records what a create makes before it
// forwards the create. A pass, and a stop before it signals the runner,
// also record what a running job's container holds, which `note` stands
// for. The runner's records and removals of a job's containers run one at
// a time under a stored claim, each from the record as it stands then, so
// one pass stands for them all.
module job_containers {
  // Where the runner's pass stands for the job's containers.
  type Pass = Idle | Listed | Removing

  // Whether the job is claimed, has ended, and has started its container.
  var claimed: bool
  var ended: bool
  var launched: bool
  // Whether the store keeps the job's record, and whether the record's
  // removal names the volume.
  var recorded: bool
  var planned: bool
  // Whether the runtime keeps the job's labelled container and its volume,
  // and whether it answers.
  var container: bool
  var volume: bool
  var up: bool
  var pass: Pass
  // Whether the sweep's listing showed the container.
  var listed: bool
  // Ghost: a removal deleted the container of a job still running.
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

  // The runner claims the job.
  action claim = all {
    not(claimed), not(ended), not(launched),
    claimed' = true,
    ended' = ended, launched' = launched, recorded' = recorded,
    planned' = planned, container' = container, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // `record_container_job`: the runner records the job's runtime API
  // before the launch.
  action record = all {
    claimed, not(ended), not(launched), not(recorded),
    recorded' = true,
    planned' = false,
    claimed' = claimed, ended' = ended, launched' = launched,
    container' = container, volume' = volume, up' = up, pass' = pass,
    listed' = listed, cutLive' = cutLive,
  }

  // `record_created_job_containers`: the proxy records what the
  // container's create makes, its volume included, before it forwards the
  // create. It waits out a removal, whose claim it takes.
  action recordCreate = all {
    pass != Removing, claimed, recorded, not(ended), not(launched),
    planned' = true,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, container' = container, volume' = volume,
    up' = up, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // forgejo-runner starts the job's container with its volume, through
  // the proxy.
  action launch = all {
    claimed, recorded, planned, not(ended), not(launched), up,
    launched' = true,
    container' = true,
    volume' = true,
    claimed' = claimed, ended' = ended, recorded' = recorded,
    planned' = planned, up' = up, pass' = pass, listed' = listed,
    cutLive' = cutLive,
  }

  // The job's runner ends, or its claim gives up before the launch. A
  // runner that ends inside its own cleanup leaves its volume behind.
  action end = all {
    claimed, not(ended),
    ended' = true,
    claimed' = claimed, launched' = launched, recorded' = recorded,
    planned' = planned, container' = container, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // `record_running_job_containers` and `record_stopping_job_containers`:
  // a pass, or a stop before it signals the runner, records what the
  // running job's container holds, the volume it mounts included.
  action note = all {
    pass == Idle, claimed, not(ended), recorded, container, up,
    planned' = true,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, container' = container, volume' = volume,
    up' = up, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // forgejo-runner's own cleanup as the job ends deletes its container,
  // then its volume.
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

  // The ended job's workspace goes, and its claim with it, whatever its
  // containers' removal did.
  action unclaim = all {
    claimed, ended,
    claimed' = false,
    ended' = ended, launched' = launched, recorded' = recorded,
    planned' = planned, container' = container, volume' = volume, up' = up,
    pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // The runtime stops or starts answering.
  action toggle = all {
    up' = not(up),
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, pass' = pass, listed' = listed, cutLive' = cutLive,
  }

  // `remove_containers`: the runtime lists the job's container, and the
  // removal records what it deletes, the volume the container mounts
  // included, before it deletes anything.
  action plan = all {
    up,
    recorded' = true,
    planned' = (planned or container),
    pass' = Removing,
    claimed' = claimed, ended' = ended, launched' = launched,
    container' = container, volume' = volume, up' = up, listed' = listed,
    cutLive' = cutLive,
  }

  // `finish_job_containers`: the end of a claimed job removes its
  // containers, as `remove_stopped_job_containers` does once a stop or a
  // cut-off has ended its runner.
  action finish = all {
    pass == Idle, claimed, ended, recorded,
    plan,
  }

  // `unclaimed_container_jobs`: the sweep lists the containers first.
  action sweepList = all {
    pass == Idle, up,
    pass' = Listed,
    listed' = container,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, up' = up, cutLive' = cutLive,
  }

  // It then reads the claims and records, and removes the containers of a
  // job it listed or recorded that no claim holds.
  action sweepTake = all {
    pass == Listed, not(claimed), recorded or listed,
    plan,
  }

  // Or it leaves the job.
  action sweepLeave = all {
    pass == Listed,
    claimed or not(recorded or listed),
    pass' = Idle,
    claimed' = claimed, ended' = ended, launched' = launched,
    recorded' = recorded, planned' = planned, container' = container,
    volume' = volume, up' = up, listed' = listed, cutLive' = cutLive,
  }

  // `remove_job_containers` deletes the container, then the volume. Each
  // delete needs the runtime to answer.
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

  // Once both deletes succeeded, the runner forgets the job.
  action forget = all {
    pass == Removing, not(container), not(planned and volume),
    recorded' = false,
    planned' = false,
    pass' = Idle,
    claimed' = claimed, ended' = ended, launched' = launched,
    container' = container, volume' = volume, up' = up, listed' = listed,
    cutLive' = cutLive,
  }

  // A request fails while the runtime does not answer or outlasts its
  // limit, and the pass's step ends; or the daemon restarts, and the step
  // is lost. The record stays.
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
    note,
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

  // The runtime lists the job's container while it stands, and its record
  // names the volume once the container went: a removal always finds what
  // the job left.
  val leftoversFound = and {
    container implies recorded,
    (volume and not(container) and ended) implies (recorded and planned),
  }

  // No removal deletes the container of a job that still runs.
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
