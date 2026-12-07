// The label requests a `pull_request` trigger with `consume = true` takes,
// as docs/design/runner.md (A PR can ask for a review) describes them: a
// person adds the label, a pass lists it, the firing takes the request
// before it launches, its run keeps or gives it back, and the label goes.
// Each action names the code it models: `fire_active_pulls`,
// `taken_requests`, `fire_pull` and `consume` in
// `crates/shoal-runner/src/triggers/pull_requests.rs`, `listed_pulls`,
// `label_gone` and `remove_label` in `pull_requests/forge.rs`,
// `fire_trigger` and `record_trigger_run` in `triggers/firing.rs`, and
// `take`, `settle_run` and `forget` in `triggers/state/consumptions.rs`.
//
// One PR. The store keeps what a crash leaves; a pass's step is lost. A
// removal's answer may be lost too, and the person may close and reopen
// the PR, so the simulator tries those between every two steps.
module consumptions {
  // Where a pass stands for the PR.
  type Phase = Idle | Firing | Launching | Kept | GivenBack | Removing

  // What a removal of the label did, as Shoal learns it.
  type Removal = Removed | Refused | Unknown

  // Whether the PR carries the label on the forge, and whether it is open.
  var labelled: bool
  var open: bool
  // Whether the store keeps the PR's request as taken.
  var taken: bool
  var phase: Phase
  // Ghosts: the label's additions; the launches; the additions counted as
  // an earlier one; the removals whose result Shoal did not learn although
  // the label went; and the requests a crash in the middle of a launch
  // lost.
  var additions: int
  var launches: int
  var forgiven: int
  var unknown: int
  var dropped: int

  action init = all {
    labelled' = false,
    open' = true,
    taken' = false,
    phase' = Idle,
    additions' = 0,
    launches' = 0,
    forgiven' = 0,
    unknown' = 0,
    dropped' = 0,
  }

  // A person adds the label. While the store still keeps the PR taken, the
  // next pass counts this addition as the earlier one.
  action add = all {
    not(labelled),
    labelled' = true,
    additions' = additions + 1,
    forgiven' = (if (taken) forgiven + 1 else forgiven),
    open' = open, taken' = taken, phase' = phase, launches' = launches,
    unknown' = unknown, dropped' = dropped,
  }

  // A person closes or reopens the PR.
  action toggle = all {
    open' = not(open),
    labelled' = labelled, taken' = taken, phase' = phase,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown, dropped' = dropped,
  }

