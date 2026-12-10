// A hub's rollout of a release, as docs/design/hub.md (Rollouts) describes
// it: the hub's requests, its own stage, its notices, the machines'
// reports, the stage's end, the switch and the machines that follow it.
// Each action of the hub stands for a decision of
// `crates/shoal-hub/src/rollouts/decide.rs`, which `rollouts.rs` applies;
// the machines' actions model `member/stage.rs`, which reports what its
// stage found, `member/switch.rs`, which installs the copy it staged, and
// `member/follow.rs`, which follows a refusal. The hub delivers a notice or
// a cancellation as it decides it. A planned restart's window that ends
// before the machine came back is `crates/shoal-daemon/specs/machines.qnt`'s.
module rollouts {
  // Where a machine stands with the rollout's release; `Runs` once the
  // hub saw it run the release after the switch.
  type Stage = Staging | Staged | Upgrade | Failed | WontFollow | CantRead | Runs

  // How the stage ended: the hub switching to the release, the hub running
  // it while the record follows its machines, or cancelled, naming the
  // machine that cancelled it.
  type End = Running | Switching | Switched | Cancelled(str)

  // How a machine takes releases: downloaded, through Homebrew, or not at
  // all, as with `auto_update` off.
  type Way = Downloads | Homebrew | Manual

  pure val HUB = "hub"
  pure val MACHINES = Set("laptop", "desk", "server")
  // The release every machine runs first, and the ones a request may name.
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
  // The release each machine runs, the hub's own among them.
  var runs: str -> int
  // The release each machine keeps staged in its state directory; 0 for
  // none.
  var kept: str -> int
  // The release each machine the hub told to switch has yet to install;
  // 0 for none.
  var switching: str -> int
  // The machines whose absence the hub counts as a planned restart.
  var away: Set[str]
  // The machines the hub counts as gone dark, whose spaces it takes over.
  var dark: Set[str]
  // Whether the hub has run the release for 30 minutes since the switch.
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

  // The variables of the switch and the machines' releases, which most
  // actions of the stage leave.
  action switchStays: bool = all {
    runs' = runs, kept' = kept, switching' = switching, away' = away, dark' = dark,
    switchLate' = switchLate,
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
    | Running => true
    | Switching => true
    | _ => false
  }

  // The machines the record waits for once the hub runs its release:
  // each it counts, but the hub's own and those that won't follow.
  def followers(s: str -> Stage): Set[str] =
    s.keys().filter(m => m != HUB and s.get(m) != WontFollow)

  // Whether every machine the record waits for runs its release.
  def allRun(s: str -> Stage): bool = followers(s).forall(m => s.get(m) == Runs)

  // Forget the rollout.
  action forget: bool = all {
    recorded' = false, target' = 0, schemaKnown' = false, stages' = Map(), end' = Running,
    late' = false,
  }

