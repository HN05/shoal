module diskResets {
  type Agent = Running | Stopping | Waiting | Admitted
  type Staging = Empty | InUse | Leftover
  type State = {
    agent: Agent,
    command: bool,
    queued: bool,
    child: bool,
    linked: bool,
    planned: bool,
    updating: bool,
    staging: Staging,
    unsafeSwap: bool,
    reset: bool,
  }

  var st: State

  action init = st' = {
    agent: Running, command: false, queued: false, child: true, linked: false,
    planned: false, updating: false, staging: Empty, unsafeSwap: false, reset: false,
  }

  action diskStop = all {
    st.agent == Running,
    st' = { ...st, agent: Stopping, queued: true },
  }

  action provedStopped = all {
    st.agent == Stopping,
    st' = { ...st, agent: Waiting, child: false, linked: true },
  }

  val canAdmit = st.agent == Waiting and not(st.updating)

  action admit = all {
    canAdmit,
    st' = { ...st, agent: Admitted, queued: false, linked: false },
  }

  action resume = all {
    st.agent == Admitted, not(st.updating),
    st' = { ...st, agent: Running, child: true },
  }

  action commandStarts = all {
    not(st.command), not(st.updating),
    st' = { ...st, command: true },
  }

  action commandEnds = all {
    st.command,
    st' = { ...st, command: false },
  }

  val idle = st.queued and not(st.child) and not(st.command)

  action plan = all {
    st.linked, idle, not(st.planned),
    st' = { ...st, planned: true },
  }

  action reserve = all {
    st.planned, st.staging == Empty,
    st' = { ...st, updating: true, staging: InUse },
  }

  action install = all {
    st.updating,
    st' = {
      ...st,
      planned: false,
      updating: false,
      staging: Leftover,
      reset: idle,
      unsafeSwap: st.unsafeSwap or (idle and (st.agent != Waiting or st.command)),
    },
  }

  action purge = all {
    st.staging != Empty, not(st.updating),
    st' = { ...st, staging: Empty },
  }

  action step = any {
    diskStop, provedStopped, admit, resume, commandStarts, commandEnds, plan, reserve, install, purge,
  }

  val invariants = not(st.unsafeSwap) and (st.updating == (st.staging == InUse))

  run retryWithoutAnotherPlanTest =
    init.then(diskStop).then(provedStopped).then(plan).then(reserve).then(install)
      .then(admit).then(resume).expect(st.staging == Leftover and not(st.planned))
      .then(purge).expect(st.reset and st.staging == Empty)

  run stopAllowsResetTest =
    init.then(diskStop).expect(not(idle)).then(provedStopped)
      .then(plan).then(reserve).then(install).expect(st.reset)

  run restoreWaitsDuringResetTest =
    init.then(diskStop).then(provedStopped).then(plan).then(reserve)
      .expect(not(canAdmit)).then(install).expect(st.reset).then(admit).then(resume)

  run admissionCancelsResetTest =
    init.then(diskStop).then(provedStopped).then(plan)
      .then(admit).then(reserve).then(install).expect(not(st.reset))

  run commandCancelsResetTest =
    init.then(diskStop).then(provedStopped).then(plan)
      .then(commandStarts).then(reserve).then(install).expect(not(st.reset))
}
