module sleep {
  type Mode = Awake | Turn | Recurring | Manual
  type Activity = Passive | Waking | Timer
  type State = { mode: Mode, pending: Set[Activity], timer: bool, working: bool, armed: bool }
  var s: State

  action init = s' = {mode: Awake, pending: Set(), timer: false, working: false, armed: false}

  // idle_wakes::sleep::record
  action request(mode: Mode, timer: bool): bool = all {
    s.mode != Manual or mode == Manual or mode == Awake,
    s' = s.with("mode", mode).with("timer", mode != Awake and (timer or s.timer))
  }

  // messages::queue_in and wake_timers
  action receive(activity: Activity): bool = all {
    activity != Timer or s.timer,
    s' = s.with("pending", s.pending.union(Set(activity))).with("timer", activity != Timer and s.timer)
  }

  // links::wait::wake and turn_state::save
  val due = s.mode != Manual and not(s.working) and s.pending.exclude(Set(Passive)) != Set()
  action arm = all { not(s.armed), due, s' = s.with("armed", true) }
  // execution::wake::prompt_when_due when a claim or sleep prevents submission.
  action skipPrompt = all { s.armed, s' = s.with("armed", false) }
  action wake = all {
    s.armed, due,
    s' = s.with("working", true).with("armed", false).with("pending", Set())
      .with("mode", if (s.mode == Turn) Awake else s.mode)
  }
  // queue::entries::reserve_queue_entry
  action requeueRestore = all { s.armed, s.mode == Manual, s' = s.with("armed", false) }
  action finish = all { s.working, s' = s.with("working", false) }
  action restart = s' = s.with("armed", false)

  action step = any {
    request(Turn, true), request(Recurring, false), request(Manual, false),
    request(Awake, false), receive(Passive), receive(Waking), receive(Timer),
    arm, skipPrompt, wake, requeueRestore, finish, restart
  }

  val invariants = (s.mode == Manual or s.pending == Set(Passive)) implies not(due)

  run aSkippedPromptRearmsTest = init.then(receive(Waking)).then(arm)
    .then(skipPrompt).expect(due and not(s.armed))
    .then(arm).then(wake).expect(s.working and s.pending == Set())

  run sleepOvertakesWakeTest = init.then(receive(Waking)).then(arm)
    .then(request(Manual, false)).then(receive(Passive)).then(restart)
    .expect(not(due) and s.pending == Set(Waking, Passive))
    .then(request(Awake, false)).then(arm).then(wake).then(finish)
    .then(request(Awake, false)).expect(not(due) and s.pending == Set())

  run sleepBeforeRestoreRegistrationTest = init.then(receive(Waking)).then(arm)
    .then(request(Manual, false)).then(requeueRestore)
    .expect(not(s.working) and not(s.armed) and s.pending == Set(Waking))
    .then(request(Awake, false)).then(arm).then(wake).expect(s.working)

  run timerFiresBeforeUndoTest = init.then(request(Turn, true)).then(request(Manual, false))
    .then(receive(Timer)).then(request(Awake, false)).expect(due and not(s.timer))

  run undoCancelsTimerTest = init.then(request(Turn, true)).then(request(Manual, false))
    .then(receive(Passive)).then(request(Awake, false)).expect(not(due) and not(s.timer))
}
