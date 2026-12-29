// The runs of one user, whose ledger no other user's runs touch, and the life
// of the service process around them. The actions model `ledger.rs`, `runs.rs`
// and `service.rs`, and systemd's socket activation and restart.
//
// A run's caller retries it while the ledger still remembers how it ended.
module operations {
  pure val MAKES = Set("make", "guard")
  pure val REMOVES = Set("remove", "removeToo", "release")
  pure val RUNS = MAKES.union(REMOVES)

  // The run that made what each remove asks for.
  pure def subject(r: str): str = if (r == "release") "guard" else "make"

  // Models `ledger::Step`; `Unknown` is a run the ledger does not hold.
  type Step = Unknown | Planned | SettledDone | SettledRejected

  // Models one turn of `Runs::perform`, between the writes of the ledger.
  type Attempt = Idle | Recorded(str) | Affected(str) | Mismatched(str)

  // `Foreign` is another thing in the place of what the service made.
  type Target = Nothing | Ours | Foreign

  var steps: str -> Step
  // The interrupted runs that the service no longer attempts by itself.
  var leftToCaller: Set[str]
  var records: Set[str]
  var attempt: Attempt
  var target: str -> Target
  // Callers whose connections wait in the socket, by the run they ask for.
  var waiting: Set[str]
  var running: bool
  var restartDue: bool
  var permitted: bool
  var made: str -> int
  var foreignRemoved: bool

  val busy: bool = attempt != Idle

  // Models `Operations::obliges`.
  val obliged: bool = records.contains("guard")

  action init = all {
    steps' = RUNS.mapBy(_ => Unknown),
    leftToCaller' = Set(),
    records' = Set(),
    attempt' = Idle,
    target' = MAKES.mapBy(_ => Nothing),
    waiting' = Set(),
    running' = false,
    restartDue' = false,
    permitted' = true,
    made' = MAKES.mapBy(_ => 0),
    foreignRemoved' = false,
  }

