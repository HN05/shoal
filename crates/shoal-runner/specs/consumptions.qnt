// The label requests a `pull_request` trigger with `consume = true` takes,
// as docs/design/runner.md (A PR can ask for a review) describes them: a
// person adds the label, a pass lists it, the firing takes the request
// and records its run as launching, the run keeps or gives the request
// back, and the label goes. A restart finds the launch by its firing.
// Each action names the code it models: `fire_active_pulls`,
// `taken_requests`, `fire_pull` and `consume` in
// `crates/shoal-runner/src/triggers/pull_requests.rs`, `listed_pulls`,
// `label_gone` and `remove_label` in `pull_requests/forge.rs`,
// `record_firing`, `launch_trigger`, `send_launch`, `settle_launch` and
// `recover_launch` in `triggers/launching.rs`, and `take`, `settle_run`
// and `forget` in `triggers/state/consumptions.rs`.
//
// One PR. The store keeps what a crash leaves; a pass's step is lost. A
// removal's answer may be lost too, and the person may close and reopen
// the PR, so the simulator tries those between every two steps.
module consumptions {
  // Where a pass stands for the PR.
  type Phase = Idle | Firing | Launching | Sending | Kept | GivenBack | Removing

  // What a removal of the label did, as Shoal learns it.
  type Removal = Removed | Refused | Unknown

  // Whether the PR carries the label on the forge, and whether it is open.
  var labelled: bool
  var open: bool
  // Whether the store keeps the PR's request as taken, a run of it as
  // launching, and that run's launch with its firing.
  var taken: bool
  var launching: bool
  var recorded: bool
  var phase: Phase
  // Whether the pass settles a run a restart left, which it then lists.
  var recovering: bool
  // Ghosts: whether the launching run's launch went out, where Shoal finds
  // it by its firing; the label's additions; the launches; the additions
  // counted as an earlier one; and the removals whose result Shoal did not
  // learn although the label went.
  var sent: bool
  var additions: int
  var launches: int
  var forgiven: int
  var unknown: int

  action init = all {
    labelled' = false,
    open' = true,
    taken' = false,
    launching' = false,
    recorded' = false,
    phase' = Idle,
    recovering' = false,
    sent' = false,
    additions' = 0,
    launches' = 0,
    forgiven' = 0,
    unknown' = 0,
  }

  // A person adds the label. While the store still keeps the PR taken, the
  // next pass counts this addition as the earlier one.
  action add = all {
    not(labelled),
    labelled' = true,
    additions' = additions + 1,
    forgiven' = (if (taken) forgiven + 1 else forgiven),
    open' = open, taken' = taken, launching' = launching,
    recorded' = recorded, phase' = phase, recovering' = recovering,
    sent' = sent, launches' = launches, unknown' = unknown,
  }

  // A person closes or reopens the PR.
  action toggle = all {
    open' = not(open),
    labelled' = labelled, taken' = taken, launching' = launching,
    recorded' = recorded, phase' = phase, recovering' = recovering,
    sent' = sent, additions' = additions, launches' = launches,
    forgiven' = forgiven, unknown' = unknown,
  }

  // `recover_launch`: a pass first settles the run a restart left
  // launching. Without its launch recorded, nothing went out, and the run
  // gives the request back. A launch its firing finds keeps the request;
  // else the launch goes out now, with the same firing, or fails.
  action recover(took: bool): bool = all {
    phase == Idle,
    launching,
    val resent = recorded and not(sent) and took
    all {
      sent' = (sent or resent),
      launches' = (if (resent) launches + 1 else launches),
      phase' = (if (sent or resent) Kept else GivenBack),
    },
    recovering' = true,
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recorded' = recorded, additions' = additions,
    forgiven' = forgiven, unknown' = unknown,
  }

