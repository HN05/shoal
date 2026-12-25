// The actions model `executions/lifecycle/decide.rs`, `executions/decide.rs`,
// `executions/decide/exit.rs` and `execution_connection.rs` in
// `crates/shoal-agents/src`.
module executions {
  // Models `ExecutionState`.
  type Phase = Running | Stopping | Finished | StoppingSurvivors | Verifying | Unknown | Gone

  type Wrapper = Runs | StopsCommand | Reported | Ended

  type End = NotEnded | Stopped | Exited

  var phase: Phase
  // Models `execution_stop_requests`.
  var stopRecorded: bool
  var wrapper: Wrapper
  var connected: bool
  // Models `Stop::prior`.
  var connectionStop: bool
  var stopReached: bool
  var ended: End
  var unrecorded: bool

  action init = all {
    phase' = Running,
    stopRecorded' = false,
    wrapper' = Runs,
    connected' = true,
    connectionStop' = false,
    stopReached' = false,
    ended' = NotEnded,
    unrecorded' = false,
  }

  // Models `decide::stop`, `Agents::request_stop`.
  action requestStop = all {
    connected,
    phase == Running or phase == Stopping,
    phase' = Stopping,
    stopRecorded' = true,
    wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // Models `StopAsked`.
  action deliverStop = all {
    connected,
    phase == Stopping,
    wrapper == Runs,
    wrapper' = StopsCommand,
    connectionStop' = true,
    stopReached' = true,
    phase' = phase, stopRecorded' = stopRecorded, connected' = connected, ended' = ended,
    unrecorded' = unrecorded,
  }

  // Models `ends_for_stop`.
  action stopCrossesExit = all {
    connected,
    phase == Stopping,
    wrapper == Reported,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    ended' = ended, connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // Models `paused`.
  action pauses = all {
    connected,
    wrapper == Runs or wrapper == StopsCommand,
    connectionStop' = true,
    stopReached' = true,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    ended' = ended,
    unrecorded' = unrecorded,
  }

  // Models `started`.
  action resumes = all {
    connected,
    wrapper == Runs,
    connectionStop,
    not(stopRecorded),
    connectionStop' = false,
    stopReached' = false,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    ended' = ended,
    unrecorded' = unrecorded,
  }

  action commandExits = all {
    wrapper == Runs or wrapper == StopsCommand,
    wrapper' = Reported,
    phase' = phase, stopRecorded' = stopRecorded, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // Models `serve`, `decide::completion_sources`.
  action reportExit = all {
    connected,
    wrapper == Reported,
    phase == Running or phase == Stopping,
    phase' = Finished,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // Models `exit::preparation`.
  action stopSurvivors = all {
    connected,
    phase == Finished,
    phase' = StoppingSurvivors,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  action verify = all {
    connected,
    phase == Finished or phase == StoppingSurvivors,
    phase' = Verifying,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // Models `exit::exit`.
  action complete = all {
    connected,
    phase == Verifying,
    phase' = Gone,
    stopRecorded' = false,
    wrapper' = Ended,
    connected' = connected,
    connectionStop' = connectionStop,
    stopReached' = stopReached,
    ended' = if (connectionStop) Stopped else Exited,
    unrecorded' = unrecorded,
  }

  // Models `interrupt_connected`.
  action daemonRestarts = all {
    phase != Gone and phase != Unknown,
    phase' = Unknown,
    connected' = false,
    connectionStop' = false,
    stopReached' = stopReached,
    stopRecorded' = stopRecorded, wrapper' = wrapper, ended' = ended,
    unrecorded' = false,
  }

  // Models `decide::reattached`, `ends_for_a_stop`.
  action reattach = all {
    phase == Unknown,
    wrapper != Ended,
    phase' = if (stopRecorded) Stopping else Running,
    connected' = true,
    connectionStop' = stopReached,
    stopReached' = stopReached,
    stopRecorded' = stopRecorded, wrapper' = wrapper, ended' = ended,
    unrecorded' = unrecorded,
  }

  // Models `Connection::reattached`.
  action reattachPaused = all {
    phase == Unknown,
    wrapper == Runs,
    phase' = if (stopRecorded) Stopping else Running,
    connected' = true,
    connectionStop' = true,
    stopReached' = true,
    stopRecorded' = stopRecorded, wrapper' = wrapper, ended' = ended,
    unrecorded' = unrecorded,
  }

  // Models `forget_unknown_execution`.
  action wrapperLost = all {
    phase == Unknown,
    phase' = Gone,
    wrapper' = Ended,
    stopRecorded' = false,
    connected' = connected, connectionStop' = connectionStop, stopReached' = stopReached,
    ended' = ended,
    unrecorded' = unrecorded,
  }

  // Models `finish`, `Agents::leave_unrecorded`.
  action endUnrecorded = all {
    connected,
    wrapper == Reported,
    phase != Unknown and phase != Gone,
    connected' = false,
    unrecorded' = true,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper,
    connectionStop' = false, stopReached' = stopReached, ended' = ended,
  }

  // Models `mark_unrecorded_ends_unknown`.
  action markUnrecorded = all {
    unrecorded,
    not(connected),
    phase' = Unknown,
    unrecorded' = false,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    connectionStop' = connectionStop, stopReached' = stopReached, ended' = ended,
  }

  action unchanged = all {
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    connectionStop' = connectionStop, stopReached' = stopReached, ended' = ended,
    unrecorded' = unrecorded,
  }

  action step = any {
    requestStop,
    deliverStop,
    pauses,
    resumes,
    stopCrossesExit,
    commandExits,
    reportExit,
    stopSurvivors,
    verify,
    complete,
    daemonRestarts,
    reattach,
    reattachPaused,
    wrapperLost,
    endUnrecorded,
    markUnrecorded,
  }

  val stoppingHasItsRequest = phase == Stopping implies stopRecorded

  val stopRecordedBeforeDelivery = wrapper == StopsCommand implies stopRecorded

  val reachedStopsEndAsStops = ended == Exited implies not(stopReached)

  val ownExitsEndAsExits = ended == Stopped implies stopReached

  val disconnectedAwaitReconciliation =
    (not(connected) and phase != Gone) implies (phase == Unknown or unrecorded)

  val invariants = stoppingHasItsRequest and stopRecordedBeforeDelivery
    and reachedStopsEndAsStops and ownExitsEndAsExits
    and disconnectedAwaitReconciliation

  run aRestartBeforeTheStopArrivedResumesTheStopTest =
    init
      .then(requestStop)
      .then(daemonRestarts)
      .then(reattach)
      .then(all { assert(phase == Stopping and wrapper == Runs), deliverStop })
      .then(commandExits)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Stopped and invariants)

  run aRestartWhileVerifyingEndsAsTheRecordedStopTest =
    init
      .then(requestStop)
      .then(deliverStop)
      .then(commandExits)
      .then(reportExit)
      .then(stopSurvivors)
      .then(verify)
      .then(daemonRestarts)
      .then(reattach)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Stopped and invariants)

  run aRestartWhileFinishedRecordsTheEndAgainTest =
    init
      .then(requestStop)
      .then(deliverStop)
      .then(commandExits)
      .then(reportExit)
      .then(daemonRestarts)
      .then(reattach)
      .then(reportExit)
      .then(stopSurvivors)
      .then(verify)
      .then(complete)
      .expect(ended == Stopped and invariants)

  run aRestartWhileStoppingSurvivorsRecordsTheEndAgainTest =
    init
      .then(commandExits)
      .then(reportExit)
      .then(stopSurvivors)
      .then(daemonRestarts)
      .then(reattach)
      .then(reportExit)
      .then(stopSurvivors)
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  run aStopThatNeverArrivedLeavesTheExitItsOwnTest =
    init
      .then(requestStop)
      .then(commandExits)
      .then(daemonRestarts)
      .then(reattach)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  run aStopThatCrossesTheExitLeavesTheExitItsOwnTest =
    init
      .then(requestStop)
      .then(commandExits)
      .then(stopCrossesExit)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  run aRestartAfterAnUnrecordedPauseEndsAsTheStopTest =
    init
      .then(pauses)
      .then(commandExits)
      .then(daemonRestarts)
      .then(reattach)
      .then(all { assert(phase == Running and connectionStop), reportExit })
      .then(verify)
      .then(complete)
      .expect(ended == Stopped and invariants)

  run anExitAfterARestoreEndsAsAnExitTest =
    init
      .then(pauses)
      .then(resumes)
      .then(commandExits)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  run anUnrecordedEndIsReportedAgainOnceMarkedUnknownTest =
    init
      .then(commandExits)
      .then(reportExit)
      .then(verify)
      .then(endUnrecorded)
      .then(all { assert(phase == Verifying and not(connected)), markUnrecorded })
      .then(reattach)
      .then(all { assert(phase == Running), reportExit })
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  run anUnrecordedEndAfterAPauseStopsNoSurvivorsTest =
    init
      .then(pauses)
      .then(commandExits)
      .then(reportExit)
      .then(endUnrecorded)
      .then(all { assert(phase == Finished), stopSurvivors.fail() })

  run anUnrecordedEndOfAnExitStopsNoSurvivorsTest =
    init
      .then(commandExits)
      .then(reportExit)
      .then(endUnrecorded)
      .then(all { assert(phase == Finished), stopSurvivors.fail() })

  run anUnrecordedFinishedEndIsNotVerifiedTest =
    init
      .then(commandExits)
      .then(reportExit)
      .then(endUnrecorded)
      .then(all { assert(phase == Finished), verify.fail() })

  run anUnrecordedEndWhileStoppingSurvivorsIsNotVerifiedTest =
    init
      .then(commandExits)
      .then(reportExit)
      .then(stopSurvivors)
      .then(endUnrecorded)
      .then(all { assert(phase == StoppingSurvivors), verify.fail() })

  run anEndRefusedWholeKeepsTheRecordedStopTest =
    init
      .then(requestStop)
      .then(deliverStop)
      .then(commandExits)
      .then(endUnrecorded)
      .then(all { assert(phase == Stopping), markUnrecorded })
      .then(reattach)
      .then(all { assert(phase == Stopping), reportExit })
      .then(verify)
      .then(complete)
      .expect(ended == Stopped and invariants)

  run anUnrecordedEndWhoseWrapperWentIsForgottenTest =
    init
      .then(requestStop)
      .then(deliverStop)
      .then(commandExits)
      .then(reportExit)
      .then(verify)
      .then(endUnrecorded)
      .then(markUnrecorded)
      .then(wrapperLost)
      .expect(phase == Gone and invariants)

  run anExitWithoutAStopEndsAsAnExitTest =
    init
      .then(commandExits)
      .then(daemonRestarts)
      .then(reattach)
      .then(all { assert(phase == Running), reportExit })
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)
}
