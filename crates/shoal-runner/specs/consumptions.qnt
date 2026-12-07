// The label requests a `pull_request` trigger with `consume = true` takes,
// as docs/design/runner.md (A PR can ask for a review) describes them: a
// person adds the label, a pass lists it, the run that takes the request
// keeps the PR as taken, and the label goes. Each action names the code it
// models: `fire_active_pulls`, `fire_pull` and `consume` in
// `crates/shoal-runner/src/triggers/pull_requests.rs`, `listed_pulls` and
// `remove_label` in `pull_requests/forge.rs`, and `settle` and `keep_taken`
// in `crates/shoal-runner/src/triggers/state/consumptions.rs`.
//
// One PR. The store keeps what a crash leaves; a pass's step is lost. A
// removal's answer may be lost too, so the simulator tries crashes and
// failures between every two steps.
module consumptions {
  // Where a pass stands for the PR.
  type Phase = Idle | Firing | Removing

  // What a removal of the label did, as Shoal learns it.
  type Removal = Removed | Refused | Unknown

  // Whether the PR carries the label on the forge.
  var labelled: bool
  // Whether the store keeps the PR as taken.
  var taken: bool
  var phase: Phase
  // Ghosts: the label's additions, the runs that took a request, the
  // additions taken for an earlier one, and the removals whose result Shoal
  // did not learn although the label went.
  var additions: int
  var runs: int
  var forgiven: int
  var unknown: int

  action init = all {
    labelled' = false,
    taken' = false,
    phase' = Idle,
    additions' = 0,
    runs' = 0,
    forgiven' = 0,
    unknown' = 0,
  }

  // A person adds the label. While the store still keeps the PR taken, the
  // next pass takes this addition for the earlier one.
  action add = all {
    not(labelled),
    labelled' = true,
    additions' = additions + 1,
    forgiven' = (if (taken) forgiven + 1 else forgiven),
    taken' = taken, phase' = phase, runs' = runs, unknown' = unknown,
  }

  // `listed_pulls` and `settle`: a pass lists the label. A PR the listing
  // no longer shows with it is forgotten. A labelled PR that cannot be read
  // is not matched, so the pass leaves it; else a taken one only loses its
  // label, and another fires.
  action list(readable: bool): bool = all {
    phase == Idle,
    taken' = (taken and labelled),
    phase' = (if (not(labelled) or not(readable)) Idle
      else if (taken) Removing
      else Firing),
    labelled' = labelled, additions' = additions, runs' = runs,
    forgiven' = forgiven, unknown' = unknown,
  }

  // `fire_pull` and `keep_taken`: the run that takes the request keeps the
  // PR in its own transaction. One that fails or is skipped keeps nothing.
  action fire(took: bool): bool = all {
    phase == Firing,
    runs' = (if (took) runs + 1 else runs),
    taken' = (taken or took),
    phase' = (if (took) Removing else Idle),
    labelled' = labelled, additions' = additions, forgiven' = forgiven,
    unknown' = unknown,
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
    additions' = additions, runs' = runs, forgiven' = forgiven,
  }

  // The daemon restarts: the pass's step is lost, the store's rows stay.
  action crash = all {
    phase != Idle,
    phase' = Idle,
    labelled' = labelled, taken' = taken, additions' = additions,
    runs' = runs, forgiven' = forgiven, unknown' = unknown,
  }

  action step = any {
    add,
    nondet readable = Set(true, false).oneOf()
    list(readable),
    nondet took = Set(true, false).oneOf()
    fire(took),
    nondet removal = Set(Removed, Refused, Unknown).oneOf()
    remove(removal),
    crash,
  }

  // No addition starts two reviewers.
  val oneRunPerAddition = runs <= additions

  // Every addition was taken by a run, taken for an earlier one, or waits
  // on the PR for the next pass to fire.
  val everyAdditionAccounted =
    additions == runs + forgiven + (if (labelled and not(taken)) 1 else 0)

  // Only a removal whose result Shoal did not learn lets an addition go
  // without a run of its own.
  val onlyUnknownRemovalsForgive = forgiven <= unknown

  val invariants = and {
    oneRunPerAddition,
    everyAdditionAccounted,
    onlyUnknownRemovalsForgive,
  }

  run aLabelLeftAfterItsRunGoesWithoutAnotherRunTest =
    init
      .then(add)
      .then(list(true))
      .then(fire(true))
      .then(crash)
      .then(list(true))
      .expect(phase == Removing)
      .then(remove(Removed))
      .expect(runs == 1 and not(labelled) and not(taken))

  run aPrThatCannotBeReadStaysTakenTest =
    init
      .then(add)
      .then(list(true))
      .then(fire(true))
      .then(remove(Refused))
      .then(list(false))
      .expect(taken and phase == Idle)
      .then(list(true))
      .then(remove(Removed))
      .expect(runs == 1 and not(labelled))

  run anAdditionAfterTheLabelWentStartsItsOwnRunTest =
    init
      .then(add)
      .then(list(true))
      .then(fire(true))
      .then(remove(Removed))
      .then(add)
      .then(list(true))
      .expect(phase == Firing)
      .then(fire(true))
      .expect(runs == 2 and invariants)

  run aFailedRunLeavesTheLabelForTheNextPassTest =
    init
      .then(add)
      .then(list(true))
      .then(fire(false))
      .expect(labelled and not(taken))
      .then(list(true))
      .expect(phase == Firing)

  run anAdditionDuringAnUnknownRemovalCountsAsTheOldOneTest =
    init
      .then(add)
      .then(list(true))
      .then(fire(true))
      .then(remove(Unknown))
      .then(add)
      .then(list(true))
      .expect(phase == Removing and forgiven == 1 and invariants)
}
