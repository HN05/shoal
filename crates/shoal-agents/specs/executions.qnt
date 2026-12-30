// One execution's stop and reported exit across daemon restarts, as
// docs/design/agent-lifecycle.md (Execution phases) describes them. Each
// action names the code it models in `crates/shoal-agents/src`: the
// decisions of `executions/lifecycle/decide.rs`, which
// `executions/lifecycle.rs` applies, and those of `executions/decide.rs` and
// `executions/decide/exit.rs`, which the connection of
// `execution_connection.rs` applies.
module executions {
  // The execution's recorded phase (`ExecutionState`); gone once its record
  // is forgotten.
  type Phase = Running | Stopping | Finished | StoppingSurvivors | Verifying | Unknown | Gone

  // What the wrapper does: runs its command, which it may hold paused to
  // restore, stops it for the daemon's stop, waits for the daemon to
  // acknowledge its reported exit, or ended.
  type Wrapper = Runs | StopsCommand | Reported | Ended

  // How the daemon recorded the execution's end.
  type End = NotEnded | Stopped | Exited

  var phase: Phase
  // Whether a stop request is recorded beside it (`execution_stop_requests`).
  var stopRecorded: bool
  var wrapper: Wrapper
  // Whether its wrapper is connected to the running daemon.
  var connected: bool
  // Whether the connection knows the wrapper saved its agent for a stop:
  // as it paused on this connection (the `Saving`, `Paused` and `Waiting`
  // phases), or before a reattached wrapper's restart (`Stop::prior`).
  var connectionStop: bool
  // Whether a stop reached the wrapper, or its session ended, and it saved
  // its agent as stopped. Only a restore of the agent clears it.
  var stopReached: bool
  var ended: End
  // Whether the store refused to record its end, which leaves it to
  // reconciliation (`Connections::leave_unrecorded`).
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

