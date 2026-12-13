module diskResets {
  type Agent = Running | Stopping | Waiting | Admitted
  type State = {
    agent: Agent,
    command: bool,
    queued: bool,
    child: bool,
    linked: bool,
    planned: bool,
    updating: bool,
    unsafeSwap: bool,
    reset: bool,
  }

  var st: State

  action init = st' = {
    agent: Running, command: false, queued: false, child: true, linked: false,
    planned: false, updating: false, unsafeSwap: false, reset: false,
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
    st.planned, not(st.updating),
    st' = { ...st, updating: true },
  }

  action install = all {
    st.updating,
    st' = {
      ...st,
      planned: false,
      updating: false,
      reset: idle,
      unsafeSwap: st.unsafeSwap or (idle and (st.agent != Waiting or st.command)),
    },
  }

  action step = any {
    diskStop, provedStopped, admit, resume, commandStarts, commandEnds, plan, reserve, install,
  }

  val invariants = not(st.unsafeSwap)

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