  action processKept = all { running' = running, restartDue' = restartDue }
  action ledgerKept = all {
    steps' = steps, leftToCaller' = leftToCaller, records' = records,
  }
  action worldKept = all { target' = target, made' = made, foreignRemoved' = foreignRemoved }

  action ask(r: str): bool = all {
    not(waiting.contains(r)),
    waiting' = waiting.union(Set(r)),
    attempt' = attempt, permitted' = permitted,
    processKept, ledgerKept, worldKept,
  }

  // systemd starts the service for a waiting caller, and after a crash.
  action activate = all {
    not(running),
    waiting != Set() or restartDue,
    running' = true,
    restartDue' = false,
    attempt' = Idle, waiting' = waiting, permitted' = permitted,
    ledgerKept, worldKept,
  }

  // The answer comes from the policy, the ledger or the plan. Nothing changes.
  action answer(r: str): bool = all {
    running, not(busy),
    waiting.contains(r),
    or {
      not(permitted),
      steps.get(r) == SettledDone,
      steps.get(r) == SettledRejected,
      steps.get(r) == Unknown and REMOVES.contains(r) and not(records.contains(subject(r))),
    },
    waiting' = waiting.exclude(Set(r)),
    attempt' = attempt, permitted' = permitted,
    processKept, ledgerKept, worldKept,
  }

  // Models `Runs::planned`: the ledger holds the plan before its effect.
  action plan(r: str): bool = all {
    running, not(busy), permitted,
    waiting.contains(r),
    steps.get(r) == Unknown,
    REMOVES.contains(r) implies records.contains(subject(r)),
    steps' = steps.set(r, Planned),
    leftToCaller' = leftToCaller,
    records' = records,
    attempt' = Recorded(r),
    waiting' = waiting.exclude(Set(r)),
    permitted' = permitted,
    processKept, worldKept,
  }

  // Models `Runs::recover`: the service attempts an interrupted run by itself
  // once, whether or not that attempt ends.
  action recover(r: str): bool = all {
    running, not(busy), permitted,
    steps.get(r) == Planned,
    not(leftToCaller.contains(r)),
    leftToCaller' = leftToCaller.union(Set(r)),
    steps' = steps, records' = records,
    attempt' = Recorded(r),
    waiting' = waiting, permitted' = permitted,
    processKept, worldKept,
  }

  // A caller's retry.
  action resume(r: str): bool = all {
    running, not(busy), permitted,
    waiting.contains(r),
    steps.get(r) == Planned,
    attempt' = Recorded(r),
    waiting' = waiting.exclude(Set(r)),
    permitted' = permitted,
    processKept, ledgerKept, worldKept,
  }

  // Models `Operations::perform`, which checks the target's identity again and
  // finds what an earlier attempt did. Its contract makes the check and the
  // effect one step, so no action comes between them. `foreignRemoved` tells
  // if the check goes missing.
  action perform = all {
    match attempt {
      | Recorded(r) =>
          if (MAKES.contains(r)) all {
            attempt' = Affected(r),
            target' = target.set(r, Ours),
            made' = if (target.get(r) == Nothing) made.setBy(r, n => n + 1) else made,
            foreignRemoved' = foreignRemoved,
          } else if (target.get(subject(r)) == Foreign) all {
            attempt' = Mismatched(r),
            worldKept,
          } else all {
            attempt' = Affected(r),
            target' = target.set(subject(r), Nothing),
            made' = made,
            foreignRemoved' = (foreignRemoved or target.get(subject(r)) == Foreign),
          }
      | _ => all { false, attempt' = attempt, worldKept }
    },
    waiting' = waiting, permitted' = permitted,
    processKept, ledgerKept,
  }

  // Models `Ledger::settle`.
  action settle = all {
    match attempt {
      | Affected(r) => all {
          steps' = steps.set(r, SettledDone),
          leftToCaller' = leftToCaller.exclude(Set(r)),
          records' = if (MAKES.contains(r)) records.union(Set(r))
                     else records.exclude(Set(subject(r))),
        }
      | Mismatched(r) => all {
          steps' = steps.set(r, SettledRejected),
          leftToCaller' = leftToCaller.exclude(Set(r)),
          records' = records,
        }
      | _ => all { false, ledgerKept }
    },
    attempt' = Idle,
    waiting' = waiting, permitted' = permitted,
    processKept, worldKept,
  }

  // The ledger, the target and the callers in the socket outlast the process.
  action crash = all {
    running,
    running' = false,
    restartDue' = true,
    attempt' = Idle,
    waiting' = waiting, permitted' = permitted,
    ledgerKept, worldKept,
  }

  // Models the end of `Service::serve`. A caller can connect at any moment, so
  // `waiting` may fill right after.
  action idleExit = all {
    running, not(busy), not(obliged),
    waiting == Set(),
    running' = false,
    restartDue' = false,
    attempt' = attempt, waiting' = waiting, permitted' = permitted,
    ledgerKept, worldKept,
  }

  // What the service made is within others' reach only once it is recorded,
  // as `Operations::perform` demands.
  action substitute(r: str): bool = all {
    records.contains(r),
    target.get(r) != Foreign,
    target' = target.set(r, Foreign),
    made' = made, foreignRemoved' = foreignRemoved,
    attempt' = attempt, waiting' = waiting, permitted' = permitted,
    processKept, ledgerKept,
  }

  // Root edits the policy.
  action setPolicy(allows: bool): bool = all {
    permitted != allows,
    permitted' = allows,
    attempt' = attempt, waiting' = waiting,
    processKept, ledgerKept, worldKept,
  }

  action step = {
    nondet r = RUNS.oneOf()
    nondet replaced = MAKES.oneOf()
    nondet allows = Set(true, false).oneOf()
    any {
      ask(r),
      activate,
      answer(r),
      plan(r),
      recover(r),
      resume(r),
      perform,
      settle,
      crash,
      idleExit,
      substitute(replaced),
      setPolicy(allows),
    }
  }

  val nothingForeignIsRemoved = not(foreignRemoved)

  val aRunTakesEffectOnce = MAKES.forall(r => made.get(r) <= 1)

  val everyEffectIsPlannedFirst = MAKES.forall(r =>
    target.get(r) != Nothing implies steps.get(r) != Unknown)

  // Nothing the service made is without a record, except while its run waits
  // for another attempt.
  val nothingIsLost = MAKES.forall(r =>
    target.get(r) == Ours implies records.contains(r) or steps.get(r) == Planned)

  // A protection lasts: only a crash ends the process, and systemd restarts it.
  val obligationsKeepTheService = obliged implies running or restartDue

  val onlyAProcessActs = busy implies running

  val invariants = and {
    nothingForeignIsRemoved,
    aRunTakesEffectOnce,
    everyEffectIsPlannedFirst,
    nothingIsLost,
    obligationsKeepTheService,
    onlyAProcessActs,
  }

  action runOnce(r: str): bool =
    ask(r).then(activate).then(plan(r)).then(perform).then(settle)

  action thenRun(r: str): bool = ask(r).then(plan(r)).then(perform).then(settle)

  action checked(holds: bool): bool = all {
    assert(holds),
    attempt' = attempt, waiting' = waiting, permitted' = permitted,
    processKept, ledgerKept, worldKept,
  }

  run crashAfterTheEffectKeepsOneTargetTest = init
    .then(ask("make")).then(activate).then(plan("make")).then(perform)
    .then(crash).then(activate).then(recover("make")).then(perform).then(settle)
    .then(checked(made.get("make") == 1 and records == Set("make")))

  run crashAfterARemovalSettlesItTest = init
    .then(runOnce("make"))
    .then(ask("remove")).then(plan("remove")).then(perform)
    .then(crash).then(activate).then(recover("remove")).then(perform).then(settle)
    .then(checked(target.get("make") == Nothing and records == Set()))

  run aSubstituteSurvivesARetriedRemovalTest = init
    .then(runOnce("make"))
    .then(ask("remove")).then(plan("remove")).then(crash)
    .then(substitute("make"))
    .then(activate).then(recover("remove")).then(perform).then(settle)
    .then(checked(target.get("make") == Foreign and steps.get("remove") == SettledRejected))

  run twoRemovalsOfOneTargetTest = init
    .then(runOnce("make"))
    .then(ask("removeToo")).then(thenRun("remove"))
    .then(answer("removeToo"))
    .then(checked(steps.get("removeToo") == Unknown and target.get("make") == Nothing))

  run aRevokedUserFinishesNothingTest = init
    .then(ask("make")).then(activate).then(plan("make")).then(crash)
    .then(setPolicy(false)).then(activate)
    .then(recover("make"))
    .fail()

  action crashedRecovery = init
    .then(ask("make")).then(activate).then(plan("make")).then(crash)
    .then(activate).then(recover("make")).then(crash)
    .then(activate)

  run aRunThatCrashesItsRecoveryIsNotRecoveredAgainTest = crashedRecovery
    .then(recover("make"))
    .fail()

  run aRunThatCrashesItsRecoverySettlesForItsCallerTest = crashedRecovery
    .then(ask("make")).then(resume("make")).then(perform).then(settle)
    .then(checked(made.get("make") == 1 and leftToCaller == Set()))

  run anObligationOutlivesACrashAndIdlenessTest = init
    .then(runOnce("guard"))
    .then(crash).then(activate)
    .then(idleExit)
    .fail()

  run aReleasedServiceEndsTest = init
    .then(runOnce("guard")).then(thenRun("release")).then(idleExit)
    .then(checked(not(running) and not(restartDue)))

  run aCallerAtTheExitActivatesTheNextProcessTest = init
    .then(runOnce("make")).then(idleExit)
    .then(ask("make")).then(activate).then(answer("make"))
    .then(checked(made.get("make") == 1))
}
