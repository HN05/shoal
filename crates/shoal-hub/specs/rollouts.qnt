// The stage of a hub's rollout of a release, as docs/design/hub.md
// (Rollouts) describes it: the hub's requests, its own stage, its notices,
// the machines' reports and the stage's end. Each action of the hub stands
// for a decision of `crates/shoal-hub/src/rollouts/decide.rs`, which
// `rollouts.rs` applies; the machines' actions model
// `member/stage.rs`, which reports what its stage found. The hub delivers
// a notice or a cancellation as it decides it; the switch that ends the
// stage, and the restarts after it, are #5033's.
module rollouts {
  // Where a machine stands with the rollout's release.
  type Stage = Staging | Staged | Upgrade | Failed | WontFollow | CantRead

  // How the stage ended, naming the machine that cancelled it.
  type End = Running | Switched | Cancelled(str)

  // How a machine takes releases: downloaded, through Homebrew, or not at
  // all, as with `auto_update` off.
  type Way = Downloads | Homebrew | Manual

  pure val HUB = "hub"
  pure val MACHINES = Set("laptop", "desk", "server")
  // The release every machine runs, and the ones a request may name.
  pure val RUNNING = 1
  pure val RELEASES = Set(1, 2, 3)
  // The version of the state each release writes.
  pure def schemaOf(release: int): int = release * 10
  // The version of the state each machine keeps: the desk's newer state
  // keeps release 2 from it.
  pure val STATE = Map("hub" -> 10, "laptop" -> 10, "desk" -> 30, "server" -> 10)
  pure val WAY = Map("laptop" -> Homebrew, "desk" -> Downloads, "server" -> Manual)

  // Whether the hub records a rollout, and the rollout it records.
  var recorded: bool
  var target: int
  // Whether the hub's own stage read the target's state version.
  var schemaKnown: bool
  // Each machine the stage counts, the hub's own among them.
  var stages: str -> Stage
  var end: End
  // Whether the stage ran out of its 30 minutes.
  var late: bool
  var connected: Set[str]
  // The release of the notice each machine holds; 0 for none.
  var notices: str -> int
  // The release Homebrew installed on each machine; 0 for none.
  var upgraded: str -> int

  action init = all {
    recorded' = false,
    target' = 0,
    schemaKnown' = false,
    stages' = Map(),
    end' = Running,
    late' = false,
    connected' = Set(),
    notices' = MACHINES.mapBy(_ => 0),
    upgraded' = MACHINES.mapBy(_ => 0),
  }

  // A stage that has not ended.
  val stageRuns = recorded and end == Running

  // Whether `stage` is all the stage waits for of a machine.
  pure def reported(stage: Stage): bool = stage != Staging and stage != Upgrade

  // The machines the hub notified.
  val notified = stages.keys().exclude(Set(HUB))

  // `decide::ends`: once the hub staged, every connected machine reported
  // or the stage ran out of time.
  def endsWith(s: str -> Stage, isLate: bool): bool =
    s.get(HUB) == Staged
      and (isLate or connected.forall(m => s.keys().contains(m) and reported(s.get(m))))

  // Each machine the hub notified of the stage lets go of its notice.
  def unnoticed(s: str -> Stage): str -> int =
    notices.keys().mapBy(n => if (s.keys().contains(n) and notices.get(n) == target) 0
      else notices.get(n))

  // End the stage without a switch, since `m` cannot take its release.
  action cancel(s: str -> Stage, m: str): bool = all {
    stages' = s,
    end' = Cancelled(m),
    notices' = unnoticed(s),
  }

  // Whether the machines the rollout notified still hold its notice.
  val heldNotices = recorded and match end {
    | Cancelled(_) => false
    | _ => true
  }

  // `decide::request`: a request for another release than a stage under
  // way, or a switch under way, records a rollout that stages it on the
  // hub first, and the machines the rollout it replaces notified let its
  // notice go. One for the running release ends a stage under way.
  action request = {
    nondet release = RELEASES.oneOf()
    val joins = recorded and target == release and (end == Running or end == Switched)
    all {
      if (joins) all {
        recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
        stages' = stages, end' = end, late' = late, notices' = notices,
      } else if (release == RUNNING) all {
        recorded' = if (stageRuns) false else recorded,
        target' = if (stageRuns) 0 else target,
        schemaKnown' = if (stageRuns) false else schemaKnown,
        stages' = if (stageRuns) Map() else stages,
        end' = if (stageRuns) Running else end,
        late' = if (stageRuns) false else late,
        notices' = if (stageRuns) unnoticed(stages) else notices,
      } else all {
        recorded' = true,
        target' = release,
        schemaKnown' = false,
        stages' = Map(HUB -> Staging),
        end' = Running,
        late' = false,
        notices' = if (heldNotices) unnoticed(stages) else notices,
      },
      connected' = connected, upgraded' = upgraded,
    }
  }

  // `decide::own_staged`: the hub staged its target, which tells it the
  // target's state version, and notifies each connected machine; a target
  // too old for the hub's own state cancels it.
  action ownStaged = all {
    stageRuns,
    stages.get(HUB) == Staging,
    if (schemaOf(target) < STATE.get(HUB)) all {
      schemaKnown' = schemaKnown,
      cancel(stages.set(HUB, CantRead), HUB),
    } else {
      val s = connected.fold(stages.set(HUB, Staged), (acc, m) => acc.put(m, Staging))
      all {
        schemaKnown' = true,
        stages' = s,
        end' = if (endsWith(s, late)) Switched else Running,
        notices' = notices.keys().mapBy(m => if (connected.contains(m)) target else notices.get(m)),
      }
    },
    recorded' = recorded, target' = target, late' = late,
    connected' = connected, upgraded' = upgraded,
  }

