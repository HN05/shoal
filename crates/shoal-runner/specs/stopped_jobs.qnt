// One job ID. Its handle changes on every retry. The runner and the hub
// each keep one pending stop while a retry or handoff is in flight.
module stopped_jobs {
  var handle: int
  var pending: int
  var inFlight: int
  var stopped: bool
  var visible: bool

  action init = all {
    handle' = 1, pending' = 0, inFlight' = 0, stopped' = false, visible' = false,
  }

  // records::keep
  action stop = all {
    not(stopped),
    pending' = handle, stopped' = true, visible' = false,
    handle' = handle, inFlight' = inFlight,
  }

  action read = all {
    inFlight == 0, pending != 0,
    inFlight' = pending,
    handle' = handle, pending' = pending, stopped' = stopped, visible' = visible,
  }

  action cancellationVisible = all {
    stopped, not(visible),
    visible' = true, stopped' = stopped, handle' = handle,
    pending' = pending, inFlight' = inFlight,
  }

  // A manual retry or a successful retry whose response may be lost.
  action restartJob = all {
    visible,
    handle' = handle + 1, stopped' = false, visible' = false,
    pending' = pending, inFlight' = inFlight,
  }

  // RetryPolicy::decide for a job that can retry during an active run.
  val canRetry = inFlight == handle and visible
  action retry = all { canRetry, restartJob }

  // records::forget after observing a replacement attempt.
  action forget = all {
    inFlight != 0, inFlight < handle,
    pending' = if (pending == inFlight) 0 else pending,
    inFlight' = 0, handle' = handle, stopped' = stopped, visible' = visible,
  }

  // An unfinished job, a refusal or a restart leaves the stop pending.
  action leavePending = all {
    inFlight' = 0, pending' = pending, handle' = handle, stopped' = stopped, visible' = visible,
  }

  action step = any { stop, read, cancellationVisible, restartJob, retry, forget, leavePending }

  val invariants = stopped implies pending == handle

  run secondStopSurvivesCleanupTest = init.then(stop).then(read)
    .then(cancellationVisible).then(restartJob).then(stop).then(forget)
    .expect(pending == 2)

  run lostResponseDoesNotRetryANewerAttemptTest = init.then(stop).then(read)
    .expect(not(canRetry)).then(cancellationVisible).then(leavePending)
    .then(read).then(retry).then(leavePending).then(read)
    .expect(not(canRetry)).then(forget).expect(pending == 0)
}
