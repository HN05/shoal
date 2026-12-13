// The hub's actions model the decisions of
// `crates/shoal-hub/src/rollouts/decide.rs`, which `rollouts.rs` applies,
// and the machines' actions model `member/stage.rs`, `member/switch.rs` and
// `member/follow.rs`. A planned restart's window that ends before the
// machine came back is `crates/shoal-daemon/specs/machines.qnt`'s.
module rollouts {
  type Stage = Staging | Staged | Upgrade | Failed | WontFollow | CantRead | Runs

  type End = Running | Switching | Switched | Cancelled(str)

  type Way = Downloads | Homebrew | Manual

  pure val HUB = "hub"
  pure val MACHINES = Set("laptop", "desk", "server")
  pure val RUNNING = 1
  pure val RELEASES = Set(1, 2, 3)
  pure def schemaOf(release: int): int = release * 10
  pure val STATE = Map("hub" -> 10, "laptop" -> 10, "desk" -> 30, "server" -> 10)
  pure val WAY = Map("laptop" -> Homebrew, "desk" -> Downloads, "server" -> Manual)

  var recorded: bool
  var target: int
  var schemaKnown: bool
  var stages: str -> Stage
  var end: End
  var late: bool
  var connected: Set[str]
  var notices: str -> int
  var upgraded: str -> int
  var runs: str -> int
  var kept: str -> int
  var switching: str -> int
  var away: Set[str]
  var dark: Set[str]
  var switchLate: bool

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
    runs' = MACHINES.union(Set(HUB)).mapBy(_ => RUNNING),
    kept' = MACHINES.mapBy(_ => 0),
    switching' = MACHINES.mapBy(_ => 0),
    away' = Set(),
    dark' = Set(),
    switchLate' = false,
  }

  action switchStays: bool = all {
    runs' = runs, kept' = kept, switching' = switching, away' = away, dark' = dark,
    switchLate' = switchLate,
  }

  val stageRuns = recorded and end == Running

  pure def reported(stage: Stage): bool = stage != Staging and stage != Upgrade

  val notified = stages.keys().exclude(Set(HUB))

  // Models `decide::ends`.
  def endsWith(s: str -> Stage, isLate: bool): bool =
    s.get(HUB) == Staged
      and (isLate or connected.forall(m => s.keys().contains(m) and reported(s.get(m))))

  def unnoticed(s: str -> Stage): str -> int =
    notices.keys().mapBy(n => if (s.keys().contains(n) and notices.get(n) == target) 0
      else notices.get(n))

  action cancel(s: str -> Stage, m: str): bool = all {
    stages' = s,
    end' = Cancelled(m),
    notices' = unnoticed(s),
  }

  val heldNotices = recorded and match end {
    | Running => true
    | Switching => true
    | _ => false
  }

  def followers(s: str -> Stage): Set[str] =
    s.keys().filter(m => m != HUB and s.get(m) != WontFollow)

  def allRun(s: str -> Stage): bool = followers(s).forall(m => s.get(m) == Runs)

  action forget: bool = all {
    recorded' = false, target' = 0, schemaKnown' = false, stages' = Map(), end' = Running,
    late' = false,
  }

  // Models `decide::request`.
  action request = {
    nondet release = RELEASES.oneOf()
    val joins = recorded and target == release and (end == Running or end == Switching)
    all {
      if (joins) all {
        recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
        stages' = stages, end' = end, late' = late, notices' = notices,
      } else if (release == runs.get(HUB)) all {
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
      connected' = connected, upgraded' = upgraded, switchStays,
    }
  }

  // Models `decide::own_staged`.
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
        end' = if (endsWith(s, late)) Switching else Running,
        notices' = notices.keys().mapBy(m => if (connected.contains(m)) target else notices.get(m)),
      }
    },
    recorded' = recorded, target' = target, late' = late,
    connected' = connected, upgraded' = upgraded, switchStays,
  }

  // Models `decide::connected`.
  action connect = {
    nondet m = MACHINES.exclude(connected)
      .filter(n => runs.get(n) == runs.get(HUB) and switching.get(n) == 0).oneOf()
    val notify = stageRuns and schemaKnown
    val counts = recorded and target == runs.get(HUB) and (end == Switching or end == Switched)
      and stages.keys().contains(m)
    val s = stages.set(m, Runs)
    all {
      connected' = connected.union(Set(m)),
      away' = away.exclude(Set(m)),
      dark' = dark.exclude(Set(m)),
      if (counts and end == Switched and allRun(s)) forget
      else all {
        stages' = if (notify) stages.put(m, Staging) else if (counts) s else stages,
        recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
        end' = end, late' = late,
      },
      notices' = if (notify) notices.set(m, target) else notices,
      upgraded' = upgraded, runs' = runs, kept' = kept, switching' = switching,
      switchLate' = switchLate,
    }
  }

  action disconnect = {
    nondet m = connected.oneOf()
    nondet atRisk = Bool.oneOf()
    all {
      connected' = connected.exclude(Set(m)),
      notices' = notices.set(m, 0),
      dark' = if (atRisk) dark.union(Set(m)) else dark,
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      stages' = stages, end' = end, late' = late, upgraded' = upgraded,
      runs' = runs, kept' = kept, switching' = switching, away' = away,
      switchLate' = switchLate,
    }
  }

  pure def staged(m: str, release: int, installed: int, fails: bool): Stage =
    if (schemaOf(release) < STATE.get(m)) CantRead
    else if (WAY.get(m) == Manual) WontFollow
    else if (WAY.get(m) == Homebrew) (if (installed == release) Staged else Upgrade)
    else if (fails) Failed
    else Staged

  // Models `decide::reported`.
  action report = {
    nondet m = connected.filter(n => notices.get(n) != 0).oneOf()
    nondet fails = Bool.oneOf()
    reportBy(m, fails)
  }

  action reportBy(m: str, fails: bool): bool = {
    val release = notices.get(m)
    val stage = staged(m, release, upgraded.get(m), fails)
    val counts = stageRuns and release == target and stages.keys().contains(m)
    val s = stages.set(m, stage)
    all {
      if (counts and stage == CantRead) all {
        cancel(s, m),
        recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
        late' = late, connected' = connected, upgraded' = upgraded,
      } else all {
        stages' = if (counts) s else stages,
        end' = if (counts and endsWith(s, late)) Switching else end,
        recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
        late' = late, connected' = connected, notices' = notices, upgraded' = upgraded,
      },
      kept' = if (WAY.get(m) == Downloads and stage == Staged) kept.set(m, release) else kept,
      runs' = runs, switching' = switching, away' = away, dark' = dark,
      switchLate' = switchLate,
    }
  }

  action brewUpgrade = {
    nondet m = MACHINES.filter(n => WAY.get(n) == Homebrew and notices.get(n) != 0).oneOf()
    all {
      upgraded' = upgraded.set(m, notices.get(m)),
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
      stages' = stages, end' = end, late' = late, connected' = connected, notices' = notices,
      switchStays,
    }
  }

  // Models `decide::tick`.
  action timeRunsOut = all {
    stageRuns,
    not(late),
    late' = true,
    end' = if (endsWith(stages, true)) Switching else end,
    recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
    stages' = stages, connected' = connected, notices' = notices, upgraded' = upgraded,
    switchStays,
  }

  // Models `decide::switching`, `decide::resumed`.
  action hubSwitches = {
    val told = connected.filter(m => stages.keys().contains(m) and stages.get(m) == Staged)
    val s = stages.set(HUB, Runs)
    all {
      recorded,
      end == Switching,
      runs.get(HUB) != target,
      runs' = runs.set(HUB, target),
      switching' = switching.keys().mapBy(m => if (told.contains(m)) target else switching.get(m)),
      away' = away.union(told),
      connected' = Set(),
      notices' = MACHINES.mapBy(_ => 0),
      if (allRun(s)) forget
      else all {
        stages' = s, end' = Switched,
        recorded' = recorded, target' = target, schemaKnown' = schemaKnown, late' = late,
      },
      switchLate' = false,
      upgraded' = upgraded, kept' = kept, dark' = dark,
    }
  }

  action machineSwitches = {
    nondet m = MACHINES.filter(n => switching.get(n) != 0).oneOf()
    all {
      runs' = runs.set(m, switching.get(m)),
      kept' = kept.set(m, 0),
      switching' = switching.set(m, 0),
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown, stages' = stages,
      end' = end, late' = late, connected' = connected, notices' = notices,
      upgraded' = upgraded, away' = away, dark' = dark, switchLate' = switchLate,
    }
  }

  pure def followed(m: str, release: int, own: int, staged: int, installed: int,
    fails: bool): int =
    if (schemaOf(release) < STATE.get(m)) own
    else if (WAY.get(m) == Downloads and (staged == release or not(fails))) release
    else if (WAY.get(m) == Homebrew and installed == release) release
    else own

  // Models `hear_refused`, `follow_hub`.
  action refused = {
    nondet m = MACHINES.exclude(connected).filter(n => runs.get(n) != runs.get(HUB)
      and switching.get(n) == 0).oneOf()
    nondet fails = Bool.oneOf()
    all {
      runs' = runs.set(m, followed(m, runs.get(HUB), runs.get(m), kept.get(m), upgraded.get(m),
        fails)),
      kept' = kept.set(m, 0),
      away' = away.exclude(Set(m)),
      dark' = dark.exclude(Set(m)),
      recorded' = recorded, target' = target, schemaKnown' = schemaKnown, stages' = stages,
      end' = end, late' = late, connected' = connected, notices' = notices,
      upgraded' = upgraded, switching' = switching, switchLate' = switchLate,
    }
  }

  // Models `decide::tick`.
  action switchTimeRunsOut = all {
    recorded,
    end == Switched,
    not(switchLate),
    switchLate' = true,
    forget,
    connected' = connected, notices' = notices, upgraded' = upgraded,
    runs' = runs, kept' = kept, switching' = switching, away' = away, dark' = dark,
  }

  action step = any {
    request,
    ownStaged,
    connect,
    disconnect,
    report,
    brewUpgrade,
    timeRunsOut,
    hubSwitches,
    machineSwitches,
    refused,
    switchTimeRunsOut,
  }

  val switchesToStaged = end == Switching implies stages.get(HUB) == Staged

  val switchesToReadable = (end == Switching or end == Switched)
    implies stages.keys().forall(m => stages.get(m) != CantRead)

  val connectedRunTheHubsRelease = connected.forall(m => runs.get(m) == runs.get(HUB))

  val switchesOnlyToStaged = MACHINES.forall(m => switching.get(m) != 0
    implies (kept.get(m) == switching.get(m) or upgraded.get(m) == switching.get(m)))

  val switchDarkensNoMachine = away.intersect(dark) == Set()

  val switchedRecordWaitsForAFollower = (recorded and end == Switched)
    implies followers(stages).exists(m => stages.get(m) != Runs)

  val cancelNamesTheMachine = match end {
    | Cancelled(m) => stages.keys().contains(m) and stages.get(m) == CantRead
    | _ => true
  }

  val countsOnceStaged = stageRuns and stages.keys().exists(m => m != HUB)
    implies stages.get(HUB) == Staged

  val noticesNameTheTarget = MACHINES.forall(m => notices.get(m) == 0 or notices.get(m) == target)

  val invariants = switchesToStaged and switchesToReadable and cancelNamesTheMachine
    and countsOnceStaged and noticesNameTheTarget and connectedRunTheHubsRelease
    and switchesOnlyToStaged and switchDarkensNoMachine and switchedRecordWaitsForAFollower

  action requested(release: int, machines: Set[str]): bool = all {
    recorded' = true, target' = release, schemaKnown' = false, stages' = Map(HUB -> Staging),
    end' = Running, late' = false, connected' = machines,
    notices' = MACHINES.mapBy(_ => 0), upgraded' = MACHINES.mapBy(_ => 0),
    runs' = MACHINES.union(Set(HUB)).mapBy(_ => RUNNING), kept' = MACHINES.mapBy(_ => 0),
    switching' = MACHINES.mapBy(_ => 0), away' = Set(), dark' = Set(), switchLate' = false,
  }

  run aMachineTooNewForTheReleaseCancelsItTest =
    requested(2, Set("desk"))
      .then(ownStaged)
      .then(report)
      .expect(end == Cancelled("desk") and notices.get("desk") == 0 and invariants)

  run aHomebrewMachineCountsAsStagedOnceUpgradedTest =
    requested(3, Set("laptop"))
      .then(ownStaged)
      .then(report)
      .expect(stages.get("laptop") == Upgrade and end == Running)
      .then(brewUpgrade)
      .then(report)
      .expect(stages.get("laptop") == Staged and end == Switching and invariants)

  run aMachineThatWontFollowEndsTheStageTest =
    requested(3, Set("server"))
      .then(ownStaged)
      .then(report)
      .expect(stages.get("server") == WontFollow and end == Switching and invariants)

  run theStagedMachinesSwitchWithTheHubTest =
    requested(3, Set("laptop", "desk", "server"))
      .then(ownStaged)
      .then(reportBy("desk", false))
      .then(reportBy("server", false))
      .then(reportBy("laptop", false))
      .then(brewUpgrade)
      .then(reportBy("laptop", false))
      .expect(end == Switching)
      .then(hubSwitches)
      .expect(away == Set("laptop", "desk") and connected == Set() and invariants)
      .then(machineSwitches)
      .then(machineSwitches)
      .then(connect)
      .then(connect)
      .expect(not(recorded) and runs.get("laptop") == 3 and runs.get("desk") == 3
        and dark == Set() and invariants)
}