  // `decide::connected`: a machine whose link opens during a stage the hub
  // staged hears of it.
  action connect = {
    nondet m = MACHINES.exclude(connected).oneOf()
    val notify = stageRuns and schemaKnown
    all {
      connected' = connected.union(Set(m)),
      stages' = if (notify) stages.put(m, Staging) else stages,
      notices' = if (notify) notices.set(m, target) else notices,
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      end' = end, late' = late, upgraded' = upgraded,
    }
  }

  // A machine's link ends, and with it the notice it held.
  action disconnect = {
    nondet m = connected.oneOf()
    all {
      connected' = connected.exclude(Set(m)),
      notices' = notices.set(m, 0),
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      stages' = stages, end' = end, late' = late, upgraded' = upgraded,
    }
  }

  // What machine `m`, whose download `fails` or not, finds of the
  // release `release`.
  pure def staged(m: str, release: int, installed: int, fails: bool): Stage =
    if (schemaOf(release) < STATE.get(m)) CantRead
    else if (WAY.get(m) == Manual) WontFollow
    else if (WAY.get(m) == Homebrew) (if (installed == release) Staged else Upgrade)
    else if (fails) Failed
    else Staged

  // `decide::reported`: a connected machine reports what staging its
  // notice's release found. A report of another release than the stage's,
  // or after it ended, is stale. One that cannot read the release's state
  // cancels it.
  action report = {
    nondet m = connected.filter(n => notices.get(n) != 0).oneOf()
    nondet fails = Bool.oneOf()
    val release = notices.get(m)
    val stage = staged(m, release, upgraded.get(m), fails)
    val counts = stageRuns and release == target and stages.keys().contains(m)
    val s = stages.set(m, stage)
    if (counts and stage == CantRead) all {
      cancel(s, m),
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      late' = late, connected' = connected, upgraded' = upgraded,
    } else all {
      stages' = if (counts) s else stages,
      end' = if (counts and endsWith(s, late)) Switched else end,
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      late' = late, connected' = connected, notices' = notices, upgraded' = upgraded,
    }
  }

  // The user runs `brew upgrade` on a machine Homebrew installed, which
  // installs the release its notice names.
  action brewUpgrade = {
    nondet m = MACHINES.filter(n => WAY.get(n) == Homebrew and notices.get(n) != 0).oneOf()
    all {
      upgraded' = upgraded.set(m, notices.get(m)),
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      stages' = stages, end' = end, late' = late, connected' = connected, notices' = notices,
    }
  }

  // `decide::tick` once the stage ran out of its time.
  action timeRunsOut = all {
    stageRuns,
    not(late),
    late' = true,
    end' = if (endsWith(stages, true)) Switched else end,
    recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
    stages' = stages, connected' = connected, notices' = notices, upgraded' = upgraded,
  }

  action step = any {
    request,
    ownStaged,
    connect,
    disconnect,
    report,
    brewUpgrade,
    timeRunsOut,
  }

  // The hub switches only to a release it staged.
  val switchesToStaged = end == Switched implies stages.get(HUB) == Staged

  // No machine the stage counts cannot read the release the hub switches
  // to.
  val switchesToReadable = end == Switched implies stages.keys().forall(m => stages.get(m) != CantRead)

  // A cancelled stage names a machine that cannot read its release.
  val cancelNamesTheMachine = match end {
    | Cancelled(m) => stages.keys().contains(m) and stages.get(m) == CantRead
    | _ => true
  }

  // A stage under way counts only machines the hub staged for.
  val countsOnceStaged = stageRuns and stages.keys().exists(m => m != HUB)
    implies stages.get(HUB) == Staged

  // Every notice a machine holds names the rollout's target.
  val noticesNameTheTarget = MACHINES.forall(m => notices.get(m) == 0 or notices.get(m) == target)

  val invariants = switchesToStaged and switchesToReadable and cancelNamesTheMachine
    and countsOnceStaged and noticesNameTheTarget

  // The rollout of `release` that the hub, with `machines` connected, has
  // yet to stage.
  action requested(release: int, machines: Set[str]): bool = all {
    recorded' = true, target' = release, schemaKnown' = false, stages' = Map(HUB -> Staging),
    end' = Running, late' = false, connected' = machines,
    notices' = MACHINES.mapBy(_ => 0), upgraded' = MACHINES.mapBy(_ => 0),
  }

  // The desk keeps state that release 2 cannot read, so a rollout of it
  // ends before the switch, naming the desk.
  run aMachineTooNewForTheReleaseCancelsItTest =
    requested(2, Set("desk"))
      .then(ownStaged)
      .then(report)
      .expect(end == Cancelled("desk") and notices.get("desk") == 0 and invariants)

  // A Homebrew machine holds the stage until the user upgraded it.
  run aHomebrewMachineCountsAsStagedOnceUpgradedTest =
    requested(3, Set("laptop"))
      .then(ownStaged)
      .then(report)
      .expect(stages.get("laptop") == Upgrade and end == Running)
      .then(brewUpgrade)
      .then(report)
      .expect(stages.get("laptop") == Staged and end == Switched and invariants)

  // A machine that does not follow reports so, and the stage ends without
  // waiting for its time.
  run aMachineThatWontFollowEndsTheStageTest =
    requested(3, Set("server"))
      .then(ownStaged)
      .then(report)
      .expect(stages.get("server") == WontFollow and end == Switched and invariants)
}
