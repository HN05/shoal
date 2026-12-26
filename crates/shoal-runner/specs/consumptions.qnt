// The actions model `triggers/pull_requests.rs`,
// `triggers/pull_requests/forge.rs`, `triggers/launching.rs`,
// `triggers/stamped.rs` and `triggers/state/consumptions.rs` in
// `crates/shoal-runner/src`.
module consumptions {
  type Phase = Idle | Firing | Launching | Sending | Kept | GivenBack | Removing

  type Removal = Removed | Refused | Unknown

  // The listing a reader read without the firing claim, with the stamp of
  // the trigger's firings and taken request before it read.
  type Look = { listed: bool, listable: bool, fires: int, taken: bool }

  // The trigger pass and `trigger run` read the forge on their own.
  pure val READERS = Set("pass", "run")

  var labelled: bool
  var open: bool
  var taken: bool
  var launching: bool
  var recorded: bool
  var phase: Phase
  var recovering: bool
  var sent: bool
  var additions: int
  var launches: int
  var forgiven: int
  var unknown: int
  var fires: int
  var looks: str -> Look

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
    fires' = 0,
    looks' = Map(),
  }

  action add = all {
    not(labelled),
    labelled' = true,
    additions' = additions + 1,
    forgiven' = (if (taken) forgiven + 1 else forgiven),
    open' = open, taken' = taken, launching' = launching,
    recorded' = recorded, phase' = phase, recovering' = recovering,
    sent' = sent, launches' = launches, unknown' = unknown,
    fires' = fires, looks' = looks,
  }

  action toggle = all {
    open' = not(open),
    labelled' = labelled, taken' = taken, launching' = launching,
    recorded' = recorded, phase' = phase, recovering' = recovering,
    sent' = sent, additions' = additions, launches' = launches,
    forgiven' = forgiven, unknown' = unknown, fires' = fires, looks' = looks,
  }

  // Models `recover_launch`.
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
    forgiven' = forgiven, unknown' = unknown, fires' = fires, looks' = looks,
  }

  // Models `read_pulls`, `listed_pulls` and `stamped`, without the firing
  // claim, whatever the phase.
  action look(reader: str, listable: bool): bool = all {
    looks' = looks.put(reader, {
      listed: open and labelled,
      listable: listable,
      fires: fires,
      taken: taken,
    }),
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recorded' = recorded, phase' = phase,
    recovering' = recovering, sent' = sent, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
    fires' = fires,
  }

  // Models `fresh`, `fire_active_pulls`, `taken_requests` and `label_gone`,
  // which decide under the firing claim on the listing the reader read,
  // unless the trigger fired or its taken request changed since.
  action list(reader: str, readable: bool): bool = all {
    phase == Idle,
    not(launching),
    looks.keys().contains(reader),
    val seen = looks.get(reader)
    val fresh = seen.fires == fires and seen.taken == taken
    val decides = fresh and seen.listable
    all {
      taken' = (taken and (not(decides) or seen.listed or labelled or not(readable))),
      phase' = (if (not(decides) or not(seen.listed)) Idle
        else if (taken) Removing
        else Firing),
    },
    looks' = looks.keys().exclude(Set(reader)).mapBy(other => looks.get(other)),
    labelled' = labelled, open' = open, launching' = launching,
    recorded' = recorded, recovering' = recovering, sent' = sent,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown, fires' = fires,
  }

  // Models `record_firing`, `take`.
  action fire = all {
    phase == Firing,
    taken' = true,
    launching' = true,
    phase' = Launching,
    fires' = fires + 1,
    labelled' = labelled, open' = open, recorded' = recorded,
    recovering' = recovering, sent' = sent, additions' = additions,
    launches' = launches, forgiven' = forgiven, unknown' = unknown,
    looks' = looks,
  }

  // Models `launch_trigger`.
  action begin(ok: bool): bool = all {
    phase == Launching,
    recorded' = ok,
    phase' = (if (ok) Sending else GivenBack),
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recovering' = recovering, sent' = sent,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown, fires' = fires, looks' = looks,
  }

  // Models `send_launch`.
  action send(took: bool): bool = all {
    phase == Sending,
    sent' = took,
    launches' = (if (took) launches + 1 else launches),
    phase' = (if (took) Kept else GivenBack),
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recorded' = recorded, recovering' = recovering,
    additions' = additions, forgiven' = forgiven, unknown' = unknown,
    fires' = fires, looks' = looks,
  }

  // Models `settle_launch`, `settle_run`.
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
    fires' = fires, looks' = looks,
  }

  // Models `consume`, `remove_label`.
  action remove(removal: Removal): bool = all {
    phase == Removing,
    labelled' = (labelled and removal == Refused),
    taken' = (taken and removal != Removed),
    unknown' = (if (removal == Unknown) unknown + 1 else unknown),
    phase' = Idle,
    open' = open, launching' = launching, recorded' = recorded,
    recovering' = recovering, sent' = sent, additions' = additions,
    launches' = launches, forgiven' = forgiven, fires' = fires,
    looks' = looks,
  }

  // A restart loses the reads in memory.
  action crash = all {
    phase != Idle,
    phase' = Idle,
    recovering' = false,
    looks' = Map(),
    labelled' = labelled, open' = open, taken' = taken,
    launching' = launching, recorded' = recorded, sent' = sent,
    additions' = additions, launches' = launches, forgiven' = forgiven,
    unknown' = unknown, fires' = fires,
  }

  action step = any {
    add,
    toggle,
    nondet took = Set(true, false).oneOf()
    recover(took),
    nondet reader = READERS.oneOf()
    nondet listable = Set(true, false).oneOf()
    look(reader, listable),
    nondet reader = READERS.oneOf()
    nondet readable = Set(true, false).oneOf()
    list(reader, readable),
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

  val pending = (labelled and not(taken)) or (launching and not(sent))

  val oneLaunchPerAddition = launches <= additions

  val everyAdditionAccounted =
    additions == launches + forgiven + (if (pending) 1 else 0)

  val onlyUnknownRemovalsForgive = forgiven <= unknown

  val invariants = and {
    oneLaunchPerAddition,
    everyAdditionAccounted,
    onlyUnknownRemovalsForgive,
  }

  run aLabelLeftAfterItsLaunchGoesWithoutAnotherTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(crash)
      .then(recover(true))
      .expect(phase == Kept and launches == 1)
      .then(settle)
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Removing)
      .then(remove(Removed))
      .expect(launches == 1 and not(labelled) and not(taken) and invariants)

  run aCrashBeforeTheLaunchRecordedGivesTheRequestBackTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(crash)
      .then(recover(true))
      .expect(phase == GivenBack)
      .then(settle)
      .expect(labelled and not(taken) and not(launching))
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Firing and invariants)

  run aCrashBeforeTheRecordedLaunchWentOutSendsItOnceTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(crash)
      .then(recover(true))
      .then(crash)
      .then(recover(true))
      .expect(launches == 1)
      .then(settle)
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Removing and invariants)

  run aRunThatLaunchesHoldsThePassTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(crash)
      .then(look("pass", true))
      .then(list("pass", true).fail())

  run aPrThatCannotBeReadStaysTakenTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Refused))
      .then(look("pass", false))
      .then(list("pass", true))
      .expect(taken and phase == Idle)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(remove(Removed))
      .expect(launches == 1 and not(labelled))

  run aPrClosedForAWhileStaysTakenTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Refused))
      .then(toggle)
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(taken)
      .then(toggle)
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Removing)

  run anAdditionAfterTheLabelWentLaunchesAgainTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Removed))
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Firing)
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .expect(launches == 2 and invariants)

  run aFailedLaunchGivesTheRequestBackTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(false))
      .then(settle)
      .expect(labelled and not(taken))
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Firing)

  run anAdditionDuringAnUnknownRemovalCountsAsTheOldOneTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Unknown))
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Removing and forgiven == 1 and invariants)

  run aLookBeforeAnotherReaderFiredFiresNothingTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(look("run", true))
      .then(list("run", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(settle)
      .then(remove(Removed))
      .then(list("pass", true))
      .expect(phase == Idle and launches == 1 and invariants)

  run aLookBeforeAnotherReaderRemovedATakenLabelFiresNothingTest =
    init
      .then(add)
      .then(look("pass", true))
      .then(list("pass", true))
      .then(fire)
      .then(begin(true))
      .then(send(true))
      .then(crash)
      .then(recover(true))
      .then(settle)
      .expect(labelled and taken and phase == Idle)
      .then(look("run", true))
      .then(look("pass", true))
      .then(list("pass", true))
      .expect(phase == Removing)
      .then(remove(Removed))
      .then(list("run", true))
      .expect(phase == Idle and launches == 1 and invariants)
}
