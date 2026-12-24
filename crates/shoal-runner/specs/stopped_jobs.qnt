// The actions model `jobs/reruns/records.rs` in `crates/shoal-runner/src` and
// `ci/stopped.rs` in `crates/shoal-forge/src`.
module stopped_jobs {
  var handle: int
  var pending: int
  var inFlight: int
  var stopped: bool
  var visible: bool
  // This machine's runner took the current attempt.
  var ours: bool

  action init = all {
    handle' = 1, pending' = 0, inFlight' = 0, stopped' = false, visible' = false,
    ours' = false,
  }

  action take = all {
    not(ours), not(visible),
    ours' = true,
    handle' = handle, pending' = pending, inFlight' = inFlight, stopped' = stopped,
    visible' = visible,
  }

  // Models `taken_job` and `records::keep`. A claim whose runner took no job
  // cut nothing off: the job still waits for any runner, so the stop records
  // nothing.
  action stop = all {
    not(stopped), not(visible),
    pending' = if (ours) handle else pending, stopped' = ours, visible' = false,
    handle' = handle, inFlight' = inFlight, ours' = ours,
  }

  action read = all {
    inFlight == 0, pending != 0,
    inFlight' = pending,
    handle' = handle, pending' = pending, stopped' = stopped, visible' = visible,
    ours' = ours,
  }

  action cancellationVisible = all {
    stopped, not(visible),
    visible' = true, stopped' = stopped, handle' = handle,
    pending' = pending, inFlight' = inFlight, ours' = ours,
  }

  // A cancel of the run, such as `shoal ci cancel`, ends the attempt whoever
  // took it.
  action cancelRun = all {
    not(visible),
    visible' = true, stopped' = stopped, handle' = handle,
    pending' = pending, inFlight' = inFlight, ours' = ours,
  }

  action restartJob = all {
    visible,
    handle' = handle + 1, stopped' = false, visible' = false, ours' = false,
    pending' = pending, inFlight' = inFlight,
  }

  // Models `RetryPolicy` in `shoal-forge`'s `rerun_job`.
  val canRetry = inFlight == handle and visible
  action retry = all { canRetry, restartJob }

  // Models `records::forget`.
  action forget = all {
    inFlight != 0, inFlight < handle,
    pending' = if (pending == inFlight) 0 else pending,
    inFlight' = 0, handle' = handle, stopped' = stopped, visible' = visible,
    ours' = ours,
  }

  action leavePending = all {
    inFlight' = 0, pending' = pending, handle' = handle, stopped' = stopped, visible' = visible,
    ours' = ours,
  }

  action step = any {
    take, stop, read, cancellationVisible, cancelRun, restartJob, retry, forget, leavePending,
  }

  // A record of the current attempt names one this machine's runner took, so
  // a retry never brings back an attempt only a cancel of its run ended.
  val invariants = and {
    stopped implies pending == handle,
    pending == handle implies ours,
  }

  run secondStopSurvivesCleanupTest = init.then(take).then(stop).then(read)
    .then(cancellationVisible).then(restartJob).then(take).then(stop).then(forget)
    .expect(pending == 2)

  run lostResponseDoesNotRetryANewerAttemptTest = init.then(take).then(stop).then(read)
    .expect(not(canRetry)).then(cancellationVisible).then(leavePending)
    .then(read).then(retry).then(leavePending).then(read)
    .expect(not(canRetry)).then(forget).expect(pending == 0)

  run aStopBeforeOurRunnerTookTheJobRecordsNothingTest = init.then(stop)
    .expect(pending == 0 and not(stopped)).then(take).then(cancelRun)
    .expect(pending == 0 and not(canRetry))
}