  // `decide::request`: a request for another release than a stage under
  // way, or a switch under way, records a rollout that stages it on the
  // hub first, and the machines the rollout it replaces notified let its
  // notice go. One for the running release ends a stage under way.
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
        end' = if (endsWith(s, late)) Switching else Running,
        notices' = notices.keys().mapBy(m => if (connected.contains(m)) target else notices.get(m)),
      }
    },
    recorded' = recorded, target' = target, late' = late,
    connected' = connected, upgraded' = upgraded, switchStays,
  }

  // `decide::connected`: the link of a machine that runs the hub's release,
  // and is not restarting onto a switch, opens, so the hub counts it as
  // back. During a stage the hub staged, it
  // hears of it. Once the hub runs the rollout's release, the record counts
  // it as running it, and ends once every machine it waits for does.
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

  // A machine's link drops unannounced, and with it the notice it held. A
  // machine at risk goes dark.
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
    reportBy(m, fails)
  }

  // Machine `m`'s report, whose download `fails` or not.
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
      // A downloaded installation keeps the copy it staged.
      kept' = if (WAY.get(m) == Downloads and stage == Staged) kept.set(m, release) else kept,
      runs' = runs, switching' = switching, away' = away, dark' = dark,
      switchLate' = switchLate,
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
      switchStays,
    }
  }

  // `decide::tick` once the stage ran out of its time.
  action timeRunsOut = all {
    stageRuns,
    not(late),
    late' = true,
    end' = if (endsWith(stages, true)) Switching else end,
    recorded' = recorded, target' = target, schemaKnown' = schemaKnown,
    stages' = stages, connected' = connected, notices' = notices, upgraded' = upgraded,
    switchStays,
  }

  // The hub installs the release it switches to and restarts onto it.
  // Just before it exits, it tells each connected machine that staged the
  // release to switch (`decide::switching`), and counts each one's absence
  // as a planned restart. Its exit ends every link, and with them the
  // notices, before it hears of it, which counts no machine as dark. Once
  // it runs the release, the record follows its machines
  // (`decide::resumed`).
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

  // A machine the hub told to switch installs the copy it staged, or the
  // binary Homebrew put in place, and restarts onto it.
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

  // What release machine `m`, whose download `fails` or not, runs once
  // the hub refused it for running another than its `release`: the copy
  // it staged, a download, or the binary Homebrew put in place, unless
  // that release cannot read its state or it does not follow.
  pure def followed(m: str, release: int, own: int, staged: int, installed: int,
    fails: bool): int =
    if (schemaOf(release) < STATE.get(m)) own
    else if (WAY.get(m) == Downloads and (staged == release or not(fails))) release
    else if (WAY.get(m) == Homebrew and installed == release) release
    else own

  // The hub refuses the link of a machine of another release, which
  // proves its key and so counts as back (`hear_refused`), and follows the
  // hub's release (`follow_hub`).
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

  // `decide::tick` once the hub has run the release for 30 minutes since
  // the switch: the record ends, and machines that have yet to run the
  // release follow once the hub refuses them.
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

  // The hub switches only to a release it staged.
  val switchesToStaged = end == Switching implies stages.get(HUB) == Staged

  // No machine the stage counts cannot read the release the hub switches
  // to.
  val switchesToReadable = (end == Switching or end == Switched)
    implies stages.keys().forall(m => stages.get(m) != CantRead)

  // Every connected machine runs the hub's release.
  val connectedRunTheHubsRelease = connected.forall(m => runs.get(m) == runs.get(HUB))

  // A machine switches only to a release it staged.
  val switchesOnlyToStaged = MACHINES.forall(m => switching.get(m) != 0
    implies (kept.get(m) == switching.get(m) or upgraded.get(m) == switching.get(m)))

  // The rollout takes no machine's spaces over: no machine whose absence
  // is a restart of the switch counts as dark.
  val switchDarkensNoMachine = away.intersect(dark) == Set()

  // Once the hub runs its release, the record ends as soon as every
  // machine it waits for runs it too.
  val switchedRecordWaitsForAFollower = (recorded and end == Switched)
    implies followers(stages).exists(m => stages.get(m) != Runs)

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
    and countsOnceStaged and noticesNameTheTarget and connectedRunTheHubsRelease
    and switchesOnlyToStaged and switchDarkensNoMachine and switchedRecordWaitsForAFollower

  // The rollout of `release` that the hub, with `machines` connected, has
  // yet to stage.
  action requested(release: int, machines: Set[str]): bool = all {
    recorded' = true, target' = release, schemaKnown' = false, stages' = Map(HUB -> Staging),
    end' = Running, late' = false, connected' = machines,
    notices' = MACHINES.mapBy(_ => 0), upgraded' = MACHINES.mapBy(_ => 0),
    runs' = MACHINES.union(Set(HUB)).mapBy(_ => RUNNING), kept' = MACHINES.mapBy(_ => 0),
    switching' = MACHINES.mapBy(_ => 0), away' = Set(), dark' = Set(), switchLate' = false,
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
      .expect(stages.get("laptop") == Staged and end == Switching and invariants)

  // A machine that does not follow reports so, and the stage ends without
  // waiting for its time.
  run aMachineThatWontFollowEndsTheStageTest =
    requested(3, Set("server"))
      .then(ownStaged)
      .then(report)
      .expect(stages.get("server") == WontFollow and end == Switching and invariants)

  // Every connected machine that staged the release switches with the
  // hub and comes back on its release, none of them dark, and the record
  // ends once both run it. The server does not follow, so the record
  // does not wait for it.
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
