module diskResets {
  type Agent = Running | Stopping | Waiting | Admitted
  type State = {
    agent: Agent,
    command: bool,
    queued: bool,
    child: bool,
    linked: bool,
    planned: bool,
    unsafeSwap: bool,
    reset: bool,
  }

  var st: State

  action init = st' = {
    agent: Running, command: false, queued: false, child: true, linked: false,
    planned: false, unsafeSwap: false, reset: false,
  }

  action diskStop = all {
    st.agent == Running,
    st' = { ...st, agent: Stopping, queued: true },
  }

  action provedStopped = all {
    st.agent == Stopping,
    st' = { ...st, agent: Waiting, child: false, linked: true },
  }

  action admit = all {
    st.agent == Waiting,
    st' = { ...st, agent: Admitted, queued: false, linked: false },
  }

  action resume = all {
    st.agent == Admitted,
    st' = { ...st, agent: Running, child: true },
  }

  action commandStarts = all {
    not(st.command),
    st' = { ...st, command: true },
  }

  action commandEnds = all {
    st.command,
    st' = { ...st, command: false },
  }

  val idle = st.queued and not(st.child) and not(st.command)

  action plan = all {
    st.linked, idle,
    st' = { ...st, planned: true },
  }

  action install = all {
    st.planned,
    st' = {
      ...st,
      planned: false,
      reset: idle,
      unsafeSwap: st.unsafeSwap or (idle and (st.agent != Waiting or st.command)),
    },
  }

  action step = any {
    diskStop, provedStopped, admit, resume, commandStarts, commandEnds, plan, install,
  }

  val invariants = not(st.unsafeSwap)

  run stopAllowsResetTest =
    init.then(diskStop).expect(not(idle)).then(provedStopped)
      .then(plan).then(install).expect(st.reset)

  run admissionCancelsResetTest =
    init.then(diskStop).then(provedStopped).then(plan)
      .then(admit).then(install).expect(not(st.reset))

  run commandCancelsResetTest =
    init.then(diskStop).then(provedStopped).then(plan)
      .then(commandStarts).then(install).expect(not(st.reset))
}