  // `decide::stop`: a stop of a running or stopping execution records its
  // request with the stopping phase before the wrapper hears of it
  // (`Agents::request_stop`).
  action requestStop = all {
    connected,
    phase == Running or phase == Stopping,
    phase' = Stopping,
    stopRecorded' = true,
    wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // The connection sends the stop to a wrapper that runs its command
  // (`decide`: `StopAsked` while `Running`).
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

  // The connection sends the stop to a wrapper whose command already
  // exited and whose report is on its way. The wrapper ignores it and saves
  // nothing, so the connection learns of no stop (`ends_for_stop`).
  action stopCrossesExit = all {
    connected,
    phase == Stopping,
    wrapper == Reported,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    ended' = ended, connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // The wrapper saves its agent as stopped: as it pauses it for a stop it
  // took, such as a restart's, which records no request, or unasked once
  // the agent's session ended (`paused`).
  action pauses = all {
    connected,
    wrapper == Runs or wrapper == StopsCommand,
    connectionStop' = true,
    stopReached' = true,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    ended' = ended,
    unrecorded' = unrecorded,
  }

  // A wrapper that holds its agent paused to restore it resumes it, which
  // no recorded stop cancelled, and the connection forgets the stop as
  // the restored child starts (`started`).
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

  // The command exits, on its own or for the stop.
  action commandExits = all {
    wrapper == Runs or wrapper == StopsCommand,
    wrapper' = Reported,
    phase' = phase, stopRecorded' = stopRecorded, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // The connection reads the wrapper's exit report, which it sends again
  // after a restart (`serve`, `decide::completion_sources`).
  action reportExit = all {
    connected,
    wrapper == Reported,
    phase == Running or phase == Stopping,
    phase' = Finished,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // `exit::preparation`: the connection stops the command's survivors,
  // then scans for them, recording each step before it starts. An end the
  // store refused takes neither step again.
  action stopSurvivors = all {
    connected,
    phase == Finished,
    phase' = StoppingSurvivors,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // The same connection then scans for survivors. One that fails before its
  // wrapper reports the exit verifies too, which the spec leaves out.
  action verify = all {
    connected,
    phase == Finished or phase == StoppingSurvivors,
    phase' = Verifying,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected, ended' = ended,
    connectionStop' = connectionStop, stopReached' = stopReached,
    unrecorded' = unrecorded,
  }

  // `exit::exit`: a verified end forgets the execution with its stop
  // request, in the transaction that records the agent's end, and the
  // wrapper is acknowledged once it commits. The end is a stop when the
  // connection knows of one.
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

  // The daemon stops without waiting for the wrapper; the next one marks
  // every connected phase unknown and keeps the stop request
  // (`interrupt_connected`).
  action daemonRestarts = all {
    phase != Gone and phase != Unknown,
    phase' = Unknown,
    connected' = false,
    connectionStop' = false,
    stopReached' = stopReached,
    stopRecorded' = stopRecorded, wrapper' = wrapper, ended' = ended,
    unrecorded' = false,
  }

  // `decide::reattached`: the wrapper reattaches to stopping while a stop
  // is recorded, else to running. Its connection ends it for a stop once
  // the wrapper saved its agent for one, recorded or not
  // (`ends_for_a_stop`).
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

  // A wrapper that holds its agent paused to restore it reattaches with its
  // pause, which its connection takes as saved (`Connection::reattached`).
  // It returns to stopping while a stop is recorded, else to running.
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

  // Reconciliation forgets an unknown execution whose wrapper is gone, with
  // its stop request, and records no end (`forget_unknown_execution`).
  action wrapperLost = all {
    phase == Unknown,
    phase' = Gone,
    wrapper' = Ended,
    stopRecorded' = false,
    connected' = connected, connectionStop' = connectionStop, stopReached' = stopReached,
    ended' = ended,
    unrecorded' = unrecorded,
  }

  // The wrapper's exit reaches the connection, unless it did already, and
  // the store refuses the transaction that records the end. On a full disk
  // it refused each completion step before, which `record_completion_step`
  // only logs, so the record keeps any connected phase. The connection ends
  // unanswered and leaves the execution to reconciliation (`finish`,
  // `Agents::leave_unrecorded`).
  action endUnrecorded = all {
    connected,
    wrapper == Reported,
    phase != Unknown and phase != Gone,
    connected' = false,
    unrecorded' = true,
    phase' = phase, stopRecorded' = stopRecorded, wrapper' = wrapper,
    connectionStop' = false, stopReached' = stopReached, ended' = ended,
  }

  // Reconciliation marks the execution whose end went unrecorded unknown
  // once the store takes the write, which a reattaching wrapper then
  // finds (`mark_unrecorded_ends_unknown`).
  action markUnrecorded = all {
    unrecorded,
    not(connected),
    phase' = Unknown,
    unrecorded' = false,
    stopRecorded' = stopRecorded, wrapper' = wrapper, connected' = connected,
    connectionStop' = connectionStop, stopReached' = stopReached, ended' = ended,
  }

  // The execution stays as it is, for a spec that composes it with what
  // another record does.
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

  // The stopping phase always has its request recorded.
  val stoppingHasItsRequest = phase == Stopping implies stopRecorded

  // The wrapper hears of a stop only once it is recorded.
  val stopRecordedBeforeDelivery = wrapper == StopsCommand implies stopRecorded

  // An execution whose wrapper saved its agent for a stop ends as stopped,
  // never as a voluntary exit, across restarts too.
  val reachedStopsEndAsStops = ended == Exited implies not(stopReached)

  // An execution no stop reached ends as its own exit, which keeps its
  // session.
  val ownExitsEndAsExits = ended == Stopped implies stopReached

  // An execution no wrapper reports for is unknown, which reconciliation
  // resolves, or waits for reconciliation to mark it so; none is left
  // connected in its record alone.
  val disconnectedAwaitReconciliation =
    (not(connected) and phase != Gone) implies (phase == Unknown or unrecorded)

  val invariants = stoppingHasItsRequest and stopRecordedBeforeDelivery
    and reachedStopsEndAsStops and ownExitsEndAsExits
    and disconnectedAwaitReconciliation

  // A restart before the stop reached the wrapper: the new daemon asks the
  // reattached wrapper again.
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

  // A restart while the exit is verified: the reattached wrapper reports
  // its exit again at once, which still ends as the stop.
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

  // A restart in each completion step before the end is recorded: the
  // reattached wrapper reports its exit again, and the new daemon takes the
  // steps again.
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

  // A stop recorded before a restart that never reached the wrapper, whose
  // command exited on its own: the exit stays its own.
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

  // A stop sent once the command exited on its own, before the connection
  // read its report: the exit stays its own.
  run aStopThatCrossesTheExitLeavesTheExitItsOwnTest =
    init
      .then(requestStop)
      .then(commandExits)
      .then(stopCrossesExit)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  // A wrapper that saved its agent for a stop no request records, such as
  // a restart's, and then finished: a restart before its report reached
  // the daemon still ends it as stopped, keeping what it saved.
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

  // A restored agent that exits on its own ends as its exit.
  run anExitAfterARestoreEndsAsAnExitTest =
    init
      .then(pauses)
      .then(resumes)
      .then(commandExits)
      .then(reportExit)
      .then(verify)
      .then(complete)
      .expect(ended == Exited and invariants)

  // An end the store refused goes to reconciliation without a restart: the
  // reattached wrapper reports its exit again, which ends as its own.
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

  // An end the store refused takes no further completion step: only
  // reconciliation or a restart moves it on.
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

  // An end the store refused whole, from the stop's phase: the wrapper
  // reattaches to the recorded stop, and its exit ends as the stop.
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

  // An end the store refused of a stopped agent whose wrapper then went:
  // reconciliation forgets it.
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

  // A command that exits with no stop asked ends as an exit, across a
  // restart too.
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
