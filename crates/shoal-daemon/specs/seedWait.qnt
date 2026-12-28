// One launch waiting for its preparation. queue.qnt models admission.
module seedWait {
  type Phase = Creating | SettingUp | Hook | Released | Failed | CreationFailed
  type State = {
    phase: Phase, waiting: bool, cancelled: bool, blocked: bool, asked: bool
  }
  var s: State

  action init = s' = {
    phase: Creating, waiting: true, cancelled: false, blocked: false, asked: false
  }

  // An elapsed request deadline no longer ends the worker's Create step.
  action deadline = all { s.waiting, s' = s }
  action block = s' = s.with("blocked", not(s.blocked))
  val canAsk = not(s.blocked) and s.phase.in(Set(Creating, SettingUp, Hook))
  action ask = all {
    canAsk,
    s' = s.with("asked", true).with("waiting", false),
  }
  action cancel = all {
    s.phase == Creating,
    s' = s.with("cancelled", true).with("waiting", false),
  }
  action warmed = all { s.waiting, s' = s.with("waiting", false) }

  // The worker reports the result after the creator returns. A recorded
  // cancellation prevents the next step even when creation succeeded.
  action created = all {
    s.phase == Creating, not(s.waiting),
    s' = s.with("phase", if (s.cancelled) Failed else SettingUp),
  }
  action setup = all { s.phase == SettingUp, s' = s.with("phase", Hook) }
  action failure = all {
    s.phase.in(Set(Creating, SettingUp, Hook)), not(s.waiting),
    s' = s.with("phase", if (s.phase == Creating) CreationFailed else Failed),
  }
  action retry = all {
    s.phase == CreationFailed,
    s' = s.with("phase", Creating).with("cancelled", false).with("waiting", not(s.asked)),
  }
  action release = all { s.phase == Hook, s' = s.with("phase", Released) }

  action step = any { deadline, block, ask, cancel, warmed, created, setup, failure, retry, release }

  val invariants = and {
    s.waiting implies (s.phase == Creating and not(s.asked) and not(s.cancelled)),
    s.cancelled implies s.phase.in(Set(Creating, Failed, CreationFailed)),
    s.phase == Failed implies not(canAsk),
  }

  run cancelTest = init.then(deadline).then(cancel).then(created)
    .expect(s.phase == Failed)

  run retryTest = init.then(cancel).then(failure).then(retry).expect(s.waiting)

  run startTest = init.then(deadline).then(block).expect(not(canAsk))
    .then(block).then(ask).then(created).then(setup).then(release)
    .expect(s.phase == Released)

  run warmedTest = init.then(deadline).then(warmed).then(created)
    .then(setup).then(release).expect(s.phase == Released and not(s.asked))

  run failedSetupTest = init.then(ask).then(created).then(failure).expect(not(canAsk))
}
