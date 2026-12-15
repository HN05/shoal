module machineCleanup {
  type Phase = Selecting | Previewed | Sent | Answered | Unreachable | Unknown
  type Target = SharedCache | LaterCache | InterruptedBatch
  type State = {
    phase: Phase,
    eligible: Set[Target],
    plan: Set[Target],
    applied: Set[Target],
    sends: int,
  }

  var st: State
  action init = st' = {
    phase: Selecting, eligible: Set(SharedCache), plan: Set(), applied: Set(), sends: 0,
  }

  action preview = all {
    st.phase == Selecting,
    st' = { ...st, phase: Previewed, plan: st.eligible },
  }

  action startWork = st' = { ...st, eligible: st.eligible.exclude(Set(SharedCache)) }
  action interruptedMove = all {
    st.eligible.contains(SharedCache),
    st' = { ...st, eligible: st.eligible.exclude(Set(SharedCache)).union(Set(InterruptedBatch)) },
  }
  action newTarget = st' = { ...st, eligible: st.eligible.union(Set(LaterCache)) }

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
    preview, startWork, interruptedMove, newTarget, offline, send, finish(true), finish(false),
  }

  val invariants = all {
    st.applied.subseteq(st.plan),
    st.sends <= 1,
    st.phase == Unreachable implies st.sends == 0,
  }

  run revalidateTest =
    init.then(preview).then(newTarget).then(send).then(startWork).then(finish(true))
      .expect(st.applied == Set())

  run purgeAfterInterruptionTest =
    init.then(interruptedMove).then(preview).then(send).then(finish(true))
      .expect(st.applied == Set(InterruptedBatch))

  run laterBatchStaysTest =
    init.then(preview).then(interruptedMove).then(send).then(finish(true))
      .expect(st.applied == Set())

  run lostReplyTest =
    init.then(preview).then(send).then(finish(false))
      .expect(st.phase == Unknown and st.applied == Set(SharedCache))
}
