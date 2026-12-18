// The containers of a seed build in an image, as docs/design/repositories.md
// (Seeds in an image) describes them: a step records the runtime's API in
// the seed directory before it starts its container, a removal is retried
// until the runtime confirms the container gone, and only then is the record
// deleted. Whoever takes the seed's gate to touch the worktree or the caches
// first removes what a record names, or with an idle seed's pause finds none.
// A user may delete a record whose container no longer runs, which ends the
// removal. Each action's comment names the code it models.
//
// One repository's seed, with one step's container at a time. The seed
// directory's record and the container outlive a daemon's end; the gate,
// what its holder was doing and whether the daemon refreshed the seed since
// it started do not. The runtime's API may stop answering at any time.
module seedContainers {
  // Who holds the seed's gate: a refresh's recovery, a build, an operation
  // that stops builds first, such as a removal of the seed or a move of the
  // repository, or an emptying of the caches, which takes an idle gate.
  type Holder = Free | Refresh | Build | Exclusive | Emptying

  // Where the holder stands: removing what a record names, doing its work,
  // or, for a build, between its steps, with a step's launch recorded, with
  // its container started, or with that container removed.
  type Stage = Recover | Work | Steps | Marked | Launched | Removed

  var gate: Holder
  var stage: Stage
  // Whether the daemon refreshed the seed since it started.
  var refreshed: bool
  // Whether the seed directory records a step's launch.
  var recorded: bool
  // Whether the runtime runs a step's container, which mounts the worktree
  // and the caches.
  var container: bool
  var up: bool
  // Ghost: something touched the worktree or the caches while a container
  // could write to them.
  var touchedLive: bool

  action init = all {
    gate' = Free,
    stage' = Work,
    refreshed' = false,
    recorded' = false,
    container' = false,
    up' = true,
    touchedLive' = false,
  }

  // `refresh_seed`: the daemon's first refresh of the seed takes the gate
  // to remove what an earlier daemon left, before it plans a build.
  action firstRefresh = all {
    gate == Free, not(refreshed),
    gate' = Refresh,
    stage' = Recover,
    refreshed' = true,
    recorded' = recorded, container' = container, up' = up,
    touchedLive' = touchedLive,
  }

