module diskResets {
  type Command = Absent | Queued | Registered
  type Staging = Empty | InUse | Leftover
  type State = {
    command: Command,
    // The runner's claim on the workspace, which commits with the workspace
    // before any reset can plan, so it only ends.
    job: bool,
    planned: bool,
    updating: bool,
    staging: Staging,
    unsafeSwap: bool,
    reset: bool,
  }

  var st: State

  action start(job: bool): bool = st' = {
    command: Absent, job: job, planned: false, updating: false,
    staging: Empty, unsafeSwap: false, reset: false,
  }

  action init = {
    nondet job = Bool.oneOf()
    start(job)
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

  action jobEnds = all {
    st.job,
    st' = { ...st, job: false },
  }

  val eligible = st.command != Registered and not(st.job)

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
      unsafeSwap: st.unsafeSwap or (eligible and (st.command == Registered or st.job)),
    },
  }

  action purge = all {
    st.staging != Empty, not(st.updating),
    st' = { ...st, staging: Empty },
  }

  action step = any {
    enqueue, register, commandEnds, jobEnds, plan, reserve, install, purge,
  }

  val invariants = not(st.unsafeSwap) and (st.updating == (st.staging == InUse))

  run queuedRunWaitsForSwapTest =
    start(false).then(enqueue).then(plan).then(reserve).expect(not(canRegister))
      .then(install).expect(st.reset).then(register).then(purge)
      .expect(st.staging == Empty and not(st.planned))

  run registrationCancelsResetTest =
    start(false).then(plan).then(enqueue).then(register).then(reserve)
      .then(install).expect(not(st.reset)).then(purge).then(commandEnds)
      .then(plan).then(reserve).then(install).expect(st.reset)

  run ciJobKeepsItsOutputsTest =
    start(true).expect(not(eligible)).then(jobEnds)
      .then(plan).then(reserve).then(install).expect(st.reset)
}
