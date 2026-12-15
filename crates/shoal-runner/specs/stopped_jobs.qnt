// One job ID. Its handle changes on every retry. The runner and the hub
// each keep one pending stop while a retry or handoff is in flight.
module stopped_jobs {
  var handle: int
  var pending: int
  var inFlight: int
  var stopped: bool

  action init = all {
    handle' = 1, pending' = 0, inFlight' = 0, stopped' = false,
  }

  // records::keep
  action stop = all {
    not(stopped),
    pending' = handle, stopped' = true,
    handle' = handle, inFlight' = inFlight,
  }

  action read = all {
    inFlight == 0, pending != 0,
    inFlight' = pending,
    handle' = handle, pending' = pending, stopped' = stopped,
  }

  action restartJob = all {
    stopped,
    handle' = handle + 1, stopped' = false,
    pending' = pending, inFlight' = inFlight,
  }

  // records::forget after a successful handoff or a settled retry.
  action forget = all {
    inFlight != 0, inFlight < handle,
    pending' = if (pending == inFlight) 0 else pending,
    inFlight' = 0, handle' = handle, stopped' = stopped,
  }

  action restartDaemon = all {
    inFlight' = 0, pending' = pending, handle' = handle, stopped' = stopped,
  }

  action step = any { stop, read, restartJob, forget, restartDaemon }

  val invariants = stopped implies pending == handle

  run secondStopSurvivesCleanupTest = init.then(stop).then(read)
    .then(restartJob).then(stop).then(forget).expect(pending == 2)
}
