module diskResets {
  type Command = Absent | Queued | Registered
  type Staging = Empty | InUse | Leftover
  type State = {
    command: Command,
    planned: bool,
    updating: bool,
    staging: Staging,
    unsafeSwap: bool,
    reset: bool,
  }

  var st: State

  action init = st' = {
    command: Absent, planned: false, updating: false,
    staging: Empty, unsafeSwap: false, reset: false,
  }

  action enqueue = all {
    st.command == Absent,
    st' = { ...st, command: Queued },
  }

  val canRegister = st.command == Queued and not(st.updating)

  action register = all {
    canRegister,
    st' = { ...st, command: Registered },
  }

  action commandEnds = all {
    st.command == Registered,
    st' = { ...st, command: Absent },
  }

  val eligible = st.command != Registered

  action plan = all {
    eligible, not(st.planned),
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
      reset: eligible,
      unsafeSwap: st.unsafeSwap or (eligible and st.command == Registered),
    },
  }

  action purge = all {
    st.staging != Empty, not(st.updating),
    st' = { ...st, staging: Empty },
  }

  action step = any {
    enqueue, register, commandEnds, plan, reserve, install, purge,
  }

  val invariants = not(st.unsafeSwap) and (st.updating == (st.staging == InUse))

  run queuedRunWaitsForSwapTest =
    init.then(enqueue).then(plan).then(reserve).expect(not(canRegister))
      .then(install).expect(st.reset).then(register).then(purge)
      .expect(st.staging == Empty and not(st.planned))

  run registrationCancelsResetTest =
    init.then(plan).then(enqueue).then(register).then(reserve)
      .then(install).expect(not(st.reset)).then(purge).then(commandEnds)
      .then(plan).then(reserve).then(install).expect(st.reset)
}