  // `fire_active_pulls`: once no run launches, a pass lists the open PRs
  // with the label. A listed PR that cannot be read is not matched, so the
  // pass leaves it; else a taken one only loses its label, and another
  // fires. A taken PR the listing leaves out is read (`label_gone`), and
  // forgotten once the read shows the label gone.
  action list(readable: bool): bool = all {
    phase == Idle,
    not(launching),
    val listed = open and labelled
    all {
      taken' = (taken and (listed or labelled or not(readable))),
      phase' = (if (not(listed) or not(readable)) Idle
        else if (taken) Removing
        else Firing),
    },
    labelled' = labelled, open' = open, launching' = launching,
    recorded' = recorded, recovering' = recovering, sent' = sent,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown,
  }

  // `record_firing` and `take`: the transaction that records the firing
  // takes the request and records its run as launching.
  action fire = all {
    phase == Firing,
    taken' = true,
    launching' = true,
    phase' = Launching,
    labelled' = labelled, open' = open, recorded' = recorded,
    recovering' = recovering, sent' = sent, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
  }

  // `launch_trigger`: the run records its launch, with a new firing,
  // before it goes out. An error before that, such as a read of the
  // spaces that fails, ends in a failed run.
  action begin(ok: bool): bool = all {
    phase == Launching,
    recorded' = ok,
    phase' = (if (ok) Sending else GivenBack),
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recovering' = recovering, sent' = sent,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown,
  }

  // `send_launch`: the launch starts a reviewer, or fails.
  action send(took: bool): bool = all {
    phase == Sending,
    sent' = took,
    launches' = (if (took) launches + 1 else launches),
    phase' = (if (took) Kept else GivenBack),
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recorded' = recorded, recovering' = recovering,
    additions' = additions, forgiven' = forgiven, unknown' = unknown,
  }

  // `settle_launch` and `settle_run`: the transaction that ends the run
  // gives back the request of one that failed. A pass that recovered the
  // run lists the PR next.
  action settle = all {
    phase == Kept or phase == GivenBack,
    taken' = (taken and phase == Kept),
    launching' = false,
    recorded' = false,
    sent' = false,
    phase' = (if (phase == Kept and not(recovering)) Removing else Idle),
    recovering' = false,
    labelled' = labelled, open' = open, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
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
    open' = open, launching' = launching, recorded' = recorded,
    recovering' = recovering, sent' = sent, additions' = additions,
    launches' = launches, forgiven' = forgiven,
  }

  // The daemon restarts: the pass's step is lost, the store's rows and the
  // launch that went out stay.
  action crash = all {
    phase != Idle,
    phase' = Idle,
    recovering' = false,
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recorded' = recorded, sent' = sent,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown,
  }

  action step = any {
    add,
    toggle,
    nondet took = Set(true, false).oneOf()
    recover(took),
    nondet readable = Set(true, false).oneOf()
    list(readable),
    fire,
    nondet ok = Set(true, false).oneOf()
    begin(ok),
    nondet took = Set(true, false).oneOf()
    send(took),
    settle,
    nondet removal = Set(Removed, Refused, Unknown).oneOf()
    remove(removal),
    crash,
  }

  // The addition the next pass fires for, or one whose run launches and
  // has not launched yet.
  val pending = (labelled and not(taken)) or (launching and not(sent))

  // No addition launches twice.
  val oneLaunchPerAddition = launches <= additions

  // Every addition launched, waits to, or was counted as an earlier one.
  val everyAdditionAccounted =
    additions == launches + forgiven + (if (pending) 1 else 0)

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
      .then(begin(true))
      .then(send(true))
      .then(crash)
      .then(recover(true))
      .expect(phase == Kept and launches == 1)
      .then(settle)
      .then(list(true))
      .expect(phase == Removing)
      .then(remove(Removed))
      .expect(launches == 1 and not(labelled) and not(taken) and invariants)

  run aCrashBeforeTheLaunchRecordedGivesTheRequestBackTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(crash)
      .then(recover(true))
      .expect(phase == GivenBack)
      .then(settle)
      .expect(labelled and not(taken) and not(launching))
      .then(list(true))
      .expect(phase == Firing and invariants)

  run aCrashBeforeTheRecordedLaunchWentOutSendsItOnceTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(begin(true))
      .then(crash)
      .then(recover(true))
      .then(crash)
      .then(recover(true))
      .expect(launches == 1)
      .then(settle)
      .then(list(true))
      .expect(phase == Removing and invariants)

  run aRunThatLaunchesHoldsThePassTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(crash)
      .then(list(true).fail())

  run aPrThatCannotBeReadStaysTakenTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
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
      .then(begin(true))
      .then(send(true))
      .then(settle)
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
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Removed))
      .then(add)
      .then(list(true))
      .expect(phase == Firing)
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .expect(launches == 2 and invariants)

  run aFailedLaunchGivesTheRequestBackTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(begin(true))
      .then(send(false))
      .then(settle)
      .expect(labelled and not(taken))
      .then(list(true))
      .expect(phase == Firing)

  run anAdditionDuringAnUnknownRemovalCountsAsTheOldOneTest =
    init
      .then(add)
      .then(list(true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Unknown))
      .then(add)
      .then(list(true))
      .expect(phase == Removing and forgiven == 1 and invariants)
}
