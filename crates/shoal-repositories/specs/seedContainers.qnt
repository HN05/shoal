// Models `seed/container.rs`.
module seedContainers {
  type Holder = Free | Refresh | Build | Exclusive | Emptying

  type Stage = Recover | Work | Steps | Marked | Launched | Removed

  var gate: Holder
  var stage: Stage
  var refreshed: bool
  var recorded: bool
  var container: bool
  var up: bool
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

  // Models `refresh_seed`.
  action firstRefresh = all {
    gate == Free, not(refreshed),
    gate' = Refresh,
    stage' = Recover,
    refreshed' = true,
    recorded' = recorded, container' = container, up' = up,
    touchedLive' = touchedLive,
  }

  // Models `build_seed`.
  action startBuild = all {
    gate == Free, refreshed,
    gate' = Build,
    stage' = Recover,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // Models `remove_seed` and `move_repository`.
  action startExclusive = all {
    gate == Free,
    gate' = Exclusive,
    stage' = Recover,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // Models `empty_caches`.
  action startEmptying = all {
    gate == Free, not(recorded),
    gate' = Emptying,
    stage' = Work,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  // Models `remove_leftover`.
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

  action work = all {
    stage == Work, gate != Free,
    gate' = if (gate == Build) Build else Free,
    stage' = if (gate == Build) Steps else Work,
    touchedLive' = (touchedLive or (gate != Refresh and container)),
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up,
  }

  // Models `record_launch`.
  action recordLaunch = all {
    gate == Build, stage == Steps,
    recorded' = true,
    stage' = Marked,
    gate' = gate, refreshed' = refreshed, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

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

  // Models `Steps::wait` and `StepContainer::remove`.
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

  action endBuild = all {
    gate == Build, stage == Steps,
    gate' = Free,
    stage' = Work,
    refreshed' = refreshed, recorded' = recorded, container' = container,
    up' = up, touchedLive' = touchedLive,
  }

  action restart = all {
    gate' = Free,
    stage' = Work,
    refreshed' = false,
    recorded' = recorded, container' = container, up' = up,
    touchedLive' = touchedLive,
  }

  action giveUp = all {
    recorded, not(container), stage != Marked,
    recorded' = false,
    gate' = gate, stage' = stage, refreshed' = refreshed,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

  // Models `remove_until_gone`.
  action stepGivenUp = all {
    gate == Build, stage == Launched, not(recorded),
    stage' = Steps,
    gate' = gate, refreshed' = refreshed, recorded' = recorded,
    container' = container, up' = up, touchedLive' = touchedLive,
  }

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

  val containerRecorded = container implies recorded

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