  // `build_seed`: a later refresh's build takes the gate, and removes what
  // a record names before its checkout.
  action startBuild = all {
    gate == Free, refreshed,
    gate' = Build,
    stage' = Recover,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // `remove_seed` and `move_repository`: a removal or a move stops builds,
  // waiting for the one that runs, then removes what a record names.
  action startExclusive = all {
    gate == Free,
    gate' = Exclusive,
    stage' = Recover,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // `empty_caches`: an idle seed's pause, which a record refuses.
  action startEmptying = all {
    gate == Free, not(recorded),
    gate' = Emptying,
    stage' = Work,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // `remove_leftover`: the removal of what the record names, tried again
  // until the runtime answers that the container is gone, then the record's
  // deletion; without a record, nothing is left.
  action recoverRemove = all {
    stage == Recover, recorded, container, up,
    container' = false,
    gate' = gate, stage' = stage, refreshed' = refreshed,
    recorded' = recorded, up' = up, touchedLive' = touchedLive,
  }

  action recoverForget = all {
    stage == Recover, recorded, not(container), up,
    recorded' = false,
    gate' = gate, stage' = stage, refreshed' = refreshed,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

  action recovered = all {
    stage == Recover, not(recorded),
    stage' = Work,
    gate' = gate, refreshed' = refreshed, recorded' = recorded,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

  // The holder's work: a refresh's recovery ends; a build checks the
  // worktree out; a removal, a move or an emptying touches the worktree or
  // the caches and ends.
  action work = all {
    stage == Work, gate != Free,
    gate' = if (gate == Build) Build else Free,
    stage' = if (gate == Build) Steps else Work,
    touchedLive' = (touchedLive or (gate != Refresh and container)),
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up,
  }

  // `record_launch`: a step records the runtime's API before it starts its
  // container.
  action recordLaunch = all {
    gate == Build, stage == Steps,
    recorded' = true,
    stage' = Marked,
    gate' = gate, refreshed' = refreshed, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // The runtime's CLI starts the step's container, or fails before it does.
  action launch = all {
    gate == Build, stage == Marked, up,
    container' = true,
    stage' = Launched,
    gate' = gate, refreshed' = refreshed, recorded' = recorded, up' = up,
    touchedLive' = touchedLive,
  }

  action launchFails = all {
    gate == Build, stage == Marked,
    stage' = Launched,
    gate' = gate, refreshed' = refreshed, recorded' = recorded,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

  // `wait` and `remove`: once the step ends, its container is removed, the
  // removal tried again until the runtime answers, and then its record.
  action removeStep = all {
    gate == Build, stage == Launched, up,
    container' = false,
    stage' = Removed,
    gate' = gate, refreshed' = refreshed, recorded' = recorded, up' = up,
    touchedLive' = touchedLive,
  }

  action forgetStep = all {
    gate == Build, stage == Removed,
    recorded' = false,
    stage' = Steps,
    gate' = gate, refreshed' = refreshed, container' = container, up' = up,
    touchedLive' = touchedLive,
  }

  // The build ends between its steps and gives the gate up.
  action endBuild = all {
    gate == Build, stage == Steps,
    gate' = Free,
    stage' = Work,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // The daemon ends at any point and another starts: the gate, its holder's
  // stage and the refreshes go; the record and the container stay.
  action restart = all {
    gate' = Free,
    stage' = Work,
    refreshed' = false,
    recorded' = recorded, container' = container, up' = up,
    touchedLive' = touchedLive,
  }

  // The user deletes the record of a container whose runtime has gone for
  // good, as the alert of a removal that keeps failing offers, once no
  // container of that name runs and none is about to start.
  action giveUp = all {
    recorded, not(container), stage != Marked,
    recorded' = false,
    gate' = gate, stage' = stage, refreshed' = refreshed,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

  // `remove_until_gone`: a step's removal ends once its record is gone.
  action stepGivenUp = all {
    gate == Build, stage == Launched, not(recorded),
    stage' = Steps,
    gate' = gate, refreshed' = refreshed, recorded' = recorded,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

  // The runtime's API stops or starts answering, as Podman's service does
  // while it is down.
  action toggle = all {
    up' = not(up),
    gate' = gate, stage' = stage, refreshed' = refreshed,
    recorded' = recorded, container' = container, touchedLive' = touchedLive,
  }

  action step = any {
    firstRefresh,
    startBuild,
    startExclusive,
    startEmptying,
    recoverRemove,
    recoverForget,
    recovered,
    work,
    recordLaunch,
    launch,
    launchFails,
    removeStep,
    forgetStep,
    endBuild,
    giveUp,
    stepGivenUp,
    restart,
    toggle,
  }

  // A step's container never runs without a record that names it.
  val containerRecorded = container implies recorded

  // Nothing touches the worktree or the caches while a container could
  // write to them.
  val noTouchUnderContainer = not(touchedLive)

  val invariants = and {
    containerRecorded,
    noTouchUnderContainer,
  }

  run aBuildRemovesEachStepsContainerBeforeItEndsTest =
    init
      .then(firstRefresh)
      .then(recovered)
      .then(work)
      .then(startBuild)
      .then(recovered)
      .then(work)
      .then(recordLaunch)
      .then(launch)
      .then(removeStep)
      .then(forgetStep)
      .then(endBuild)
      .expect(gate == Free and not(container) and not(recorded) and invariants)

  run aContainerAnEndedDaemonLeftIsRemovedOnceTheApiAnswersTest =
    init
      .then(firstRefresh)
      .then(recovered)
      .then(work)
      .then(startBuild)
      .then(recovered)
      .then(work)
      .then(recordLaunch)
      .then(launch)
      .then(restart)
      .then(toggle)
      .expect(container and recorded and invariants)
      .then(firstRefresh)
      .expect(gate == Refresh and stage == Recover)
      .then(toggle)
      .then(recoverRemove)
      .then(recoverForget)
      .then(recovered)
      .then(work)
      .expect(gate == Free and not(container) and not(recorded) and invariants)

  run anEmptyingFindsNoIdleSeedWhileARecordNamesAContainerTest =
    init
      .then(firstRefresh)
      .then(recovered)
      .then(work)
      .then(startBuild)
      .then(recovered)
      .then(work)
      .then(recordLaunch)
      .then(launch)
      .then(restart)
      .then(startEmptying)
      .fail()

  run aDeletedRecordEndsARemovalWhoseRuntimeIsGoneTest =
    init
      .then(firstRefresh)
      .then(recovered)
      .then(work)
      .then(startBuild)
      .then(recovered)
      .then(work)
      .then(recordLaunch)
      .then(launchFails)
      .then(toggle)
      .then(giveUp)
      .then(stepGivenUp)
      .then(endBuild)
      .expect(gate == Free and not(recorded) and invariants)

  run aMoveRemovesWhatARecordNamesBeforeItTouchesTheWorktreeTest =
    init
      .then(firstRefresh)
      .then(recovered)
      .then(work)
      .then(startBuild)
      .then(recovered)
      .then(work)
      .then(recordLaunch)
      .then(launch)
      .then(restart)
      .then(startExclusive)
      .then(recoverRemove)
      .then(recoverForget)
      .then(recovered)
      .then(work)
      .expect(not(container) and not(recorded) and invariants)
}
