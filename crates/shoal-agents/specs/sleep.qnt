module sleep {
  type Mode = Awake | Turn | Recurring | Manual
  type Activity = Passive | Waking | Timer
  // Models `outdated_wrappers::WrapperRelease`.
  type Release = Current | Outdated | Replacing
  // `unturned` models `first_turns::since_restore`.
  type State = {
    mode: Mode, pending: Set[Activity], timer: bool, working: bool, armed: bool,
    wrapper: Release, replaced: bool, background: bool, unheard: bool, told: bool,
    unturned: bool,
  }
  var s: State

  action init = s' = {
    mode: Awake, pending: Set(), timer: false, working: false, armed: false,
    wrapper: Current, replaced: false, background: false, unheard: false, told: false,
    unturned: false,
  }

  // Models `idle_wakes::sleep::record`.
  action request(mode: Mode, timer: bool): bool = all {
    s.mode != Manual or mode == Manual or mode == Awake,
    s' = s.with("mode", mode).with("timer", mode != Awake and (timer or s.timer))
  }

  // Models `messages::queue_in`, `wake_timers`.
  action receive(activity: Activity): bool = all {
    activity != Timer or s.timer,
    s' = s.with("pending", s.pending.union(Set(if (activity == Passive and s.unturned) Waking else activity)))
      .with("timer", activity != Timer and s.timer)
  }

  // Models `links::wait::wake`, `turn_state::save`.
  val due = s.mode != Manual and not(s.working) and not(s.unheard) and s.pending.exclude(Set(Passive)) != Set()
  action arm = all {
    not(s.armed), due, not(s.replaced), s.wrapper == Current,
    s' = s.with("armed", true)
  }
  // Models `outdated_wrappers::replace_once_due`.
  action replace = all {
    due, s.wrapper == Outdated, not(s.replaced), not(s.background),
    s' = s.with("replaced", true).with("wrapper", Replacing)
  }
  action resume = all {
    s.replaced, not(s.working),
    s' = s.with("replaced", false).with("wrapper", Current).with("armed", false)
      .with("told", false).with("unturned", not(due)).with("working", due).with("pending", if (due) Set() else s.pending)
      .with("mode", if (due and s.mode == Turn) Awake else s.mode)
  }
  // Models `outdated_wrappers::unseen_turns`.
  action tell = all {
    s.working or s.unheard, s.wrapper != Current, s.pending.exclude(Set(Passive)) != Set(),
    s' = s.with("told", true)
  }
  action recover = all {
    s.told, not(s.replaced),
    s' = s.with("told", false).with("unheard", false).with("background", false)
      .with("wrapper", Current).with("armed", false).with("mode", Awake)
      .with("working", s.pending.exclude(Set(Passive)) != Set()).with("pending", Set())
      .with("unturned", s.pending.exclude(Set(Passive)) == Set())
  }
  action failReplacement = all { s.replaced, s' = s.with("replaced", false) }
  // Models `execution::wake::prompt_when_due`.
  action skipPrompt = all { s.armed, s' = s.with("armed", false) }
  action wake = all {
    s.armed, due,
    s' = s.with("working", true).with("armed", false).with("pending", Set())
      .with("unturned", false)
      .with("mode", if (s.mode == Turn) Awake else s.mode)
  }
  // Models `queue::entries::reserve_queue_entry`.
  action requeueRestore = all { s.armed, s.mode == Manual, s' = s.with("armed", false) }
  // Models `first_turns::restoring`.
  action startRestore = all {
    s.mode != Manual, not(s.working),
    s' = s.with("pending", if (s.pending.contains(Passive)) s.pending.union(Set(Waking)) else s.pending)
      .with("unturned", true)
  }
  action finish(background: bool, unheard: bool): bool = all {
    s.working,
    s' = s.with("working", false).with("background", background or s.background)
      .with("unheard", unheard)
  }
  // Models `execution::acp::reports::send_turn`.
  action hear = all { s.unheard, s' = s.with("unheard", false) }
  action endBackground = all { s.background, s' = s.with("background", false) }
  action restart = s' = s.with("armed", false)
  // Models `execution_connection::reattach`.
  action upgrade = s' = s.with("armed", false).with("wrapper", Outdated)

  action step = any {
    request(Turn, true), request(Recurring, false), request(Manual, false),
    request(Awake, false), receive(Passive), receive(Waking), receive(Timer),
    arm, skipPrompt, wake, requeueRestore, startRestore, finish(true, false), finish(false, false),
    finish(false, true), hear, endBackground, restart,
    upgrade, replace, resume, failReplacement, tell, recover
  }

  val sleepHoldsWakes = (s.mode == Manual or s.pending == Set(Passive)) implies not(due)
  val replacementTakesTheWake = (s.replaced or s.wrapper != Current) implies not(s.armed)
  val replacementStopsNoWork = s.replaced implies not(s.background)
  val onlyUnseenTurnsAreTold = s.told implies s.wrapper != Current
  val invariants = sleepHoldsWakes and replacementTakesTheWake and replacementStopsNoWork
    and onlyUnseenTurnsAreTold

  run aSkippedPromptRearmsTest = init.then(receive(Waking)).then(arm)
    .then(skipPrompt).expect(due and not(s.armed))
    .then(arm).then(wake).expect(s.working and s.pending == Set())

  run aRestoreTakesPassiveMessagesTest = init.then(receive(Passive))
    .expect(not(due)).then(startRestore).then(arm).then(wake)
    .expect(s.working and s.pending == Set())

  run aMessageAfterARestoreStartsItsTurnTest = init.then(startRestore).then(receive(Passive))
    .then(arm).then(wake).expect(s.working and s.pending == Set() and not(s.unturned))
    .then(finish(false, false)).then(receive(Passive)).expect(not(due))

  run sleepOvertakesWakeTest = init.then(receive(Waking)).then(arm)
    .then(request(Manual, false)).then(receive(Passive)).then(restart)
    .expect(not(due) and s.pending == Set(Waking, Passive))
    .then(request(Awake, false)).then(arm).then(wake).then(finish(false, false))
    .then(request(Awake, false)).expect(not(due) and s.pending == Set())

  run sleepBeforeRestoreRegistrationTest = init.then(receive(Waking)).then(arm)
    .then(request(Manual, false)).then(requeueRestore)
    .expect(not(s.working) and not(s.armed) and s.pending == Set(Waking))
    .then(request(Awake, false)).then(arm).then(wake).expect(s.working)

  run timerFiresBeforeUndoTest = init.then(request(Turn, true)).then(request(Manual, false))
    .then(receive(Timer)).then(request(Awake, false)).expect(due and not(s.timer))

  run undoCancelsTimerTest = init.then(request(Turn, true)).then(request(Manual, false))
    .then(receive(Passive)).then(request(Awake, false)).expect(not(due) and not(s.timer))

  run aReplacementTakesOverAWakeAfterAnUpgradeTest = init.then(upgrade).then(receive(Waking))
    .then(replace).then(resume)
    .expect(s.working and s.pending == Set() and s.wrapper == Current)

  run anUpgradeCutsOffAWakeUnderWayTest = init.then(receive(Waking)).then(arm).then(upgrade)
    .expect(due and not(s.armed)).then(replace).then(resume).expect(s.working)

  run aRecordedReplacementOutlivesAnotherUpgradeTest = init.then(upgrade).then(receive(Waking))
    .then(replace).then(upgrade).then(resume).expect(s.working and s.wrapper == Current)

  run aFailedReplacementRepeatsOnlyOnceTheWrapperReattachesTest = init.then(upgrade)
    .then(receive(Waking)).then(replace).then(failReplacement)
    .expect(due and s.wrapper == Replacing)
    .then(upgrade).then(replace).then(resume).expect(s.working)

  run backgroundWorkDelaysAReplacementTest = init.then(receive(Waking)).then(arm).then(wake)
    .then(finish(true, false)).then(upgrade).then(receive(Waking))
    .expect(due and s.background).then(endBackground).then(replace).then(resume).expect(s.working and s.wrapper == Current)

  run aTurnThatEndsAcrossAnUpgradeIsReplacedOnceHeardTest = init.then(receive(Waking)).then(arm)
    .then(wake).then(upgrade).then(finish(false, true)).then(receive(Waking))
    .expect(not(due) and s.pending == Set(Waking))
    .then(hear).then(replace).then(resume).expect(s.working and s.wrapper == Current)

  run aTurnEndAnOlderWrapperLosesIsToldTest = init.then(receive(Waking)).then(arm).then(wake)
    .then(upgrade).then(finish(false, true)).then(receive(Waking)).expect(not(due))
    .then(tell).then(recover).expect(s.working and s.wrapper == Current and not(s.told))

  run sleepOvertakesAReplacementTest = init.then(upgrade).then(receive(Waking)).then(replace)
    .then(request(Manual, false)).then(resume)
    .expect(not(s.working) and s.pending == Set(Waking) and s.wrapper == Current)
}
