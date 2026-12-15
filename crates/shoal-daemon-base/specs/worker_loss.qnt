module worker_loss {
  type State = {
    attempt: int, running: bool, decided: bool, finished: bool,
    cancelled: bool, advanced: bool, losses: int, waiting: bool
  }
  var op: State

  action init = op' = {
    attempt: 1, running: true, decided: false, finished: false,
    cancelled: false, advanced: false, losses: 0, waiting: false
  }

  // The owner commits a step or a terminal decision before the worker
  // relays its result. Run::record rejects a previous worker.
  action advance = all {
    op.running, not(op.decided),
    op' = { ...op, advanced: true }
  }
  action decide = all {
    op.running, not(op.decided),
    op' = { ...op, decided: true }
  }
  action stale = all {
    op.attempt > 1,
    op' = op
  }

  // Run::lost follows revocation and the last admitted request.
  action lose = all {
    op.running,
    op' = { ...op, running: false, finished: op.decided }
  }

  // Run::cancel wakes recovery even between attempts.
  action cancel = all {
    not(op.cancelled), not(op.finished),
    op' = { ...op, cancelled: true, waiting: false }
  }

  val recovering = not(op.running) and not(op.finished) and not(op.waiting)

  // The owner either finishes cancellation or assigns a worker for
  // unfinished work, including cleanup. Run::retry sets the delay.
  action finishCancel = all {
    recovering, op.cancelled,
    op' = { ...op, finished: true }
  }
  action recoveredStep = all {
    recovering, not(op.advanced),
    op' = { ...op, advanced: true }
  }
  action retry = all {
    recovering,
    op' = { ...op, losses: if (op.advanced) 1 else op.losses + 1,
            advanced: false, waiting: true }
  }
  action replace = all {
    op.waiting,
    op' = { ...op, attempt: op.attempt + 1, running: true, waiting: false }
  }
  action cancelInCommit = all {
    op.waiting, not(op.cancelled),
    op' = { ...op, attempt: op.attempt + 1, cancelled: true, waiting: false }
  }
  action startFailed = all {
    op.waiting,
    op' = { ...op, attempt: op.attempt + 1, waiting: false }
  }

  action step = any {
    advance, decide, stale, lose, cancel, finishCancel, recoveredStep, retry, replace, startFailed, cancelInCommit,
    all { op.finished, init }
  }

  val invariants = and {
    op.finished implies (not(op.running) and not(op.waiting)),
    op.decided implies (op.running or op.finished),
    op.waiting implies (not(op.running) and op.losses > 0),
    op.finished implies (op.cancelled or op.decided),
  }

  run cancelInBackoffTest = init.then(lose).then(retry).then(startFailed)
    .then(retry).expect(op.losses == 2).then(cancel).then(finishCancel)
    .expect(op.finished and invariants)

  run cancelledAssignmentDoesNotLaunchTest = init.then(lose).then(retry)
    .then(cancelInCommit).expect(recovering and op.cancelled and invariants)

  run terminalBeforeLossTest = init.then(lose).then(retry).then(replace)
    .then(stale).expect(not(op.decided)).then(decide).then(lose)
    .expect(op.finished and invariants)
}
