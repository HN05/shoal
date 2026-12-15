module machineCleanup {
  type Phase = Selecting | Previewed | Sent | Answered | Unreachable | Unknown
  type State = {
    phase: Phase,
    eligible: Set[int],
    plan: Set[int],
    applied: Set[int],
    sends: int,
  }

  var st: State
  action init = st' = {
    phase: Selecting, eligible: Set(1), plan: Set(), applied: Set(), sends: 0,
  }

  action preview = all {
    st.phase == Selecting,
    st' = { ...st, phase: Previewed, plan: st.eligible },
  }

  action startWork = st' = { ...st, eligible: st.eligible.exclude(Set(1)) }
  action newTarget = st' = { ...st, eligible: st.eligible.union(Set(2)) }

  action offline = all {
    st.phase == Previewed,
    st' = { ...st, phase: Unreachable },
  }

  action send = all {
    st.phase == Previewed,
    st' = { ...st, phase: Sent, sends: st.sends + 1 },
  }

  action finish(reply: bool): bool = all {
    st.phase == Sent,
    st' = {
      ...st, phase: if (reply) Answered else Unknown,
      applied: st.plan.intersect(st.eligible),
    },
  }

  action step = any {
    preview, startWork, newTarget, offline, send, finish(true), finish(false),
  }

  val invariants = all {
    st.applied.subseteq(st.plan),
    st.sends <= 1,
    st.phase == Unreachable implies st.sends == 0,
  }

  run revalidateTest =
    init.then(preview).then(newTarget).then(send).then(startWork).then(finish(true))
      .expect(st.applied == Set())

  run lostReplyTest =
    init.then(preview).then(send).then(finish(false))
      .expect(st.phase == Unknown and st.applied == Set(1))
}