  // `fire_active_pulls`: a pass lists the open PRs with the label. A
  // listed PR that cannot be read is not matched, so the pass leaves it;
  // else a taken one only loses its label, and another fires. A taken PR
  // the listing leaves out is read (`label_gone`), and forgotten once the
  // read shows the label gone.
  action list(readable: bool): bool = all {
    phase == Idle,
    val listed = open and labelled
    all {
      taken' = (taken and (listed or labelled or not(readable))),
      phase' = (if (not(listed) or not(readable)) Idle
        else if (taken) Removing
        else Firing),
    },
    labelled' = labelled, open' = open, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
    dropped' = dropped,
  }

  // `fire_trigger` and `take`: the transaction that records the firing
  // takes the request, before the launch.
  action fire = all {
    phase == Firing,
    taken' = true,
    phase' = Launching,
    labelled' = labelled, open' = open, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
    dropped' = dropped,
  }

  // `dispatch`: the launch starts a reviewer, or fails. An error before it,
  // such as a read of the spaces that fails, ends in a failed run too.
  action launch(took: bool): bool = all {
    phase == Launching,
    launches' = (if (took) launches + 1 else launches),
    phase' = (if (took) Kept else GivenBack),
    labelled' = labelled, open' = open, taken' = taken,
    additions' = additions, forgiven' = forgiven, unknown' = unknown,
    dropped' = dropped,
  }

  // `record_trigger_run` and `settle_run`: the transaction that records
  // the run gives back the request of one that failed.
  action record = all {
    phase == Kept or phase == GivenBack,
    taken' = (taken and phase == Kept),
    phase' = (if (phase == Kept) Removing else Idle),
    labelled' = labelled, open' = open, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
    dropped' = dropped,
  }

  // `consume` and `remove_label`: the forge removes the label, and Shoal
  // forgets the PR when it learns so, a `Sent` failure included. A request
  // with no answer may have removed it all the same.
  action remove(removal: Removal): bool = all {
    phase == Removing,
    labelled' = (labelled and removal == Refused),
    taken' = (taken and removal != Removed),
    unknown' = (if (removal == Unknown) unknown + 1 else unknown),
    phase' = Idle,
    open' = open, additions' = additions, launches' = launches,
    forgiven' = forgiven, dropped' = dropped,
  }

  // The daemon restarts: the pass's step is lost, the store's rows stay. A
  // request taken but not yet launched, or launched and failed but not yet
  // given back, is lost with it.
  action crash = all {
    phase != Idle,
    phase' = Idle,
    dropped' = (if (phase == Launching or phase == GivenBack) dropped + 1 else dropped),
    labelled' = labelled, open' = open, taken' = taken,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown,
  }

  action step = any {
    add,
    toggle,
    nondet readable = Set(true, false).oneOf()
    list(readable),
    fire,
    nondet took = Set(true, false).oneOf()
    launch(took),
    record,
    nondet removal = Set(Removed, Refused, Unknown).oneOf()
    remove(removal),
    crash,
  }

  // The addition the next pass fires for, or one a firing handles now.
  val pending =
    (labelled and not(taken)) or phase == Launching or phase == GivenBack

  // No addition launches twice.
  val oneLaunchPerAddition = launches <= additions

  // Every addition launched, waits to, was counted as an earlier one, or
  // was lost to a crash in the middle of its launch.
  val everyAdditionAccounted =
    additions == launches + forgiven + dropped + (if (pending) 1 else 0)

  // Only a removal whose result Shoal did not learn counts an addition as
  // an earlier one.
  val onlyUnknownRemovalsForgive = forgiven <= unknown

  val invariants = and {
    oneLaunchPerAddition,
    everyAdditionAccounted,
    onlyUnknownRemovalsForgive,
  }

  run aLabelLeftAfterItsLaunchGoesWithoutAnotherTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(launch(true))
      .then(crash)
      .then(list(true))
      .expect(phase == Removing)
      .then(remove(Removed))
      .expect(launches == 1 and not(labelled) and not(taken))

  run aCrashBeforeTheLaunchLosesTheRequestOnceTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(crash)
      .then(list(true))
      .expect(phase == Removing)
      .then(remove(Removed))
      .expect(launches == 0 and dropped == 1 and invariants)

  run aPrThatCannotBeReadStaysTakenTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(launch(true))
      .then(record)
      .then(remove(Refused))
      .then(list(false))
      .expect(taken and phase == Idle)
      .then(list(true))
      .then(remove(Removed))
      .expect(launches == 1 and not(labelled))

  run aPrClosedForAWhileStaysTakenTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(launch(true))
      .then(record)
      .then(remove(Refused))
      .then(toggle)
      .then(list(true))
      .expect(taken)
      .then(toggle)
      .then(list(true))
      .expect(phase == Removing)

  run anAdditionAfterTheLabelWentLaunchesAgainTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(launch(true))
      .then(record)
      .then(remove(Removed))
      .then(add)
      .then(list(true))
      .expect(phase == Firing)
      .then(fire)
      .then(launch(true))
      .expect(launches == 2 and invariants)

  run aFailedLaunchGivesTheRequestBackTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(launch(false))
      .then(record)
      .expect(labelled and not(taken))
      .then(list(true))
      .expect(phase == Firing)

  run anAdditionDuringAnUnknownRemovalCountsAsTheOldOneTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(launch(true))
      .then(record)
      .then(remove(Unknown))
      .then(add)
      .then(list(true))
      .expect(phase == Removing and forgiven == 1 and invariants)
}
